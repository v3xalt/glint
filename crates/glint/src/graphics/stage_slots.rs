use std::sync::atomic::Ordering;

use rune::render::{Instance, KIND_EFFECT};

use super::gpu::{Gpu, Pipe};
use super::slots::{FrameCtx, Job, SlotRef, SlotSummary, base, ease_out, rgb4};
use super::{COVER_MARK, Gfx, WAVE_FRAME};

fn wave_hash32(input: u32) -> u32 {
    let mut h = (input ^ (input >> 16)).wrapping_mul(0x7feb_352d);
    h = (h ^ (h >> 15)).wrapping_mul(0x846c_a68b);
    h ^ (h >> 16)
}

fn wave_fraction(bits: u32) -> f32 {
    (bits >> 8) as f32 * (1.0 / 16_777_216.0)
}

fn wave_phase(seed: u32, block: u32, local_seconds: f32, lane: u32, turns_per_block: f32) -> f32 {
    let stream = wave_hash32(seed ^ lane.wrapping_add(1).wrapping_mul(0x9e37_79b9));
    let speed = turns_per_block * (1.04 + 0.20 * wave_fraction(wave_hash32(stream)));
    let step = (f64::from(speed) * 4_294_967_296.0) as u32;
    let start = wave_fraction(wave_hash32(stream ^ 0xa511_e9b3).wrapping_add(block.wrapping_mul(step)));
    let tu = local_seconds * 0.25;
    let id = stream.wrapping_add(block);
    let k0 = wave_fraction(wave_hash32(id.wrapping_sub(1)));
    let k1 = wave_fraction(wave_hash32(id));
    let k2 = wave_fraction(wave_hash32(id.wrapping_add(1)));
    let w0 = 0.5 * (1.0 - tu) * (1.0 - tu);
    let w1 = 0.5 + tu * (1.0 - tu);
    let w2 = 0.5 * tu * tu;
    std::f32::consts::TAU * (start + tu * speed + 0.50 * speed * (w0 * k0 + w1 * k1 + w2 * k2))
}

fn hsl_rgb(h_deg: f32, s: f32, l: f32) -> [f32; 3] {
    let h = h_deg.rem_euclid(360.0) / 60.0;
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r1, g1, b1) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c * 0.5;
    [(r1 + m).clamp(0.0, 1.0), (g1 + m).clamp(0.0, 1.0), (b1 + m).clamp(0.0, 1.0)]
}

fn wave_target_rgb(cover_accent: [f32; 3], cover_wave: [f32; 3], has_cover: bool, preset_hue: f32, light: bool) -> [f32; 3] {
    let preset = hsl_rgb(preset_hue, if light { 0.72 } else { 0.78 }, if light { 0.52 } else { 0.48 });
    if !has_cover {
        return preset;
    }
    let cov_sat = cover_wave[1].clamp(0.0, 1.0);
    if cov_sat < 0.14 {
        let slate = if light { [0.46, 0.50, 0.62] } else { [0.36, 0.41, 0.56] };
        let mix = (cov_sat / 0.14) * 0.35;
        return [slate[0] + (preset[0] - slate[0]) * mix, slate[1] + (preset[1] - slate[1]) * mix, slate[2] + (preset[2] - slate[2]) * mix];
    }
    let from_hue = hsl_rgb(cover_wave[0], (cov_sat * 1.05).clamp(0.62, 0.94), if light { 0.52 } else { 0.48 });
    let cmax = cover_accent[0].max(cover_accent[1]).max(cover_accent[2]).max(0.18);
    let scale = (if light { 0.80 } else { 0.78 } / cmax).clamp(0.65, 2.0);
    let norm = [(cover_accent[0] * scale).clamp(0.04, 0.94), (cover_accent[1] * scale).clamp(0.04, 0.94), (cover_accent[2] * scale).clamp(0.04, 0.94)];
    [from_hue[0] * 0.62 + norm[0] * 0.38, from_hue[1] * 0.62 + norm[1] * 0.38, from_hue[2] * 0.62 + norm[2] * 0.38]
}

