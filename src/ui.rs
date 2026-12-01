//! Drawing: the game picture, and Omniboy's own few screens.
//!
//! Everything Omniboy draws for itself is original: flat colours and a
//! public-domain 8x8 font. No game artwork is used.

use font8x8::legacy::BASIC_LEGACY;

pub const INK: u32 = 0x1C1A14;
pub const YELLOW: u32 = 0xF8D030;
pub const CREAM: u32 = 0xFFF6D5;
pub const SHADE: u32 = 0x8A6F1E;

/// A window-sized picture, 0x00RRGGBB per pixel.
pub struct Canvas<'a> {
    pub pixels: &'a mut [u32],
    pub width: usize,
    pub height: usize,
}

impl Canvas<'_> {
    pub fn fill(&mut self, colour: u32) {
        self.pixels.fill(colour);
    }

    pub fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, colour: u32) {
        let x0 = x.clamp(0, self.width as i32) as usize;
        let x1 = (x + w).clamp(0, self.width as i32) as usize;
        let y0 = y.clamp(0, self.height as i32) as usize;
        let y1 = (y + h).clamp(0, self.height as i32) as usize;
        for row in y0..y1 {
            self.pixels[row * self.width + x0..row * self.width + x1].fill(colour);
        }
    }

    /// Draws text with its top-left corner at (x, y). Each font pixel
    /// becomes a `scale` x `scale` square.
    pub fn text(&mut self, x: i32, y: i32, scale: i32, colour: u32, text: &str) {
        let mut cx = x;
        for ch in text.chars() {
            let glyph = BASIC_LEGACY
                .get(ch as usize)
                .copied()
                .unwrap_or(BASIC_LEGACY[b'?' as usize]);
            for (gy, bits) in glyph.iter().enumerate() {
                for gx in 0..8 {
                    if bits & (1 << gx) != 0 {
                        self.rect(cx + gx * scale, y + gy as i32 * scale, scale, scale, colour);
                    }
                }
            }
            cx += 8 * scale;
        }
    }

    pub fn text_centred(&mut self, y: i32, scale: i32, colour: u32, text: &str) {
        let w = text.chars().count() as i32 * 8 * scale;
        self.text((self.width as i32 - w) / 2, y, scale, colour, text);
    }

    /// Draws the game picture as large as fits with whole-number scaling,
    /// centred, on a dark surround. `brightness` runs from 0 (black) to 256.
    pub fn game(&mut self, frame: &[u32], fw: usize, fh: usize, brightness: u32) {
        self.fill(INK);
        if frame.len() < fw * fh {
            return;
        }
        let Some((ox, oy, dw, dh)) = picture_rect(self.width, self.height, fw, fh) else {
            return;
        };
        let scale = dw / fw;
        for y in 0..dh.min(self.height) {
            let src = &frame[(y / scale) * fw..(y / scale + 1) * fw];
            let row = &mut self.pixels[(oy + y) * self.width..(oy + y + 1) * self.width];
            for x in 0..dw.min(self.width) {
                row[ox + x] = dim(src[x / scale], brightness);
            }
        }
    }

    /// Darkens everything already drawn.
    pub fn dim_all(&mut self, brightness: u32) {
        for p in self.pixels.iter_mut() {
            *p = dim(*p, brightness);
        }
    }

    /// A text scale that suits the window size.
    pub fn text_scale(&self) -> i32 {
        ((self.width / 320).min(self.height / 200)).clamp(1, 8) as i32
    }
}

/// Where a game picture of `fw` by `fh` pixels goes in a window: as large
/// as fits with whole-number scaling, centred. Returns (left, top, width,
/// height), or None for an empty picture.
pub fn picture_rect(
    width: usize,
    height: usize,
    fw: usize,
    fh: usize,
) -> Option<(usize, usize, usize, usize)> {
    if fw == 0 || fh == 0 {
        return None;
    }
    let scale = (width / fw).min(height / fh).max(1);
    let (dw, dh) = (fw * scale, fh * scale);
    Some((
        width.saturating_sub(dw) / 2,
        height.saturating_sub(dh) / 2,
        dw,
        dh,
    ))
}

fn dim(colour: u32, brightness: u32) -> u32 {
    if brightness >= 256 {
        return colour;
    }
    let ch = |shift: u32| (((colour >> shift) & 0xFF) * brightness / 256) << shift;
    ch(16) | ch(8) | ch(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_is_centred_and_scaled_by_whole_numbers() {
        let frame = vec![0xFFFFFF; 4 * 2];
        let mut pixels = vec![0u32; 10 * 6];
        let mut c = Canvas {
            pixels: &mut pixels,
            width: 10,
            height: 6,
        };
        c.game(&frame, 4, 2, 256);
        // Scale 2 gives an 8x4 picture with a 1 pixel surround.
        assert_eq!(pixels[0], INK);
        assert_eq!(pixels[10 + 1], 0xFFFFFF);
        assert_eq!(pixels[4 * 10 + 8], 0xFFFFFF);
        assert_eq!(pixels[5 * 10 + 8], INK);
    }

    #[test]
    fn drawing_outside_the_canvas_is_ignored() {
        let mut pixels = vec![0u32; 4 * 4];
        let mut c = Canvas {
            pixels: &mut pixels,
            width: 4,
            height: 4,
        };
        c.rect(-5, -5, 100, 100, 7);
        c.text(-20, 2, 3, 9, "Omniboy");
        assert!(pixels.iter().all(|&p| p == 7 || p == 9));
    }

    #[test]
    fn dimming_halves_each_channel() {
        assert_eq!(dim(0x80FF40, 128), 0x407F20);
    }
}
