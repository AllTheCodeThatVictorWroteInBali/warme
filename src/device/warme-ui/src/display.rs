use warme_core::display::{DisplayModeBadge, DisplayModel};
use warme_core::units::TempMilliC;

pub const SCREEN_WIDTH: usize = 400;
pub const SCREEN_HEIGHT: usize = 240;

const HERO_BASELINE_Y: isize = 158;
const FOOTER_BASELINE_Y: isize = 204;
const HERO_DEG_GAP: isize = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Glyph {
    pub width: usize,
    pub height: usize,
    pub bearing_x: isize,
    /// Positive distance from baseline up to the top of the bitmap.
    pub bearing_y: isize,
    pub advance: isize,
    /// Packed 1-bit MSB-first rows (`width.div_ceil(8)` bytes per row).
    pub bits: &'static [u8],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Framebuffer {
    pub width: usize,
    pub height: usize,
    /// 0 = light ground, 1 = dark ink (before `night_invert`).
    pub pixels: Vec<u8>,
}

impl Framebuffer {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            pixels: vec![0; width * height],
        }
    }

    pub fn clear(&mut self, color: u8) {
        self.pixels.fill(color);
    }

    pub fn fill_rect(&mut self, x: isize, y: isize, w: usize, h: usize, color: u8) {
        for dy in 0..h as isize {
            let py = y + dy;
            if py < 0 || py >= self.height as isize {
                continue;
            }
            let row = py as usize * self.width;
            for dx in 0..w as isize {
                let px = x + dx;
                if px >= 0 && px < self.width as isize {
                    self.pixels[row + px as usize] = color;
                }
            }
        }
    }

    /// Packs 1-bit MSB-first rows (50 bytes/row for 400px SHARP Memory LCD).
    /// `render_model` already applies `night_invert` to `pixels`, so pass `false`
    /// unless packing a raw un-inverted buffer.
    pub fn pack_sharp_1bit(&self, invert: bool) -> Vec<u8> {
        let row_bytes = self.width.div_ceil(8);
        let mut out = vec![0u8; row_bytes * self.height];
        for y in 0..self.height {
            for x in 0..self.width {
                let dark = (self.pixels[y * self.width + x] != 0) ^ invert;
                if dark {
                    let byte_idx = y * row_bytes + (x / 8);
                    let bit = 7 - (x % 8);
                    out[byte_idx] |= 1 << bit;
                }
            }
        }
        out
    }
}

fn blit_glyph(fb: &mut Framebuffer, x: isize, y: isize, glyph: &Glyph, ink: u8) {
    let row_bytes = glyph.width.div_ceil(8);
    for gy in 0..glyph.height {
        let py = y + gy as isize;
        if py < 0 || py >= fb.height as isize {
            continue;
        }
        let row_off = gy * row_bytes;
        let fb_row = py as usize * fb.width;
        for gx in 0..glyph.width {
            let px = x + gx as isize;
            if px < 0 || px >= fb.width as isize {
                continue;
            }
            let byte = glyph.bits[row_off + (gx / 8)];
            let bit = 7 - (gx % 8);
            if (byte & (1 << bit)) != 0 {
                fb.pixels[fb_row + px as usize] = ink;
            }
        }
    }
}

fn measure_run(glyphs: &[&Glyph]) -> (isize, isize) {
    let mut min_x = isize::MAX;
    let mut max_x = isize::MIN;
    let mut pen_x = 0isize;

    for g in glyphs {
        let left = pen_x + g.bearing_x;
        let right = left + g.width as isize;
        min_x = min_x.min(left);
        max_x = max_x.max(right);
        pen_x += g.advance;
    }

    if min_x == isize::MAX {
        (0, 0)
    } else {
        (min_x, max_x - min_x)
    }
}

fn draw_run_at(fb: &mut Framebuffer, glyphs: &[&Glyph], mut pen_x: isize, baseline_y: isize, ink: u8) -> isize {
    for g in glyphs {
        blit_glyph(fb, pen_x + g.bearing_x, baseline_y - g.bearing_y, g, ink);
        pen_x += g.advance;
    }
    pen_x
}

fn draw_centered_run(fb: &mut Framebuffer, glyphs: &[&Glyph], baseline_y: isize, ink: u8) {
    let (min_x, width) = measure_run(glyphs);
    let target_left = (fb.width as isize - width) / 2;
    let pen_x = target_left - min_x;
    draw_run_at(fb, glyphs, pen_x, baseline_y, ink);
}

fn draw_hero_run(fb: &mut Framebuffer, hero_text: &str, baseline_y: isize, ink: u8) {
    let deg_idx = hero_text.find('°').unwrap_or(hero_text.len());
    let (core_text, suffix_text) = hero_text.split_at(deg_idx);

    let core_glyphs: Vec<&Glyph> = core_text.chars().map(hero_glyph).collect();
    let suffix_glyphs: Vec<&Glyph> = suffix_text.chars().map(hero_glyph).collect();

    let (core_min_x, core_width) = measure_run(&core_glyphs);
    let target_left = (fb.width as isize - core_width) / 2;
    let pen_x = target_left - core_min_x;

    let after_core_pen_x = draw_run_at(fb, &core_glyphs, pen_x, baseline_y, ink);
    if !suffix_glyphs.is_empty() {
        draw_run_at(fb, &suffix_glyphs, after_core_pen_x + HERO_DEG_GAP, baseline_y, ink);
    }
}