fn wave_stops(rgb: [f32; 3], canvas: [f32; 3], light: bool) -> ([f32; 3], [f32; 3], [f32; 3]) {
    if light {
        let shadow = [(canvas[0] * 0.94 + rgb[0] * 0.06).clamp(0.0, 1.0), (canvas[1] * 0.94 + rgb[1] * 0.06).clamp(0.0, 1.0), (canvas[2] * 0.94 + rgb[2] * 0.06).clamp(0.0, 1.0)];
        let wash = [(canvas[0] * 0.60 + rgb[0] * 0.40).clamp(0.0, 1.0), (canvas[1] * 0.60 + rgb[1] * 0.40).clamp(0.0, 1.0), (canvas[2] * 0.60 + rgb[2] * 0.40).clamp(0.0, 1.0)];
        let crest = [(rgb[0] * 0.80 + 0.20).clamp(0.0, 1.0), (rgb[1] * 0.80 + 0.20).clamp(0.0, 1.0), (rgb[2] * 0.80 + 0.20).clamp(0.0, 1.0)];
        return (shadow, wash, crest);
    }
    let shadow = [(canvas[0] * 0.97 + rgb[0] * 0.03).clamp(0.0, 1.0), (canvas[1] * 0.97 + rgb[1] * 0.03).clamp(0.0, 1.0), (canvas[2] * 0.97 + rgb[2] * 0.03).clamp(0.0, 1.0)];
    let raw_wash = [rgb[0] * 0.62, rgb[1] * 0.62, rgb[2] * 0.62];
    let luma = 0.2126 * raw_wash[0] + 0.7152 * raw_wash[1] + 0.0722 * raw_wash[2];
    let scale = if luma > 0.24 { (0.24 / luma).powf(0.76) } else { 1.0 };
    let wash = [(raw_wash[0] * scale).clamp(0.0, 1.0), (raw_wash[1] * scale).clamp(0.0, 1.0), (raw_wash[2] * scale).clamp(0.0, 1.0)];
    let crest = [(0.56 + rgb[0] * 0.44).clamp(0.0, 1.0), (0.54 + rgb[1] * 0.46).clamp(0.0, 1.0), (0.52 + rgb[2] * 0.48).clamp(0.0, 1.0)];
    (shadow, wash, crest)
}

pub(super) fn find_cover_rect(instances: &[Instance], marks: &[u32]) -> Option<[f32; 4]> {
    instances
        .iter()
        .enumerate()
        .filter(|(n, i)| i.params[1] == KIND_EFFECT && marks.get(*n).copied().unwrap_or(0) & 0xff == COVER_MARK)
        .map(|(_, i)| i.rect)
        .max_by(|a, b| (a[2] * a[3]).total_cmp(&(b[2] * b[3])))
}

