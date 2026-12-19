use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rune::compose::Frame;
use rune::render::{EffectPhase, EffectSite, Instance};
use rune::wgpu;
use rune_fx::{FxFrame, FxOptions, FxRenderer};

use super::gpu::{Binds, Gpu, Pipe, SharedPyr};
use super::slots::{APPEAR_S, BarMem, FrameCtx};
use super::stage_slots::find_cover_rect;
use super::{
    BARS, BARS_READY, BUTTERFLY, FLOW_EASE_S, FLOW_S, GLASS_READY, GPU_UP, Gfx, MOOD_READY, MORPH, OFF_FPS, PIPES_SETTLED_GEN, READY, RIBBON_READY, STAGE_READY, STAT_PYR_BYTES,
    STAT_PYR_COUNT, STAT_UBUFS, TICK_ARMED, TICK_STEP_US, WANTS_TICK, WAVE_READY, off_mask,
};
use crate::app::{Page, Session, State};
use crate::theme;

pub(super) struct Prof {
    set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    read: wgpu::Buffer,
    pending: Arc<AtomicBool>,
    state: u8,
    sum_ms: f64,
    n: u32,
    max_ms: f64,
}

fn art_id(key: Option<&str>) -> usize {
    key.map_or(0, |k| k.bytes().fold(0xcbf2_9ce4_8422_2325u64, |a, b| (a ^ b as u64).wrapping_mul(0x100_0000_01b3)) as usize)
}

fn look_of(f: &Frame<'_, State>, limit: usize) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut eat = |w: u64| {
        h = (h ^ w).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        h ^= h >> 29;
    };
    let st = &f.rt.state;
    eat(u64::from(f.size.0) << 32 | u64::from(f.size.1));
    eat(u64::from(st.settings.reduce_motion) << 8 | u64::from(theme::light()) << 9 | u64::from(theme::oled()) << 10);
    for (n, instance) in f.rt.instances.iter().take(limit).enumerate() {
        if instance.rect[2] <= 0.0 || instance.rect[3] <= 0.0 {
            continue;
        }
        let mark = f.rt.marks.get(n).copied().unwrap_or(0);
        if matches!(mark & 0xff, BARS | MORPH | BUTTERFLY) {
            continue;
        }
        let words = bytemuck::cast_slice::<Instance, u32>(std::slice::from_ref(instance));
        let (pairs, rem) = words.as_chunks::<2>();
        for chunk in pairs {
            eat(u64::from(chunk[0]) | (u64::from(chunk[1]) << 32));
        }
        if let Some(&last) = rem.first() {
            eat(u64::from(last));
        }
        eat(u64::from(mark));
    }
    h
}

