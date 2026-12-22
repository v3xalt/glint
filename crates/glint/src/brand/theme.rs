use std::sync::atomic::{AtomicBool, Ordering};

use rune::color::{Color, srgb_decode};
use rune::{Family, TextStyle};

pub fn rgb(hex: u32) -> Color {
    Color { r: srgb_decode(((hex >> 16) & 255) as f32 / 255.0), g: srgb_decode(((hex >> 8) & 255) as f32 / 255.0), b: srgb_decode((hex & 255) as f32 / 255.0), a: 1.0 }
}

pub fn like_red() -> Color {
    rgb(0xff385c)
}

pub fn rgba(hex: u32, a: f32) -> Color {
    rgb(hex).alpha(a)
}

pub fn fade(c: Color, factor: f32) -> Color {
    c.alpha(c.a * factor.clamp(0.0, 1.0))
}

pub fn srgb(c: [f32; 3]) -> Color {
    Color { r: srgb_decode(c[0].clamp(0.0, 1.0)), g: srgb_decode(c[1].clamp(0.0, 1.0)), b: srgb_decode(c[2].clamp(0.0, 1.0)), a: 1.0 }
}

pub fn hex_to_f3(hex: u32) -> [f32; 3] {
    [((hex >> 16) & 255) as f32 / 255.0, ((hex >> 8) & 255) as f32 / 255.0, (hex & 255) as f32 / 255.0]
}

static LIGHT: AtomicBool = AtomicBool::new(false);
/// Pure black for OLED panels: the dark theme with true `#000000` page and chrome.
static OLED: AtomicBool = AtomicBool::new(false);

pub fn set_light(on: bool) {
    LIGHT.store(on, Ordering::Relaxed);
}

pub fn light() -> bool {
    LIGHT.load(Ordering::Relaxed)
}

pub fn set_oled(on: bool) {
    OLED.store(on, Ordering::Relaxed);
}

/// OLED black applies only while the dark theme is showing.
pub fn oled() -> bool {
    OLED.load(Ordering::Relaxed) && !light()
}

const DARK_CHROME: u32 = 0x050507;
const DARK_CANVAS: u32 = 0x0c0d11;
const DARK_INK: u32 = 0xffffff;
const OLED_BLACK: u32 = 0x000000;
const OLED_SURFACE: u32 = 0x0a0a0c;
const OLED_RAISED: u32 = 0x141416;
const LIGHT_CHROME: u32 = 0xededf0;
const LIGHT_CANVAS: u32 = 0xffffff;
const LIGHT_INK: u32 = 0x161618;

pub fn canvas() -> [f32; 3] {
    hex_to_f3(if light() {
        LIGHT_CANVAS
    } else if oled() {
        OLED_BLACK
    } else {
        DARK_CANVAS
    })
}

pub fn chrome_bg() -> Color {
    rgb(if light() {
        LIGHT_CHROME
    } else if oled() {
        OLED_BLACK
    } else {
        DARK_CHROME
    })
}

pub fn ink() -> [f32; 3] {
    hex_to_f3(if light() { LIGHT_INK } else { DARK_INK })
}

fn ink_hex() -> u32 {
    if light() { LIGHT_INK } else { DARK_INK }
}

pub fn bg() -> Color {
    rgb(if light() {
        LIGHT_CANVAS
    } else if oled() {
        OLED_BLACK
    } else {
        DARK_CANVAS
    })
}

