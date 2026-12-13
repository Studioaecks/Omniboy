//! Drawing: the game picture, and Omniboy's own few screens.
//!
//! Everything Omniboy draws for itself is original: flat colours and a
//! public-domain 8x8 font. No game artwork is used.

use font8x8::legacy::BASIC_LEGACY;

pub const INK: u32 = 0x1C1A14;
pub const YELLOW: u32 = 0xF8D030;
pub const CREAM: u32 = 0xFFF6D5;
pub const SHADE: u32 = 0x8A6F1E;

/// How many times finer than its own size a picture of `picture` pixels
/// can be drawn on a screen of `screen` pixels and still fit: whole
/// times only, at least once and at most `most` times.
pub fn fineness(screen: (u32, u32), picture: (u32, u32), most: u32) -> u32 {
    (screen.0 / picture.0.max(1))
        .min(screen.1 / picture.1.max(1))
        .clamp(1, most.max(1))
}

/// How a game picture is fitted into the window.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fit {
    /// Every game pixel becomes a square of whole screen pixels. Right for
    /// pixel art, which turns uneven at any other size.
    Whole,
    /// As large as the window allows, smoothed. Right for games drawn in
    /// 3D, and the only way a tall picture gets bigger on a small screen.
    Fill,
}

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

    /// Draws the game picture as large as `fit` allows, centred, on a dark
    /// surround. `brightness` runs from 0 (black) to 256. The top `banner`
    /// rows of the window are kept free of it.
    ///
    /// This runs for every frame over every pixel of the window, so on a
    /// large screen it is most of what Omniboy itself costs: each pixel is
    /// written once, and whatever repeats is worked out once and copied.
    pub fn game(
        &mut self,
        frame: &[u32],
        fw: usize,
        fh: usize,
        brightness: u32,
        fit: Fit,
        banner: usize,
    ) {
        let place = (frame.len() >= fw * fh)
            .then(|| picture_rect(self.width, self.height, fw, fh, fit, banner))
            .flatten();
        let Some((ox, oy, dw, dh)) = place else {
            self.fill(INK);
            return;
        };
        // The part of the picture that is inside the window: all of it,
        // unless the window is smaller than the game's own picture.
        let (ox, oy) = (ox.min(self.width), oy.min(self.height));
        let (w, h) = (dw.min(self.width - ox), dh.min(self.height - oy));
        self.surround(ox, oy, w, h);
        if dw % fw != 0 || dh % fh != 0 || dw / fw != dh / fh {
            self.game_smoothed(frame, fw, fh, (ox, oy, dw, dh), (w, h), brightness);
            return;
        }
        // Every game pixel is a square: a row of the game is drawn once
        // and copied down the height of its squares.
        let scale = dw / fw;
        for (line, source) in frame.chunks_exact(fw).take(fh).enumerate() {
            let top = line * scale;
            if top >= h {
                break;
            }
            let start = (oy + top) * self.width + ox;
            let squares = self.pixels[start..start + w].chunks_mut(scale);
            if brightness >= 256 {
                for (square, &colour) in squares.zip(source) {
                    square.fill(colour);
                }
            } else {
                for (square, &colour) in squares.zip(source) {
                    square.fill(dim(colour, brightness));
                }
            }
            for below in 1..scale.min(h - top) {
                self.pixels
                    .copy_within(start..start + w, start + below * self.width);
            }
        }
    }

    /// Fills the window around a picture of `w` by `h` pixels whose corner
    /// is at (`x`, `y`), and leaves the picture's own place alone.
    fn surround(&mut self, x: usize, y: usize, w: usize, h: usize) {
        let width = self.width;
        self.pixels[..y * width].fill(INK);
        for row in self.pixels[y * width..(y + h) * width].chunks_exact_mut(width) {
            row[..x].fill(INK);
            row[x + w..].fill(INK);
        }
        self.pixels[(y + h) * width..].fill(INK);
    }

    /// Draws the game picture at a size that is not a whole multiple of
    /// its own: every screen pixel is blended from the four game pixels
    /// around the spot it shows. `(w, h)` is how much of the drawn size
    /// is inside the window.
    fn game_smoothed(
        &mut self,
        frame: &[u32],
        fw: usize,
        fh: usize,
        (ox, oy, dw, dh): (usize, usize, usize, usize),
        (w, h): (usize, usize),
        brightness: u32,
    ) {
        // For a pixel of the drawn picture: the game pixel before the spot
        // it shows, the one after, and how far between them it is, out of
        // 256.
        let spot = |at: usize, drawn: usize, source: usize| {
            let pos = (((at * 2 + 1) * source * 256) / (drawn * 2)).saturating_sub(128);
            let first = (pos / 256).min(source - 1);
            let second = (first + 1).min(source - 1);
            (first, second, (pos % 256) as u32)
        };
        let across: Vec<(usize, usize, u32)> = (0..w).map(|x| spot(x, dw, fw)).collect();
        let place = |y: usize| (oy + y) * self.width + ox;
        if dh < fh {
            // Drawn smaller, no row of the game shows twice: each pixel
            // is blended straight from the picture.
            for y in 0..h {
                let (y0, y1, down) = spot(y, dh, fh);
                let upper = &frame[y0 * fw..(y0 + 1) * fw];
                let lower = &frame[y1 * fw..(y1 + 1) * fw];
                let start = place(y);
                let row = self.pixels[start..start + w].iter_mut();
                for (out, &(x0, x1, along)) in row.zip(&across) {
                    let top = blend(upper[x0], upper[x1], along);
                    let bottom = blend(lower[x0], lower[x1], along);
                    *out = dim(blend(top, bottom, down), brightness);
                }
            }
            return;
        }
        // A row of the game stretched to the drawn width. A picture drawn
        // larger shows each of its rows on several rows of the screen, so
        // the two rows a screen row lies between are kept from one screen
        // row to the next.
        let stretch = |row: usize, into: &mut Vec<u32>| {
            let line = &frame[row * fw..(row + 1) * fw];
            into.clear();
            into.extend(
                across
                    .iter()
                    .map(|&(x0, x1, along)| blend(line[x0], line[x1], along)),
            );
        };
        let (mut upper, mut lower) = (Vec::with_capacity(w), Vec::with_capacity(w));
        let (mut upper_is, mut lower_is) = (None, None);
        for y in 0..h {
            let (y0, y1, down) = spot(y, dh, fh);
            if upper_is != Some(y0) {
                if lower_is == Some(y0) {
                    // The row below has become the row above.
                    std::mem::swap(&mut upper, &mut lower);
                    std::mem::swap(&mut upper_is, &mut lower_is);
                } else {
                    stretch(y0, &mut upper);
                    upper_is = Some(y0);
                }
            }
            if lower_is != Some(y1) {
                stretch(y1, &mut lower);
                lower_is = Some(y1);
            }
            let start = place(y);
            let row = self.pixels[start..start + w].iter_mut();
            if brightness >= 256 {
                for ((out, &top), &bottom) in row.zip(&upper).zip(&lower) {
                    *out = blend(top, bottom, down);
                }
            } else {
                for ((out, &top), &bottom) in row.zip(&upper).zip(&lower) {
                    *out = dim(blend(top, bottom, down), brightness);
                }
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
        text_scale(self.width, self.height)
    }
}

/// A text scale that suits a window of this size.
pub fn text_scale(width: usize, height: usize) -> i32 {
    ((width / 320).min(height / 200)).clamp(1, 8) as i32
}

/// The height of a line of text at a text scale, with its spacing.
pub fn line_height(scale: i32) -> i32 {
    12 * scale
}

/// The height of the strip along the top of the window that tells the
/// player what to show next during a lesson.
pub fn banner_height(width: usize, height: usize) -> usize {
    3 * line_height(text_scale(width, height)) as usize
}

/// The two screens of a dual-screen game side by side. The core draws
/// them as one picture of `fw` by `fh` pixels, one above the other: the
/// upper half goes to the left and the lower half to the right, into
/// `beside`. Returns the size of that picture, twice as wide and half as
/// tall.
pub fn side_by_side(frame: &[u32], fw: usize, fh: usize, beside: &mut Vec<u32>) -> (usize, usize) {
    let half = fh / 2;
    beside.clear();
    beside.reserve(2 * fw * half);
    let (upper, lower) = frame[..fw * half * 2].split_at(fw * half);
    for (left, right) in upper.chunks_exact(fw).zip(lower.chunks_exact(fw)) {
        beside.extend_from_slice(left);
        beside.extend_from_slice(right);
    }
    (2 * fw, half)
}

/// Where a game picture of `fw` by `fh` pixels goes in a window: as large
/// as `fit` allows, centred in what is left below the top `banner` rows.
/// Returns (left, top, width, height), or None for an empty picture or
/// window.
pub fn picture_rect(
    width: usize,
    height: usize,
    fw: usize,
    fh: usize,
    fit: Fit,
    banner: usize,
) -> Option<(usize, usize, usize, usize)> {
    let height = height.saturating_sub(banner);
    if fw == 0 || fh == 0 || width == 0 || height == 0 {
        return None;
    }
    let (dw, dh) = match fit {
        Fit::Whole => {
            let scale = (width / fw).min(height / fh).max(1);
            (fw * scale, fh * scale)
        }
        // Whichever of width and height runs out first sets the size.
        Fit::Fill if width * fh <= height * fw => (width, (fh * width / fw).max(1)),
        Fit::Fill => ((fw * height / fh).max(1), height),
    };
    Some((
        width.saturating_sub(dw) / 2,
        banner + height.saturating_sub(dh) / 2,
        dw,
        dh,
    ))
}

/// A colour between `a` and `b`: `t` runs from 0 (all `a`) to 256.
fn blend(a: u32, b: u32, t: u32) -> u32 {
    let part = |mask: u32| (((a & mask) * (256 - t) + (b & mask) * t) >> 8) & mask;
    part(0xFF00FF) | part(0x00FF00)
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
    #[test]
    fn two_screens_are_put_side_by_side() {
        use super::{Fit, picture_rect, side_by_side};
        // A picture of two screens, 3 wide and 2 tall each: the upper
        // one counts from 10, the lower one from 20.
        let frame: Vec<u32> = (10..16).chain(20..26).collect();
        let mut beside = vec![99; 3];
        assert_eq!(side_by_side(&frame, 3, 4, &mut beside), (6, 2));
        assert_eq!(
            beside,
            [10, 11, 12, 20, 21, 22, 13, 14, 15, 23, 24, 25],
            "upper screen left, lower screen right, row by row"
        );
        // Done again into the same place, it is the same picture.
        side_by_side(&frame, 3, 4, &mut beside);
        assert_eq!(beside.len(), 12);
        // An odd row at the bottom is left out, not read past.
        let odd: Vec<u32> = (0..15).collect();
        assert_eq!(side_by_side(&odd, 3, 5, &mut beside), (6, 2));
        assert_eq!(beside, [0, 1, 2, 6, 7, 8, 3, 4, 5, 9, 10, 11]);

        // Why: on a wide screen each of the two screens comes out
        // larger. The dual-screen handheld's 256 x 192 screens on a
        // 1920 x 1080 screen, in whole steps: twice the size stacked,
        // three times side by side.
        let stacked = picture_rect(1920, 1080, 256, 384, Fit::Whole, 0).unwrap();
        let beside = picture_rect(1920, 1080, 512, 192, Fit::Whole, 0).unwrap();
        assert_eq!((stacked.2 / 256, beside.2 / 512), (2, 3));
        // On a small laptop screen both come out the same.
        let stacked = picture_rect(1366, 768, 256, 384, Fit::Whole, 0).unwrap();
        let beside = picture_rect(1366, 768, 512, 192, Fit::Whole, 0).unwrap();
        assert_eq!((stacked.2 / 256, beside.2 / 512), (2, 2));
    }

    #[test]
    fn a_picture_is_drawn_as_fine_as_fits_the_screen_whole_times() {
        use super::fineness;
        let handheld = (400, 480);
        assert_eq!(fineness((1366, 768), handheld, 4), 1);
        assert_eq!(fineness((1920, 1080), handheld, 4), 2);
        assert_eq!(fineness((2560, 1440), handheld, 4), 3);
        assert_eq!(fineness((3840, 2160), handheld, 4), 4);
        assert_eq!(
            fineness((7680, 4320), handheld, 4),
            4,
            "never finer than asked"
        );
        assert_eq!(
            fineness((320, 240), handheld, 4),
            1,
            "never less than its own size"
        );
        assert_eq!(
            fineness((1080, 1920), handheld, 4),
            2,
            "a screen on its side"
        );
    }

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
        c.game(&frame, 4, 2, 256, Fit::Whole, 0);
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
    fn a_tall_picture_fills_a_short_window_when_asked() {
        // The 3D handheld's two screens on a 1366 x 768 laptop.
        assert_eq!(
            picture_rect(1366, 768, 400, 480, Fit::Whole, 0),
            Some((483, 144, 400, 480)),
            "whole numbers leave it small"
        );
        assert_eq!(
            picture_rect(1366, 768, 400, 480, Fit::Fill, 0),
            Some((363, 0, 640, 768))
        );
        // During a lesson the strip of instructions stays clear.
        assert_eq!(banner_height(1366, 768), 108);
        assert_eq!(
            picture_rect(1366, 768, 400, 480, Fit::Fill, 108),
            Some((408, 108, 550, 660))
        );
        // A narrow window is filled across instead.
        assert_eq!(
            picture_rect(300, 768, 400, 480, Fit::Fill, 0),
            Some((0, 204, 300, 360))
        );
        assert_eq!(picture_rect(0, 768, 400, 480, Fit::Fill, 0), None);
        assert_eq!(picture_rect(300, 100, 400, 480, Fit::Fill, 100), None);
    }

    #[test]
    fn a_filled_picture_is_smoothed_and_keeps_its_colours() {
        // Left half black, right half white, drawn one and a half times
        // as large.
        let mut frame = vec![0u32; 4 * 2];
        for row in 0..2 {
            frame[row * 4 + 2] = 0xFFFFFF;
            frame[row * 4 + 3] = 0xFFFFFF;
        }
        let mut pixels = vec![0u32; 6 * 3];
        let mut c = Canvas {
            pixels: &mut pixels,
            width: 6,
            height: 3,
        };
        c.game(&frame, 4, 2, 256, Fit::Fill, 0);
        assert_eq!(pixels[0], 0x000000, "the left edge stays black");
        assert_eq!(pixels[5], 0xFFFFFF, "the right edge stays white");
        let middle = pixels[6 + 2] & 0xFF;
        assert!(
            middle > 0 && middle < 255 || pixels[6 + 3] & 0xFF > 0,
            "the border between them is blended"
        );
        // Every row is the same: the picture has no change from top to
        // bottom.
        assert_eq!(pixels[..6], pixels[12..]);
        // A flat picture stays exactly its colour at any size.
        let flat = vec![0x336699u32; 5 * 3];
        let mut pixels = vec![0u32; 13 * 9];
        let mut c = Canvas {
            pixels: &mut pixels,
            width: 13,
            height: 9,
        };
        c.game(&flat, 5, 3, 256, Fit::Fill, 0);
        assert!(pixels.iter().all(|&p| p == 0x336699 || p == INK));
        assert!(pixels.contains(&0x336699));
    }

    /// The game picture drawn the plain way, one pixel at a time: what
    /// `Canvas::game` has to match, however it goes about it.
    fn plainly(
        frame: &[u32],
        (fw, fh): (usize, usize),
        (width, height): (usize, usize),
        brightness: u32,
        fit: Fit,
        banner: usize,
    ) -> Vec<u32> {
        let mut out = vec![INK; width * height];
        let Some((ox, oy, dw, dh)) = picture_rect(width, height, fw, fh, fit, banner) else {
            return out;
        };
        let whole = dw % fw == 0 && dh % fh == 0 && dw / fw == dh / fh;
        let spot = |at: usize, drawn: usize, source: usize| {
            let pos = (((at * 2 + 1) * source * 256) / (drawn * 2)).saturating_sub(128);
            let first = (pos / 256).min(source - 1);
            (first, (first + 1).min(source - 1), (pos % 256) as u32)
        };
        for y in (0..dh).take_while(|y| oy + y < height) {
            for x in (0..dw).take_while(|x| ox + x < width) {
                let colour = if whole {
                    frame[y * fh / dh * fw + x * fw / dw]
                } else {
                    let (x0, x1, along) = spot(x, dw, fw);
                    let (y0, y1, down) = spot(y, dh, fh);
                    let top = blend(frame[y0 * fw + x0], frame[y0 * fw + x1], along);
                    let bottom = blend(frame[y1 * fw + x0], frame[y1 * fw + x1], along);
                    blend(top, bottom, down)
                };
                out[(oy + y) * width + ox + x] = dim(colour, brightness);
            }
        }
        out
    }

    #[test]
    fn the_picture_is_the_same_as_drawn_one_pixel_at_a_time() {
        // The handhelds' own sizes, the 3D one drawn twice as fine, and an
        // odd one.
        let pictures = [
            (160, 144),
            (240, 160),
            (256, 384),
            (400, 480),
            (800, 960),
            (7, 5),
        ];
        // Windows larger than the picture, smaller than it, narrow, tall,
        // and next to nothing.
        let windows = [
            (640, 576),
            (483, 331),
            (100, 80),
            (150, 768),
            (801, 97),
            (1, 1),
        ];
        let mut drawn = 0;
        for (fw, fh) in pictures {
            let frame: Vec<u32> = (0..fw * fh)
                .map(|i| (i as u32).wrapping_mul(2_654_435_761) >> 8)
                .collect();
            for (width, height) in windows {
                for fit in [Fit::Whole, Fit::Fill] {
                    for banner in [0, 36] {
                        for brightness in [256, 80] {
                            // What the window held before must not show.
                            let mut pixels = vec![0x00FF_00FF; width * height];
                            let mut c = Canvas {
                                pixels: &mut pixels,
                                width,
                                height,
                            };
                            c.game(&frame, fw, fh, brightness, fit, banner);
                            let plain =
                                plainly(&frame, (fw, fh), (width, height), brightness, fit, banner);
                            assert!(
                                pixels == plain,
                                "{fw}x{fh} in {width}x{height}, {fit:?}, banner {banner}, \
                                 brightness {brightness}"
                            );
                            drawn += 1;
                        }
                    }
                }
            }
        }
        assert_eq!(drawn, 6 * 6 * 2 * 2 * 2);
        // A picture that is not all there is not drawn at all.
        let mut pixels = vec![7u32; 64];
        let mut c = Canvas {
            pixels: &mut pixels,
            width: 8,
            height: 8,
        };
        c.game(&[0xFFFFFF; 3], 2, 2, 256, Fit::Whole, 0);
        assert!(pixels.iter().all(|&p| p == INK));
    }

    #[test]
    fn dimming_halves_each_channel() {
        assert_eq!(dim(0x80FF40, 128), 0x407F20);
    }
}