impl Gfx {
    pub(super) fn stage_player(&mut self, gpu: &mut Gpu, slot_ref: SlotRef<'_>, ctx: &FrameCtx<'_>, summary: &mut SlotSummary) {
        let SlotRef { idx: slot_idx, inst: i, scale: k, data: d } = slot_ref;
        let song = &mut self.song;
        let look = ctx.st.settings.stage;
        let hide_rays = (crate::ui::kit::is_mobile() || ctx.st.win_w.get() < crate::ui::kit::MOBILE_BREAKPOINT) && ctx.st.np_panel() != crate::app::NpTab::Closed;
        let mut live = [[0.0f32; 4]; 11];
        for (j, t) in live.iter_mut().take(8).enumerate() {
            t.copy_from_slice(&song.spec[j * 4..j * 4 + 4]);
        }
        live[8] = [if hide_rays { 0.0 } else { look.effects as f32 }, 0.0, 0.0, 0.0];
        song.follow_beat(ctx.dt, if ctx.st.player.playing { self.smooth.beat } else { 0.0 });
        live[9] = [self.smooth.beat, song.throb, if ctx.reduced { 0.0 } else { 1.0 }, song.snare];
        live[10] = [song.bass, song.voice, song.treble, song.kick];
        gpu.set_live(ctx.device, ctx.queue, &live);
        let cover_pt = (d[1] / 100.0).floor();
        let seed = d[1] - cover_pt * 100.0;
        let [sx, sy, sw, sh] = i.rect;
        let mut half = cover_pt * 0.5 * k;
        let min_hero = 120.0 * k;
        if hide_rays {
            song.peak_primed = false;
        } else if let Some([cx, cy, cw, ch]) = ctx.cover_rect.filter(|r| r[2] >= min_hero && r[3] >= min_hero) {
            let want = [(cx + cw * 0.5 - sx) / sw.max(1.0), (cy + ch * 0.5 - sy) / sh.max(1.0)];
            (song.peak, song.peak_primed) = (want, true);
            half = cw.min(ch) * 0.5;
        } else {
            let want = [d[2], d[3]];
            (song.peak, song.peak_primed) = (want, true);
        }
        let bd = ctx.st.backdrop.as_ref().filter(|_| ctx.st.settings.backdrop.on);
        if let Some(img) = bd {
            gpu.set_backdrop(ctx.device, ctx.queue, img);
        }
        gpu.use_backdrop(bd.is_some());
        let look_bd = ctx.st.settings.backdrop;
        let mut u = base(i, k, ctx.pass_size, ctx.srgb, 0.0, 0.0, true);
        u.p0 = [d[0], seed, song.peak[0], song.peak[1]];
        u.p1 = [song.clock, if bd.is_some() { 1.0 } else { 0.0 }, look_bd.blur * 7.0, look_bd.dim];
        u.p2 = [0.0, song.loud, f32::from(look_bd.effect), bd.map_or(1.0, |b| b.aspect())];
        summary.moving |= bd.is_some() && look_bd.effect == 2 && !ctx.reduced;
        let key = song.key_dir();
        u.p3 = [key[0], key[1], song.harmony()[2], song.ground_t];
        u.region = rgb4(self.smooth.pal[0], 0.0);
        u.p4 = rgb4(self.smooth.pal[1], 0.0);
        u.tint = rgb4(self.smooth.pal[2], half);
        u.ink = rgb4(ctx.canvas, 1.0);
        let u = gpu.stage(ctx.device, &u);
        self.jobs.push((slot_idx, Job { pipe: Pipe::Stage, u, region: None, tag: 0, shared: false, sigma: 0.0, bounds: [0.0; 4] }));
        let stage_anim = !hide_rays && look.effects > 0;
        summary.audio_reactive |= stage_anim && ctx.st.player.playing;
        summary.moving |= ctx.song_live && stage_anim;
    }