pub fn text() -> Color {
    rgba(ink_hex(), 0.96)
}
pub fn text2() -> Color {
    rgba(ink_hex(), if light() { 0.58 } else { 0.56 })
}
pub fn text3() -> Color {
    rgba(ink_hex(), if light() { 0.38 } else { 0.36 })
}
pub fn veil(a: f32) -> Color {
    rgba(ink_hex(), a)
}
pub fn hairline() -> Color {
    if light() { rgba(0x000000, 0.075) } else { rgba(0xffffff, 0.09) }
}
pub fn pop() -> Color {
    rgb(if light() {
        0xfafafc
    } else if oled() {
        OLED_SURFACE
    } else {
        0x101114
    })
}
pub fn glass_fill() -> Color {
    if light() { rgba(0x000000, 0.055) } else { rgba(0xffffff, 0.07) }
}
pub fn glass_border() -> Color {
    if light() { rgba(0x000000, 0.08) } else { rgba(0xffffff, 0.12) }
}
pub fn glass_border_strong() -> Color {
    if light() { rgba(0x000000, 0.13) } else { rgba(0xffffff, 0.20) }
}
pub fn glass_hover() -> Color {
    if light() { rgba(0x000000, 0.085) } else { rgba(0xffffff, 0.11) }
}
pub fn glass_press() -> Color {
    if light() { rgba(0x000000, 0.125) } else { rgba(0xffffff, 0.16) }
}
pub fn sheet_fill(alpha: f32) -> Color {
    let a = alpha.clamp(0.0, 1.0);
    if light() {
        rgba(0xf7f7fa, 0.98 * a)
    } else if oled() {
        rgba(0x0e0e10, 0.98 * a)
    } else {
        rgba(0x16171d, 0.98 * a)
    }
}
pub fn sheet_border(alpha: f32) -> Color {
    let a = alpha.clamp(0.0, 1.0);
    if light() { rgba(0x000000, 0.08 * a) } else { rgba(0xffffff, 0.10 * a) }
}
pub fn menu_fill(alpha: f32) -> Color {
    let a = alpha.clamp(0.0, 1.0);
    if light() {
        rgba(0xf8f8fb, 0.84 * a)
    } else if oled() {
        rgba(0x0c0c0e, 0.88 * a)
    } else {
        rgba(0x111216, 0.74 * a)
    }
}
pub fn menu_border(alpha: f32) -> Color {
    let a = alpha.clamp(0.0, 1.0);
    if light() { rgba(0x000000, 0.095 * a) } else { rgba(0xffffff, 0.155 * a) }
}
pub fn block_fill() -> Color {
    if light() { rgba(0x000000, 0.035) } else { rgba(0xffffff, 0.045) }
}
pub fn block_raised() -> Color {
    if light() {
        rgba(0x000000, 0.065)
    } else if oled() {
        rgba(0xffffff, 0.075)
    } else {
        rgba(0xffffff, 0.095)
    }
}
pub fn block_sep() -> Color {
    if light() { rgba(0x000000, 0.065) } else { rgba(0xffffff, 0.075) }
}
pub fn chip_fill(alpha: f32) -> Color {
    let a = alpha.clamp(0.0, 1.0);
    if light() {
        rgba(0xffffff, 0.78 * a)
    } else if oled() {
        rgba(0x101012, 0.78 * a)
    } else {
        rgba(0x0c0d11, 0.66 * a)
    }
}
pub fn chip_hover() -> Color {
    if light() {
        rgba(0xffffff, 0.92)
    } else if oled() {
        rgba(OLED_RAISED, 0.88)
    } else {
        rgba(0x181a22, 0.78)
    }
}
pub fn chip_border(alpha: f32) -> Color {
    let a = alpha.clamp(0.0, 1.0);
    if light() { rgba(0x000000, 0.09 * a) } else { rgba(0xffffff, 0.13 * a) }
}
pub fn scrim(alpha: f32) -> Color {
    let a = alpha.clamp(0.0, 1.0);
    rgba(0x000000, (if light() { 0.24 } else { 0.54 }) * a)
}
pub fn solid() -> Color {
    rgb(ink_hex())
}
pub fn on_solid() -> Color {
    rgb(if light() { 0xffffff } else { 0x0a0b0e })
}

pub const ACCENTS: [(&str, u32); 6] = [("adaptive", 0x3d6bff), ("blue", 0x3d6bff), ("lime", 0xc4f02e), ("red", 0xff4a35), ("amber", 0xffb02e), ("mono", 0xeeeeec)];