impl Gfx {
    pub(super) fn draw(&mut self, f: &mut Frame<'_, State>) {
        let (device, queue, size) = (f.device, f.queue, f.size);
        let pass_size = [size.0, size.1];
        let st = &f.rt.state;
        let reduced = st.settings.reduce_motion;
        let accent = theme::accent_srgb(st.settings.accent, self.smooth.accent);
        let dt = if st.headless {
            f.dt.clamp(0.0, 0.1) as f32
        } else {
            let now = std::time::Instant::now();
            self.prev_frame_at.replace(now).map_or(f.dt.clamp(0.0, 0.1) as f32, |prev| prev.elapsed().as_secs_f32().clamp(0.0, 0.1))
        };
        self.smooth.update(dt, st);
        let t = if reduced { 7.3 } else { f.rt.t as f32 };
        let anim_dt = dt.min(0.05);
        if !reduced {
            self.snow_t += anim_dt;
        }
        let ptr_pt = f.rt.pointer.pos.map(|(x, y)| [x, y]);
        let k = f.rt.instances.first().map_or(1.0, |i| i.params[3]).max(0.5);
        let win_size_pt = if st.win_size.get()[0] > 1.0 && st.win_size.get()[1] > 1.0 { st.win_size.get() } else { [pass_size[0] as f32 / k, pass_size[1] as f32 / k] };
        let snow_on = st.winter_active() || st.blizzard_active() || st.new_year_open || st.new_year_pop.t > 0.002;
        self.snow_sim.step(anim_dt, self.snow_t, win_size_pt, st.settings.snow_density.shader_value(), snow_on, reduced, ptr_pt);
        let srgb = f.srgb_blend();
        let (canvas, ink) = (theme::canvas(), theme::ink());
        let playing_level = self.smooth.level > 0.002;
        if !reduced {
            self.field_t += dt * (0.12 + self.smooth.level * 1.4);
        }
        if st.player.playing || playing_level || !self.flowing {
            self.idle = 0.0;
        } else {
            self.idle += dt;
        }
        let flow = {
            let f = ((FLOW_S + FLOW_EASE_S - self.idle) / FLOW_EASE_S).clamp(0.0, 1.0);
            f * f * (3.0 - 2.0 * f)
        };
        if !reduced {
            let want = if st.player.playing { self.smooth.norm[3] } else { 0.0 };
            self.shape_music += (want - self.shape_music) * (1.0 - (-dt * 3.0).exp());
            self.shape_t += dt * flow * (1.0 + 0.5 * self.shape_music);
            let playing = st.player.playing;
            let tempo_want = if playing { (self.smooth.tempo / 115.0).clamp(0.58, 1.75) } else { 0.85 };
            self.wave_tempo += (tempo_want - self.wave_tempo) * (1.0 - (-dt * 1.1).exp());
            let e_want = if playing { (0.48 * self.smooth.level + 0.32 * self.smooth.norm[3] + 0.20 * self.smooth.beat).clamp(0.0, 1.0) } else { 0.0 };
            self.wave_energy += (e_want - self.wave_energy) * (1.0 - (-dt * 2.2).exp());
            let wave_speed = if playing { (0.36 + 0.92 * self.wave_energy) * self.wave_tempo } else { (0.28 + 0.40 * self.wave_energy) * flow };
            self.wave_t += dt * wave_speed;
            while self.wave_t >= 4.0 {
                self.wave_t -= 4.0;
                self.wave_block = self.wave_block.wrapping_add(1);
            }
        }
        let stage_fx = st.settings.stage.effects;
        let heard = st.player.playing && self.smooth.level > 0.002;
        let song_live = heard && !reduced && stage_fx > 0;
        if stage_fx > 0 {
            self.song.hear(dt, &st.tone, &st.spectrum, &st.drive, self.smooth.norm[3], heard);
        }
        if song_live {
            self.song.advance(dt * (self.smooth.tempo / 120.0).clamp(0.75, 1.5));
        }
        if !reduced && stage_fx > 0 {
            self.song.ground_t += dt * flow;
        }
        let bars_want = if st.player.playing && !reduced { 1.0 } else { 0.0 };
        let rate = if bars_want > self.bars_live { 9.0 } else { 6.0 };
        self.bars_live += (bars_want - self.bars_live) * (1.0 - (-dt * rate).exp());
        if (bars_want - self.bars_live).abs() < 0.002 {
            self.bars_live = bars_want;
        }
        self.bars_t += dt * self.bars_live;
        let bars_were_up = self.bars.iter().any(|b| b.seed >= 0.0 && b.age >= APPEAR_S);
        if self.morph_on && !reduced {
            let speed = 0.84 + 0.28 * self.smooth.level.clamp(0.0, 1.0);
            self.morph_t += dt * speed;
        }
        self.morph_on = false;

        let mut gpu = match self.gpu.take() {
            Some(g) if g.key == f.device_key() => g,
            _ => {
                self.fx = None;
                self.prof = None;
                self.wave_rgb_init = false;
                self.wave_fade = 0.0;
                self.field_fade = 0.0;
                self.snow_fade = 0.0;
                Gpu::new(device, f.device_key())
            }
        };
        if st.session != Session::Live {
            gpu.ensure_pipes(device, f.format, &[Pipe::Field, Pipe::Glass, Pipe::Veil]);
        } else {
            let on_home = st.page == Page::Home && !st.np_open && st.np.t <= 0.001;
            let overlay = st.settings_open
                || st.menu_open
                || st.vol_open
                || st.popover.is_some()
                || st.track_menu.is_some()
                || st.sheet.is_some()
                || st.download_confirm.is_some()
                || st.name_dialog.is_some()
                || st.delete_playlist_confirm.is_some()
                || st.delete_download_confirm.is_some()
                || st.np_open
                || st.np.t > 0.001
                || st.new_year_open
                || st.new_year_pop.t > 0.002
                || st.blizzard_active();
            let wave_up = gpu.wave_ready(f.format);
            let want_bars = st.settings.stage.waveform;
            if st.page == Page::Home {
                if !wave_up {
                    gpu.ensure_pipe(device, f.format, Pipe::Wave);
                } else if st.settings.butterflies {
                    gpu.ensure_pipes(device, f.format, &[Pipe::Field, Pipe::Butterfly]);
                } else {
                    gpu.ensure_pipe(device, f.format, Pipe::Field);
                }
            }
            let np_wanted = st.np_open || st.np.t > 0.001 || (st.current().is_some() && (st.page != Page::Home || wave_up));
            if np_wanted {
                if want_bars {
                    gpu.ensure_pipes(device, f.format, &[Pipe::Stage, Pipe::Bars, Pipe::Ribbon, Pipe::Morph]);
                } else {
                    gpu.ensure_pipes(device, f.format, &[Pipe::Stage, Pipe::Ribbon, Pipe::Morph]);
                }
            }
            if !on_home || overlay || wave_up {
                gpu.ensure_glass(device, f.format);
                if want_bars && st.current().is_some() && !st.np_open && st.np.t <= 0.001 && st.page != Page::Home {
                    gpu.ensure_pipe(device, f.format, Pipe::Bars);
                }
            }
            if st.page == Page::Explore {
                gpu.ensure_pipes(device, f.format, &[Pipe::Mood, Pipe::Ribbon]);
            } else if st.page == Page::Search {
                gpu.ensure_pipe(device, f.format, Pipe::Ribbon);
            }
        }
        let first_gpu = !GPU_UP.load(Ordering::Relaxed) && !GPU_UP.swap(true, Ordering::Relaxed);
        let ready_up = !READY.load(Ordering::Relaxed) && !READY.swap(true, Ordering::Relaxed);
        let glass_up = !GLASS_READY.load(Ordering::Relaxed) && gpu.glass_ready(f.format) && !GLASS_READY.swap(true, Ordering::Relaxed);
        let wave_up = !WAVE_READY.load(Ordering::Relaxed) && gpu.wave_ready(f.format) && !WAVE_READY.swap(true, Ordering::Relaxed);
        let stage_up = !STAGE_READY.load(Ordering::Relaxed) && gpu.stage_ready(f.format) && !STAGE_READY.swap(true, Ordering::Relaxed);
        let bars_up = !BARS_READY.load(Ordering::Relaxed) && gpu.bars_ready(f.format) && !BARS_READY.swap(true, Ordering::Relaxed);
        let mood_up = !MOOD_READY.load(Ordering::Relaxed) && gpu.mood_ready(f.format) && !MOOD_READY.swap(true, Ordering::Relaxed);
        let ribbon_up = !RIBBON_READY.load(Ordering::Relaxed) && gpu.ribbon_ready(f.format) && !RIBBON_READY.swap(true, Ordering::Relaxed);
        let mut building = !gpu.ready();
        let came_up = first_gpu || ready_up || glass_up || wave_up || stage_up || bars_up || mood_up || ribbon_up;
        gpu.begin();
        let step_fade = |cur: &mut f32, ready: bool, dur: f32| {
            if st.headless || reduced {
                *cur = if ready { 1.0 } else { 0.0 };
            } else if ready {
                *cur = (*cur + dt / dur).min(1.0);
            } else {
                *cur = 0.0;
            }
        };
        step_fade(&mut self.wave_fade, gpu.wave_ready(f.format), 0.65);
        step_fade(&mut self.field_fade, gpu.has_pipe(f.format, Pipe::Field), 0.55);
        step_fade(&mut self.snow_fade, gpu.has_pipe(f.format, Pipe::Snow), 0.50);
        if let Some(th) = &st.cover_thumb
            && gpu.set_art(device, queue, art_id(st.palette_key.as_deref()), th)
        {
            self.art_change = 0.0;
        }
        self.art_change = if reduced { 99.0 } else { self.art_change + dt };
        let art_fading = gpu.step_art(queue, dt, reduced);
        let cover_mix = (self.art_change / 1.1).clamp(0.0, 1.0);
        let fps_on = off_mask() & OFF_FPS != 0;
        if fps_on && device.features().contains(wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS) {
            self.prof_begin(device, queue, f.encoder);
        }

        let cover_rect = if st.np_open || st.np.t > 0.001 { find_cover_rect(&f.rt.instances, &f.rt.marks) } else { None };
        let ctx = FrameCtx {
            device,
            queue,
            st,
            pass_size,
            srgb,
            dt,
            t,
            snow_t: if reduced { 7.3 } else { self.snow_t },
            win_size_pt,
            ptr_pt,
            reduced,
            playing_level,
            song_live,
            flow,
            cover_mix,
            canvas,
            ink,
            accent,
            bars_were_up,
            cover_rect,
        };
        let summary = self.prepare_slots(&mut gpu, &f.rt.instances, &f.rt.marks, &ctx);
        for (_, job) in &self.jobs {
            gpu.ensure_pipe(device, f.format, job.pipe);
        }
        building |= !gpu.ready();
        if self.was_building && !building {
            PIPES_SETTLED_GEN.fetch_add(1, Ordering::Relaxed);
        }
        self.was_building = building;

        let snap_limit = self
            .snaps
            .iter()
            .enumerate()
            .rev()
            .find_map(|(pos, &idx)| {
                let next = self.snaps.get(pos + 1).copied().unwrap_or(u32::MAX);
                let start = self.jobs.partition_point(|(n, _)| *n <= idx);
                self.jobs[start..].iter().take_while(|(n, _)| *n < next).any(|(_, j)| matches!(j.pipe, Pipe::Glass | Pipe::Veil)).then_some(idx as usize)
            })
            .unwrap_or(0);
        let pyramid_key = if snap_limit > 0 {
            let look = look_of(f, snap_limit) ^ ((pass_size[0] as u64) << 32) ^ (pass_size[1] as u64);
            let stage_live = st.settings.stage.effects > 0 || (st.settings.backdrop.on && st.settings.backdrop.effect == 2);
            let ui_dynamic = !reduced
                && (summary.ribbon_moving || summary.moving)
                && self
                    .jobs
                    .iter()
                    .take_while(|(n, _)| (*n as usize) < snap_limit)
                    .any(|(_, job)| matches!(job.pipe, Pipe::Bars | Pipe::Mood | Pipe::Butterfly) || (summary.ribbon_moving && job.pipe == Pipe::Ribbon));
            let ambient_dynamic = !reduced
                && (summary.moving || (stage_live && (self.smooth.level > 0.002 || self.song.loud > 0.002)))
                && self.jobs.iter().take_while(|(n, _)| (*n as usize) < snap_limit).any(|(_, job)| job.pipe == Pipe::Wave || (stage_live && job.pipe == Pipe::Stage));
            let key = if ui_dynamic {
                let pyr_hz = if st.window_focused { 60.0 } else { 30.0 };
                look ^ ((f.rt.clock * pyr_hz) as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            } else if ambient_dynamic {
                let pyr_hz = if st.window_focused { 30.0 } else { 15.0 };
                look ^ ((f.rt.clock * pyr_hz) as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            } else {
                look
            };
            self.last_pyr_key = key;
            key
        } else {
            self.last_pyr_key
        };
        self.flowing = summary.flows;
        for m in self.bars.iter_mut().skip(summary.bars_n) {
            m.gone += dt;
            if m.gone > 0.25 {
                *m = BarMem::NEW;
            }
        }
        if summary.shapes_present {
            self.shapes_gone = 0.0;
        } else {
            self.shapes_gone += dt;
            if self.shapes_gone > 0.25 {
                self.shapes.clear();
            }
        }
        let active_screen = st.active_screen();
        let audio_live = active_screen && !reduced && summary.audio_reactive && (self.smooth.level > 0.002 || self.smooth.beat > 0.01 || self.smooth.stirring());
        let want_tick = active_screen && (summary.moving || summary.ribbon_moving || summary.morph_moving || audio_live || art_fading);
        let tick_us = if st.window_focused { 16_667 } else { 33_333 };
        TICK_STEP_US.store(tick_us, Ordering::Relaxed);
        let armed = TICK_ARMED.swap(false, Ordering::Relaxed);
        WANTS_TICK.store(want_tick, Ordering::Relaxed);
        let need_kick = want_tick && !armed;
        let ui_moving = active_screen && (st.ui_animating || st.menu_moving() || st.scroll_restore.is_some());
        self.animating = active_screen && (building || came_up || ui_moving || need_kick);
        self.drew_own = !self.jobs.is_empty() || !self.layers.is_empty();
        if fps_on {
            self.log_fps(f.rt.clock);
        }

        if !self.layers.is_empty() {
            let fx = self.fx.get_or_insert_with(|| FxRenderer::new(device, f.format, FxOptions { dither: true }));
            fx.set_srgb_blend(srgb);
            fx.prepare_with_slots(device, queue, &FxFrame { viewport: [size.0, size.1], scale: 1.0, layers: &self.layers, backdrop: None, sources: &[] }, &self.placements);
        }

        let clear = f.rt.clear_color();
        let timing = self.prof.as_ref().is_some_and(|p| p.state == 0);
        let mut snap: Option<wgpu::TextureView> = None;
        gpu.ensure_uniform_capacity(device, gpu.used() + 16);
        if let Some((buf, bytes)) = gpu.uniform_upload() {
            f.write_buffer(buf, 0, bytes);
        }
        f.ui.prepare(device, queue, &mut f.rt.text.atlas, &f.rt.instances, size);
        let jobs = &self.jobs;
        let snaps = &self.snaps;
        let snap_plans = &self.snap_plans;
        let at = &self.at;
        let fx_opt = &mut self.fx;
        f.ui.draw_with_backdrop(f.encoder, f.target, clear, &mut |phase, s: &EffectSite<'_>| {
            if let Ok(snap_pos) = snaps.binary_search(&s.index) {
                if !s.in_layer
                    && let EffectPhase::Backdrop(enc) = phase
                    && let Some(bd) = s.backdrop
                {
                    if let Some(plan) = snap_plans.get(snap_pos).copied().flatten() {
                        let snap_key = pyramid_key ^ ((snap_pos as u64).wrapping_mul(0x517c_c1b7_2722_0a95));
                        gpu.pyramid(device, enc, bd, plan.u, &plan.region, plan.tag, snap_key);
                        gpu.last_shared_pyr = Some(SharedPyr { dims: plan.region.dims, rect: plan.region.rect, tag: plan.tag, base_div: plan.region.base_div });
                    }
                    let next = snaps.iter().copied().find(|&n| n > s.index).unwrap_or(u32::MAX);
                    let start = jobs.partition_point(|(n, _)| *n <= s.index);
                    for (n, other) in &jobs[start..] {
                        if *n >= next {
                            break;
                        }
                        if !other.shared
                            && let Some(r) = &other.region
                        {
                            gpu.pyramid(device, enc, bd, other.u, r, other.tag, pyramid_key);
                        }
                    }
                    snap = Some(bd.clone());
                }
                return;
            }
            if let Ok(pos) = jobs.binary_search_by_key(&s.index, |(n, _)| *n) {
                let job = &jobs[pos].1;
                if s.in_layer {
                    if job.pipe == Pipe::Veil {
                        return;
                    }
                    if let EffectPhase::Draw(pass) = phase
                        && gpu.ensure_layer_pipe(device, s.format, job.pipe)
                    {
                        let fb = (job.pipe == Pipe::Glass).then(|| gpu.pyr_covering(gpu.rect_of(job.u))).flatten();
                        let fb_reg = fb.map(|sp| (sp.rect, gpu.pyr_levels(sp.dims, sp.tag).unwrap_or(1), sp.base_div));
                        let u = gpu.upload_in_layer(device, queue, job.u, s.origin, s.size, job.pipe == Pipe::Glass, fb_reg);
                        let b = Binds { bd: None, pyr: fb.map(|sp| sp.dims), tag: fb.map_or(job.tag, |sp| sp.tag) };
                        gpu.draw(device, pass, s.format, job.pipe, u, b);
                    }
                    return;
                }
                if let EffectPhase::Draw(pass) = phase {
                    let reads_backdrop = matches!(job.pipe, Pipe::Glass | Pipe::Veil);
                    if job.pipe == Pipe::Veil && snap.is_none() {
                        return;
                    }
                    let (pyr_dims, tag) = if job.pipe == Pipe::Glass && snap.is_none() {
                        match gpu.pyr_covering(gpu.rect_of(job.u)) {
                            Some(sp) => (Some(sp.dims), sp.tag),
                            None => (job.region.map(|r| r.dims), job.tag),
                        }
                    } else {
                        (job.region.map(|r| r.dims), job.tag)
                    };
                    let b = Binds { bd: if reads_backdrop { snap.as_ref() } else { None }, pyr: pyr_dims, tag };
                    gpu.draw(device, pass, s.format, job.pipe, job.u, b);
                }
                return;
            }
            let Ok(k) = at.binary_search(&s.index) else { return };
            let Some(fx) = fx_opt.as_mut() else { return };
            match phase {
                EffectPhase::Backdrop(enc) => {
                    if let Some(bd) = s.backdrop {
                        fx.blur_backdrop(device, queue, enc, bd, k);
                    }
                }
                EffectPhase::Draw(pass) => {
                    if s.in_layer && s.format != f.format {
                        fx.add_format(device, s.format);
                    }
                    fx.draw_layer_in(pass, s.format, s.origin, k);
                }
            }
        });
        gpu.finish(device, queue, pass_size);
        let evict_gen = f.rt.state.art_evict_gen;
        let moving = f.rt.state.menu_moving() || f.rt.state.is_resizing();
        if !moving && (evict_gen != self.last_art_evict_gen || f.rt.clock - self.last_atlas_rest >= 8.0) {
            f.rt.images.rest();
            f.rt.text.rest();
            self.last_art_evict_gen = evict_gen;
            self.last_atlas_rest = f.rt.clock;
        }
        let (pyrs, pyr_bytes, ubufs) = gpu.stats();
        STAT_PYR_COUNT.store(pyrs, Ordering::Relaxed);
        STAT_PYR_BYTES.store(pyr_bytes, Ordering::Relaxed);
        STAT_UBUFS.store(ubufs, Ordering::Relaxed);
        self.gpu = Some(gpu);
        if let (true, Some(p)) = (timing, self.prof.as_mut()) {
            f.encoder.write_timestamp(&p.set, 1);
            f.encoder.resolve_query_set(&p.set, 0..2, &p.resolve, 0);
            f.encoder.copy_buffer_to_buffer(&p.resolve, 0, &p.read, 0, 16);
            p.state = 1;
        }
    }

    fn prof_begin(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder) {
        let p = self.prof.get_or_insert_with(|| Prof {
            set: device.create_query_set(&wgpu::QuerySetDescriptor { label: Some("frame time"), ty: wgpu::QueryType::Timestamp, count: 2 }),
            resolve: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("frame time"),
                size: 16,
                usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }),
            read: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("frame time"),
                size: 16,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            pending: Default::default(),
            state: 0,
            sum_ms: 0.0,
            n: 0,
            max_ms: 0.0,
        });
        if p.state == 1 {
            let flag = p.pending.clone();
            p.read.slice(..).map_async(wgpu::MapMode::Read, move |_| flag.store(true, Ordering::Release));
            p.state = 2;
        }
        let _ = device.poll(wgpu::PollType::Poll);
        if p.state == 2 && p.pending.load(Ordering::Acquire) {
            let v: [u64; 2] = match p.read.slice(..).get_mapped_range() {
                Ok(data) => match data.split_first_chunk::<8>().and_then(|(a, rest)| rest.split_first_chunk::<8>().map(|(b, _)| (*a, *b))) {
                    Some((a, b)) => [u64::from_le_bytes(a), u64::from_le_bytes(b)],
                    None => [0, 0],
                },
                Err(_) => [0, 0],
            };
            p.read.unmap();
            p.state = 0;
            p.pending.store(false, Ordering::Release);
            let ms = v[1].saturating_sub(v[0]) as f64 * f64::from(queue.get_timestamp_period()) / 1.0e6;
            p.sum_ms += ms;
            p.n += 1;
            p.max_ms = p.max_ms.max(ms);
        }
        if p.state == 0 {
            encoder.write_timestamp(&p.set, 0);
        }
    }

    fn log_fps(&mut self, clock: f64) {
        self.frames += 1;
        if clock - self.fps_at >= 1.0 {
            let gpu_ms = self.prof.as_ref().map_or(String::new(), |p| format!(" gpu {:.2} ms avg, {:.2} max over {} frames", p.sum_ms / f64::from(p.n.max(1)), p.max_ms, p.n));
            let n = f64::from(self.frames.max(1));
            eprintln!("fps {:.1} (drawn {}) runtime {:.2} ms, ours {:.2} ms per frame{gpu_ms}", n / (clock - self.fps_at), self.frames, self.upd_ms / n, self.cpu_ms / n);
            let h = self.song.harmony();
            eprintln!("stage: loud {:.2} harmony {:.0} deg x{:.2}", self.song.loud, h[1].atan2(h[0]).to_degrees(), h[2]);
            if let Some(p) = self.prof.as_mut() {
                (p.sum_ms, p.n, p.max_ms) = (0.0, 0, 0.0);
            }
            (self.frames, self.upd_ms, self.cpu_ms, self.fps_at) = (0, 0.0, 0.0, clock);
        }
    }
}