    pub(super) fn stage_shape(&mut self, gpu: &mut Gpu, slot_ref: SlotRef<'_>, ctx: &FrameCtx<'_>, summary: &mut SlotSummary) {
        let SlotRef { idx: slot_idx, inst: i, scale: k, data: d } = slot_ref;
        summary.shapes_present = true;
        let still = ctx.reduced;
        let flags = d[3].max(0.0) as u32;
        let id = d[1].to_bits() ^ (d[0] as u32).wrapping_mul(0x9e37_79b9);
        let m = self.shapes.entry(id).or_insert([-1.0, -1.0, 0.0, 0.0]);
        for (j, want) in [(flags & 2 != 0) as u32 as f32, (flags & 1) as f32].into_iter().enumerate() {
            if m[j] < 0.0 || still || (want - m[j]).abs() < 0.004 {
                m[j] = want;
            } else {
                m[j] += (want - m[j]) * (1.0 - (-ctx.dt * 11.0).exp());
                summary.moving = true;
            }
        }
        m[2] += ctx.dt;
        if !still {
            m[3] += ctx.dt * 0.8 * m[0];
        }
        let fam = d[0] as u32;
        let pipe = match fam {
            17 => Pipe::Ribbon,
            19 => Pipe::Wave,
            _ => Pipe::Mood,
        };
        let order = (flags >> 2) as f32;
        let appear = if still || matches!(pipe, Pipe::Ribbon | Pipe::Wave) { 1.0 } else { ease_out(((m[2] - 0.04 * order) / 0.55).clamp(0.0, 1.0)) };
        summary.moving |= appear < 1.0;
        let mut hue = d[2];
        let whole = hue <= -500.0;
        if whole {
            hue += 500.0;
        }
        if hue < 0.0 && !gpu.has_art() {
            hue = -hue - 1.0;
        }
        let mut u = base(i, k, ctx.pass_size, ctx.srgb, 0.0, 0.0, true);
        let raw_t = if still { 3.0 } else { self.shape_t + m[3] };
        let shape_t = raw_t;
        u.p0 = [d[0], d[1], hue, shape_t];
        u.p1 = [m[0], m[1], appear, if still { 0.0 } else { self.shape_music }];
        let mix = if hue < 0.0 && !whole { ctx.cover_mix } else { 1.0 };
        let ribbon_hide = if pipe == Pipe::Ribbon { (order / 60.0).clamp(0.0, 1.0) } else { 0.0 };
        u.p2 = [mix, ribbon_hide, 0.0, 0.0];
        summary.moving |= mix < 1.0;
        if pipe == Pipe::Wave {
            let has_cover = d[2] < 0.0 && ctx.st.palette_key.is_some();
            let target_rgb = wave_target_rgb(ctx.st.palette.accent, ctx.st.palette.wave, has_cover, hue.abs(), crate::theme::light());
            if !self.wave_rgb_init || still {
                self.wave_rgb = target_rgb;
                self.wave_rgb_init = true;
            } else {
                let blend = 1.0 - (-ctx.dt * 2.2).exp();
                let mut diff = 0.0f32;
                for j in 0..3 {
                    let delta = target_rgb[j] - self.wave_rgb[j];
                    self.wave_rgb[j] += delta * blend;
                    diff += delta.abs();
                }
                if diff > 0.004 {
                    summary.moving = true;
                }
            }
            let (shadow, wash, crest) = wave_stops(self.wave_rgb, ctx.canvas, crate::theme::light());
            let seed = self.wave_seed & 0x00ff_ffff;
            let block = self.wave_block & 0x00ff_ffff;
            let local_s = if still { 1.8 } else { self.wave_t.clamp(0.0, 4.0) };
            let p_rot0 = wave_phase(seed, block, local_s, 0, 0.145);
            let p_rot1 = wave_phase(seed, block, local_s, 1, 0.118);
            let p_rot2 = wave_phase(seed, block, local_s, 2, 0.162);
            let p_wrp0 = wave_phase(seed, block, local_s, 3, 0.185);
            let p_wrp1 = wave_phase(seed, block, local_s, 4, 0.152);
            let p_wrp2 = wave_phase(seed, block, local_s, 5, 0.198);
            let p_mod0 = wave_phase(seed, block, local_s, 6, 0.128);
            let p_mod1 = wave_phase(seed, block, local_s, 7, 0.142);
            let p_mod2 = wave_phase(seed, block, local_s, 8, 0.160);
            let p_lit0 = wave_phase(seed, block, local_s, 9, 0.115);
            let p_lit1 = wave_phase(seed, block, local_s, 10, 0.148);
            let energy = if still { 0.18 } else { (self.wave_energy + 0.30 * self.smooth.beat).clamp(0.0, 1.0) };
            let fy = f32::from_bits(WAVE_FRAME[1].load(Ordering::Relaxed));
            if i.rect[2] >= i.rect[3] {
                u.bounds[2] = u.bounds[2].min(i.rect[0] + i.rect[2] * 0.805);
            } else {
                let focal_y = i.rect[1] + fy * i.rect[3];
                let half_y = i.rect[3] * 0.42;
                u.bounds[1] = u.bounds[1].max(focal_y - half_y);
                u.bounds[3] = u.bounds[3].min(focal_y + half_y);
            }
            let print_mode = (d[0].fract() * 64.0).floor() as i32 / 8;
            u.p0 = [p_rot0.cos(), p_rot0.sin(), p_rot1.cos(), p_rot1.sin()];
            u.p1 = [p_rot2.cos(), p_rot2.sin(), p_wrp0, p_wrp1];
            u.p2 = [p_wrp2, p_mod0.sin(), p_mod1.sin(), p_mod2.sin()];
            u.ink = [p_lit0.cos(), p_lit0.sin(), p_lit1.sin(), energy];
            let (bass, kick, voice, loud) = if still { (0.0, 0.0, 0.0, 0.0) } else { (self.song.bass, self.song.kick, self.song.voice, self.song.loud) };
            u.misc = [bass.clamp(0.0, 1.0), kick.clamp(0.0, 1.0), voice.clamp(0.0, 1.0), k];
            u.region = [f32::from_bits(WAVE_FRAME[0].load(Ordering::Relaxed)), fy, loud.clamp(0.0, 1.0), f32::from_bits(WAVE_FRAME[3].load(Ordering::Relaxed))];
            let wf = self.wave_fade.clamp(0.0, 1.0);
            let wave_alpha = wf * wf * (3.0 - 2.0 * wf);
            u.p3 = rgb4(shadow, appear * wave_alpha);
            if !still && wf < 1.0 {
                summary.moving = true;
            }
            let wave_style = ctx.st.settings.wave_style.shader_value();
            u.tint = rgb4(wash, (print_mode + wave_style * 8) as f32);
            u.p4 = rgb4(crest, seed as f32);
        } else {
            u.ink = rgb4(ctx.ink, 1.0);
        }
        let u = gpu.stage(ctx.device, &u);
        self.jobs.push((slot_idx, Job { pipe, u, region: None, tag: 0, shared: false, sigma: 0.0, bounds: [0.0; 4] }));
        let active_ribbon = pipe == Pipe::Ribbon && (m[0] > 0.0 || m[1] > 0.0);
        if pipe == Pipe::Ribbon {
            summary.ribbon_moving |= !still && active_ribbon;
        } else if fam == 19 {
            let wave_live = ctx.st.headless || ctx.st.player.playing || ctx.flow > 0.0;
            summary.moving |= !still && wave_live;
            summary.audio_reactive |= !still && ctx.st.player.playing;
            summary.flows = true;
        } else {
            summary.audio_reactive |= !still;
            summary.moving |= !still && (m[0] > 0.0 || ctx.flow > 0.0);
            summary.flows = true;
        }
    }

    pub(super) fn stage_butterfly(&mut self, gpu: &mut Gpu, slot_ref: SlotRef<'_>, ctx: &FrameCtx<'_>, summary: &mut SlotSummary) {
        let SlotRef { idx: slot_idx, inst: i, scale: k, data: d } = slot_ref;
        summary.shapes_present = true;
        let Some(b) = ctx.st.swarm.bugs.get(d[0].max(0.0) as usize) else { return };
        let mut u = base(i, k, ctx.pass_size, ctx.srgb, 0.0, 0.0, true);
        u.p0 = [8.0, d[1], d[2], self.shape_t];
        u.p2 = [b.heading, b.open, b.bank, b.z];
        u.ink = rgb4(ctx.ink, 1.0);
        let u = gpu.stage(ctx.device, &u);
        self.jobs.push((slot_idx, Job { pipe: Pipe::Butterfly, u, region: None, tag: 0, shared: false, sigma: 0.0, bounds: [0.0; 4] }));
    }
}