pub fn accent_srgb(index: usize, adaptive: [f32; 3]) -> [f32; 3] {
    let index = index.min(ACCENTS.len() - 1);
    if index == ACCENTS.len() - 1 {
        return ink();
    }
    let c = if index == 0 { adaptive } else { hex_to_f3(ACCENTS[index].1) };
    let hi = c[0].max(c[1]).max(c[2]);
    let lo = c[0].min(c[1]).min(c[2]);
    let chroma = hi - lo;
    let luma = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    if light() {
        if chroma < 0.14 {
            return ink();
        }
        let scale = if luma > 0.42 { 0.42 / luma } else { 0.86 };
        [(c[0] * scale).clamp(0.0, 1.0), (c[1] * scale).clamp(0.0, 1.0), (c[2] * scale).clamp(0.0, 1.0)]
    } else {
        if chroma < 0.12 && luma < 0.78 {
            return ink();
        }
        if luma < 0.48 {
            let mix = ((0.54 - luma) / (1.0 - luma).max(0.01)).clamp(0.0, 0.72);
            [c[0] + (1.0 - c[0]) * mix, c[1] + (1.0 - c[1]) * mix, c[2] + (1.0 - c[2]) * mix]
        } else {
            c
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Pal {
    pub accent: Color,
}

impl Pal {
    pub fn new(accent_srgb: [f32; 3]) -> Pal {
        Pal { accent: srgb(accent_srgb) }
    }
}

pub const SANS: Family = Family::Named("Onest");
pub const DISPLAY: Family = Family::Named("Cormorant");

const SERIF_W: f32 = 500.0;

const fn display(size: f32, lh: f32) -> TextStyle {
    TextStyle::new(size, SERIF_W).family(DISPLAY).tracking(-size * 0.008).lh(lh)
}

pub const RELEASE: TextStyle = TextStyle::new(32.0, 700.0).family(SANS).tracking(-0.75).lh(37.0);
pub const RELEASE_S: TextStyle = TextStyle::new(25.0, 700.0).family(SANS).tracking(-0.5).lh(30.0);
pub const BYLINE_M: TextStyle = TextStyle::new(14.5, 450.0).family(SANS).lh(20.0);
pub const H1: TextStyle = TextStyle::new(17.5, 600.0).family(SANS).tracking(-0.2).lh(23.0);
pub const SECTION: TextStyle = TextStyle::new(17.5, 600.0).family(SANS).tracking(-0.2).lh(23.0);
pub const H2: TextStyle = TextStyle::new(16.0, 600.0).family(SANS).tracking(-0.1).lh(22.0);
pub const H3: TextStyle = TextStyle::new(14.0, 600.0).family(SANS).lh(19.0);
pub const BODY: TextStyle = TextStyle::new(14.0, 400.0).family(SANS).lh(20.0);
pub const BODY_M: TextStyle = TextStyle::new(14.0, 500.0).family(SANS).lh(20.0);
pub const SMALL: TextStyle = TextStyle::new(12.5, 400.0).family(SANS).lh(17.0);
pub const LEAD: TextStyle = TextStyle::new(15.5, 400.0).family(SANS).lh(24.0);
pub const LABEL: TextStyle = TextStyle::new(12.0, 500.0).family(SANS).tracking(0.1).lh(16.0);
pub const TIME: TextStyle = TextStyle::new(12.5, 450.0).family(SANS).lh(16.0).features("'tnum' 1");
pub const MONO: TextStyle = TextStyle::new(12.0, 450.0).family(SANS).tracking(0.2).lh(16.0).features("'tnum' 1");
pub const BTN: TextStyle = TextStyle::new(14.0, 500.0).family(SANS).lh(20.0);
pub const LYRIC: TextStyle = display(48.0, 55.0);
pub const LYRIC_S: TextStyle = display(42.0, 48.0);
pub const LYRIC_XS: TextStyle = display(35.0, 40.0);
pub const LYRIC_CARD: TextStyle = display(26.0, 32.0);
pub fn lyric_face(style: TextStyle, font: u8) -> TextStyle {
    let mut t = style;
    match font {
        2 => {}
        1 => {
            t.family = SANS;
            t.size *= 0.80;
            t.weight = 600.0;
            t.tracking = -t.size * 0.02;
            t.line_height *= 0.92;
            t.italic = false;
        }
        _ => {
            t.family = Family::Named("Commissioner");
            t.size *= 0.80;
            t.weight = 600.0;
            t.tracking = -t.size * 0.015;
            t.line_height *= 0.92;
            t.italic = false;
        }
    }
    t
}

pub const ASIDE: TextStyle = TextStyle::new(21.0, SERIF_W).family(DISPLAY).lh(26.0);

pub const SOFT: rune::SpringPair = rune_motion::tokens::pair::REFLOW;

pub const FLIGHT: rune::Spring = rune::Spring::new(0.32, 0.0);
pub const FLIGHT_CLOSE: rune::Spring = rune::Spring::new(0.28, 0.0);

pub const SLIDE: rune::Spring = rune::Spring::new(0.30, 0.0);

pub const PAGE_IN: rune::SpringPair = rune::SpringPair::new(rune::Spring::new(0.24, 0.0), rune::Spring::new(0.12, 0.0));
pub const SWAP: rune::SpringPair = rune::SpringPair::new(rune::Spring::new(0.20, 0.0), rune::Spring::new(0.28, 0.0));
pub const ROLL: rune::SpringPair = rune::SpringPair::new(rune::Spring::new(0.24, 0.0), rune::Spring::new(0.10, 0.0));
pub const RISE: rune::SpringPair = rune::SpringPair::new(rune::Spring::new(0.22, 0.0), rune::Spring::new(0.12, 0.0));
