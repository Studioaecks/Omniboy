//! Recognising a moment of a game by how its picture looks.
//!
//! Omniboy normally spots the bedroom PC in the game's memory. Some cores
//! do not show their memory, and some games keep moving theirs about. The
//! picture is always there, so a taught game can also be recognised by it:
//! the squares of the screen that the PC's message fills, and squares of
//! the room around it, each remembered as one average colour.
//!
//! Only colours measured from what the player's own game showed are kept,
//! in the player's own data folder. Nothing here is game artwork, and none
//! of it is part of Omniboy.

use serde::Deserialize;

/// Side of the squares a picture is cut into, in pixels.
pub const CELL: usize = 8;

/// How far apart two colours are: the largest difference in red, green or
/// blue.
pub fn apart(a: [u8; 3], b: [u8; 3]) -> u8 {
    (0..3).map(|i| a[i].abs_diff(b[i])).max().unwrap_or(0)
}

/// The average colour of a stretch of a picture. `frame` holds 0x00RRGGBB
/// pixels in rows of `width`. An empty stretch is black.
fn average(frame: &[u32], width: usize, x: (usize, usize), y: (usize, usize)) -> [u8; 3] {
    let mut sum = [0u32; 3];
    let mut count = 0;
    for row in y.0..y.1 {
        for &p in &frame[row * width + x.0..row * width + x.1] {
            sum[0] += (p >> 16) & 0xFF;
            sum[1] += (p >> 8) & 0xFF;
            sum[2] += p & 0xFF;
            count += 1;
        }
    }
    if count == 0 {
        return [0; 3];
    }
    sum.map(|s| (s / count) as u8)
}

/// A picture reduced to the average colour of each of its squares, row by
/// row. A strip narrower than a square at the right or bottom edge is left
/// out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grid {
    /// The picture's size in pixels.
    pub width: usize,
    pub height: usize,
    pub cols: usize,
    pub rows: usize,
    pub cells: Vec<[u8; 3]>,
}

impl Grid {
    pub fn of(frame: &[u32], width: usize, height: usize) -> Grid {
        let (cols, rows) = (width / CELL, height / CELL);
        let mut cells = Vec::with_capacity(cols * rows);
        if frame.len() >= width * height {
            for row in 0..rows {
                for col in 0..cols {
                    cells.push(average(
                        frame,
                        width,
                        (col * CELL, (col + 1) * CELL),
                        (row * CELL, (row + 1) * CELL),
                    ));
                }
            }
        }
        Grid {
            width,
            height,
            cols: if cells.is_empty() { 0 } else { cols },
            rows: if cells.is_empty() { 0 } else { rows },
            cells,
        }
    }

    /// True when both were cut from pictures of one size.
    pub fn fits(&self, other: &Grid) -> bool {
        (self.width, self.height) == (other.width, other.height)
            && self.cells.len() == other.cells.len()
    }
}

fn default_tolerance() -> u8 {
    24
}

/// What the screen looks like while the PC in the player's room is on.
#[derive(Debug, Clone, Deserialize)]
pub struct Picture {
    /// The size of the picture this was learned from, and of its squares.
    pub width: u32,
    pub height: u32,
    pub cell: u32,
    /// How far a square's colour may be from the remembered one.
    #[serde(default = "default_tolerance")]
    pub tolerance: u8,
    /// Squares that only look like this while the PC's message shows, each
    /// as [column, row, red, green, blue].
    pub message: Vec<[u32; 5]>,
    /// Squares of the room around the PC, in the same form. They keep the
    /// same message somewhere else from counting.
    #[serde(default)]
    pub room: Vec<[u32; 5]>,
}

/// Of the message squares, this many in ten must look right.
const MESSAGE_TENTHS: usize = 9;
/// Of the room squares, this many in ten: a blinking lamp or a different
/// outfit must not hide the room.
const ROOM_TENTHS: usize = 8;