fn draw_flame(fb: &mut Framebuffer, x_left: isize, baseline_y: isize, ink: u8) {
    // Minimal centered flame glyph (~16x22) aligned to the footer baseline.
    let cx = x_left + 8;
    let rows: &[(isize, usize)] = &[
        (-20, 2),
        (-18, 4),
        (-16, 6),
        (-14, 8),
        (-12, 10),
        (-10, 12),
        (-8, 14),
        (-6, 14),
        (-4, 12),
        (-2, 10),
        (0, 6),
    ];
    for &(dy, w) in rows {
        fb.fill_rect(cx - (w as isize / 2), baseline_y + dy, w, 2, ink);
    }
}

fn format_temp_f_digits(temp: TempMilliC) -> String {
    let c = temp.0 as f64 / 1000.0;
    let f = (c * 9.0 / 5.0 + 32.0).round() as i32;
    format!("{f}")
}

#[cfg(feature = "baked-font")]
fn hero_glyph(ch: char) -> &'static Glyph {
    crate::font_baked::hero_glyph(ch)
}

#[cfg(not(feature = "baked-font"))]
fn hero_glyph(ch: char) -> &'static Glyph {
    // Temporary placeholder metrics until `src/font_baked.rs` is generated from Coolvetica.
    static FALLBACK_DEG: Glyph = Glyph {
        width: 18,
        height: 18,
        bearing_x: 6,
        bearing_y: 108,
        advance: 32,
        bits: &[
            0x07, 0xE0, 0x00, 0x1F, 0xF8, 0x00, 0x38, 0x1C, 0x00, 0x70, 0x0E, 0x00, 0x60, 0x06,
            0x00, 0x60, 0x06, 0x00, 0x70, 0x0E, 0x00, 0x38, 0x1C, 0x00, 0x1F, 0xF8, 0x00, 0x07,
            0xE0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ],
    };
    static FALLBACK_DASH: Glyph = Glyph {
        width: 48,
        height: 14,
        bearing_x: 4,
        bearing_y: 56,
        advance: 58,
        bits: &[0xFF; 84],
    };
    static FALLBACK_DIGIT: Glyph = Glyph {
        width: 56,
        height: 104,
        bearing_x: 4,
        bearing_y: 104,
        advance: 66,
        bits: &[0xFF; 928],
    };

    match ch {
        '°' => &FALLBACK_DEG,
        '-' => &FALLBACK_DASH,
        _ => &FALLBACK_DIGIT,
    }
}

#[cfg(feature = "baked-font")]
fn label_glyph(ch: char) -> &'static Glyph {
    crate::font_baked::label_glyph(ch)
}

#[cfg(not(feature = "baked-font"))]
fn label_glyph(ch: char) -> &'static Glyph {
    static FALLBACK_SMALL: Glyph = Glyph {
        width: 10,
        height: 14,
        bearing_x: 1,
        bearing_y: 14,
        advance: 13,
        bits: &[0xAA; 28],
    };
    static FALLBACK_SPACE: Glyph = Glyph {
        width: 0,
        height: 0,
        bearing_x: 0,
        bearing_y: 0,
        advance: 8,
        bits: &[],
    };

    match ch {
        ' ' => &FALLBACK_SPACE,
        _ => &FALLBACK_SMALL,
    }
}

/// Editorial wall-unit layout: target temperature digits/dashes centered on the
/// panel with `°` hanging off the right; quiet `ROOM <temp>` label and flame
/// icon centered as one baseline group.
pub fn render_model(fb: &mut Framebuffer, model: &DisplayModel) {
    let (bg, ink) = if model.night_invert { (1, 0) } else { (0, 1) };
    fb.clear(bg);

    let hero_text = match model.mode {
        DisplayModeBadge::Off => "--°".to_string(),
        DisplayModeBadge::Heat | DisplayModeBadge::Override => match model.target_temp {
            Some(t) => format!("{}°", format_temp_f_digits(t)),
            None => "--°".to_string(),
        },
    };

    draw_hero_run(fb, &hero_text, HERO_BASELINE_Y, ink);

    let room_text = format!("ROOM {}°", format_temp_f_digits(model.room_temp));
    let room_glyphs: Vec<&Glyph> = room_text.chars().map(label_glyph).collect();
    let (room_min_x, room_w) = measure_run(&room_glyphs);

    let flame_gap = if model.heating_active { 18 } else { 0 };
    let flame_w = if model.heating_active { 16 } else { 0 };
    let total_footer_w = room_w + flame_gap + flame_w;
    let footer_left = (fb.width as isize - total_footer_w) / 2;

    let pen_x = footer_left - room_min_x;
    draw_run_at(fb, &room_glyphs, pen_x, FOOTER_BASELINE_Y, ink);

    if model.heating_active {
        draw_flame(fb, footer_left + room_w + flame_gap, FOOTER_BASELINE_Y, ink);
    }

    // Minimal corner indicators only when state warrants attention.
    if model.sensor_stale {
        fb.fill_rect(16, 16, 6, 6, ink);
    }
    if model.override_active {
        fb.fill_rect(SCREEN_WIDTH as isize - 22, 16, 6, 6, ink);
    }
}

#[cfg(feature = "png-snapshots")]
pub fn render_story_png(model: &DisplayModel) -> Result<Vec<u8>, png::EncodingError> {
    let mut fb = Framebuffer::new(SCREEN_WIDTH, SCREEN_HEIGHT);
    render_model(&mut fb, model);

    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, SCREEN_WIDTH as u32, SCREEN_HEIGHT as u32);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;

        // `render_model` already applies `night_invert`, so 0 = light, 1 = dark.
        let gray: Vec<u8> = fb
            .pixels
            .iter()
            .map(|&px| if px == 0 { 0xFF } else { 0x00 })
            .collect();
        writer.write_image_data(&gray)?;
    }
    Ok(out)
}