impl Picture {
    /// Checks the numbers of a picture read from a file.
    pub fn check(&self, id: &str) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.width > 0 && self.height > 0 && self.cell > 0,
            "profile {id}: the picture has no size"
        );
        anyhow::ensure!(
            !self.message.is_empty(),
            "profile {id}: the picture has no message squares"
        );
        let (cols, rows) = (self.width / self.cell, self.height / self.cell);
        for s in self.message.iter().chain(&self.room) {
            anyhow::ensure!(
                s[0] < cols && s[1] < rows,
                "profile {id}: square {}, {} is outside the picture",
                s[0],
                s[1]
            );
            anyhow::ensure!(
                s[2..].iter().all(|&c| c <= 255),
                "profile {id}: a colour is out of range"
            );
        }
        Ok(())
    }

    fn looks_right(&self, s: &[u32; 5], frame: &[u32], w: usize, h: usize) -> bool {
        // The same square of a picture drawn larger or smaller.
        let across = |n: u32, size: usize, of: u32| (n * self.cell) as usize * size / of as usize;
        let x = (across(s[0], w, self.width), across(s[0] + 1, w, self.width));
        let y = (
            across(s[1], h, self.height),
            across(s[1] + 1, h, self.height),
        );
        if x.0 >= x.1 || y.0 >= y.1 || x.1 > w || y.1 > h {
            return false;
        }
        let want = [s[2] as u8, s[3] as u8, s[4] as u8];
        apart(average(frame, w, x, y), want) <= self.tolerance
    }

    /// True when the picture on screen shows the PC's message in the
    /// player's room. `frame` holds `w` by `h` pixels as 0x00RRGGBB.
    pub fn holds(&self, frame: &[u32], w: usize, h: usize) -> bool {
        if w == 0 || h == 0 || frame.len() < w * h || self.message.is_empty() {
            return false;
        }
        // Another shape of picture is another arrangement of the screens.
        if w * self.height as usize != h * self.width as usize {
            return false;
        }
        let right = |squares: &[[u32; 5]]| {
            squares
                .iter()
                .filter(|s| self.looks_right(s, frame, w, h))
                .count()
        };
        right(&self.message) * 10 >= self.message.len() * MESSAGE_TENTHS
            && right(&self.room) * 10 >= self.room.len() * ROOM_TENTHS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(w: usize, h: usize, colour: u32) -> Vec<u32> {
        vec![colour; w * h]
    }

    fn paint(frame: &mut [u32], w: usize, x: (usize, usize), y: (usize, usize), colour: u32) {
        for row in y.0..y.1 {
            frame[row * w + x.0..row * w + x.1].fill(colour);
        }
    }

    #[test]
    fn a_grid_holds_the_average_of_each_square() {
        let mut frame = flat(20, 16, 0x000000);
        // Half of the second square white: its average is mid grey.
        paint(&mut frame, 20, (8, 12), (0, 8), 0xFFFFFF);
        let grid = Grid::of(&frame, 20, 16);
        assert_eq!(
            (grid.cols, grid.rows),
            (2, 2),
            "the narrow strip is left out"
        );
        assert_eq!(grid.cells[0], [0, 0, 0]);
        assert_eq!(grid.cells[1], [127, 127, 127]);
        assert_eq!(apart([10, 200, 30], [15, 100, 30]), 100);
    }

    fn pc_picture() -> Picture {
        Picture {
            width: 32,
            height: 32,
            cell: 8,
            tolerance: 24,
            message: vec![[0, 3, 255, 255, 255], [1, 3, 255, 255, 255]],
            room: vec![[0, 0, 200, 0, 0], [3, 0, 0, 0, 200]],
        }
    }

    fn pc_frame() -> Vec<u32> {
        let mut frame = flat(32, 32, 0x202020);
        paint(&mut frame, 32, (0, 8), (0, 8), 0xC80000);
        paint(&mut frame, 32, (24, 32), (0, 8), 0x0000C8);
        paint(&mut frame, 32, (0, 16), (24, 32), 0xFFFFFF);
        frame
    }

    #[test]
    fn the_message_in_the_room_is_recognised() {
        let picture = pc_picture();
        picture.check("test").unwrap();
        let frame = pc_frame();
        assert!(picture.holds(&frame, 32, 32));
        // A little off in colour is still the same picture.
        let mut near = frame.clone();
        paint(&mut near, 32, (0, 16), (24, 32), 0xF0F0F0);
        assert!(picture.holds(&near, 32, 32));
    }

    #[test]
    fn no_message_or_another_room_does_not_count() {
        let picture = pc_picture();
        let mut off = pc_frame();
        paint(&mut off, 32, (0, 16), (24, 32), 0x202020);
        assert!(!picture.holds(&off, 32, 32), "the message is gone");
        let mut elsewhere = pc_frame();
        paint(&mut elsewhere, 32, (0, 32), (0, 8), 0x00C800);
        assert!(
            !picture.holds(&elsewhere, 32, 32),
            "the same message in another room"
        );
        assert!(!picture.holds(&[], 0, 0));
        assert!(!picture.holds(&flat(32, 16, 0), 32, 16), "another shape");
    }

    #[test]
    fn the_same_picture_drawn_larger_is_recognised() {
        let picture = pc_picture();
        let small = pc_frame();
        let mut big = vec![0u32; 64 * 64];
        for y in 0..64 {
            for x in 0..64 {
                big[y * 64 + x] = small[(y / 2) * 32 + x / 2];
            }
        }
        assert!(picture.holds(&big, 64, 64));
    }

    #[test]
    fn a_square_outside_the_picture_is_refused() {
        let mut picture = pc_picture();
        picture.room.push([4, 0, 0, 0, 0]);
        assert!(picture.check("test").is_err());
    }
}
