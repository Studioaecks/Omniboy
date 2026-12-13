//! Teaching Omniboy where the bedroom PC is in a game it has no profile
//! for: another language, another revision, or another game altogether.
//!
//! The player shows Omniboy six moments. Omniboy photographs the game's
//! working memory at each one and keeps the bytes that tell "the PC in my
//! room is on" apart from everything else it was shown:
//!
//! 1. standing at the PC, PC off
//! 2. PC on
//! 3. PC closed, a few steps away
//! 4. the game's own menu open
//! 5. outside the room
//! 6. back at the PC, PC on again
//!
//! Two kinds of bytes are kept. "Switch" bytes are the same in both PC-on
//! moments and different in every other one. "Room" bytes are the same in
//! all moments inside the room and different outside it, so the same kind
//! of PC somewhere else does not count. A byte that changed while a
//! moment was being photographed is never used, and because the two PC-on
//! moments are far apart in time, clocks and counters drop out by
//! themselves.
//!
//! The picture on screen is photographed at the same six moments, cut
//! into small squares of one average colour each, and sorted the same way:
//! "message" squares look alike in both PC-on moments and unlike every
//! other moment, "room" squares are what stays of the room around the
//! message. A game whose memory Omniboy cannot see, or whose memory moves
//! about between sessions, is recognised by its picture.

use crate::library::{Platform, RomInfo};
use crate::picture::{self, Grid, Picture};
use crate::profile::Condition;

/// What the player is asked to do before each photograph.
pub const STEPS: [[&str; 2]; 6] = [
    [
        "1/6 Stand at the PC in your",
        "room, PC off. Then press F9.",
    ],
    ["2/6 Switch the PC on. When its", "message shows, press F9."],
    ["3/6 Close the PC, walk a few", "steps away, then press F9."],
    ["4/6 Open the game's own menu", "(Start), then press F9."],
    ["5/6 Close the menu, leave the", "room, then press F9."],
    ["6/6 Go back, switch the PC on", "again, then press F9."],
];

const AT_PC: usize = 0;
const ON_FIRST: usize = 1;
const AWAY: usize = 2;
const MENU: usize = 3;
const OUTSIDE: usize = 4;
const ON_AGAIN: usize = 5;

/// Frames one photograph watches the memory for.
const WATCH_FRAMES: u32 = 60;
/// Memory is read on every this-many-th of those frames.
const EVERY: u32 = 4;
const MOST_SWITCH: usize = 6;
const MOST_ROOM: usize = 3;

/// Two squares this close in colour look the same.
const SAME: u8 = 10;
/// Two squares at least this far apart in colour look different. The gap
/// between the two leaves room for the tolerance a picture is later
/// recognised with.
const APART: u8 = 40;
const TOLERANCE: u8 = 24;
/// Fewer message squares than this tell too little.
const FEWEST_MESSAGE: usize = 4;
const MOST_MESSAGE: usize = 48;
const MOST_ROOM_SQUARES: usize = 96;
/// Frames the PC must look or read "on" before it counts, for a profile
/// with and without a picture. A picture has to stand still first.
const SETTLE_PICTURE: u32 = 10;
const SETTLE_MEMORY: u32 = 2;

/// What a lesson looks at: the game's memory and its picture.
pub struct Eyes<'a> {
    /// Reads a stretch of the game's memory, by first address and length.
    pub read: &'a dyn Fn(u32, u32) -> Vec<u8>,
    /// Cuts the picture on screen into squares.
    pub look: &'a dyn Fn() -> Grid,
}

/// What a finished lesson found.
pub struct Learned {
    /// Memory conditions. Empty when the memory told nothing.
    pub conditions: Vec<Condition>,
    /// The picture. None when the picture told nothing.
    pub picture: Option<Picture>,
}

/// The stretches of working memory that are watched, as (first address,
/// length), in the game's own addresses.
pub fn regions(platform: &Platform) -> &'static [(u32, u32)] {
    match platform {
        Platform::GameBoy => &[(0xC000, 0x2000)],
        Platform::GameBoyAdvance => &[(0x0200_0000, 0x4_0000), (0x0300_0000, 0x8000)],
        Platform::DualScreen => &[(0x0200_0000, 0x40_0000)],
        // The core for these games does not show their memory. They are
        // taught by the picture alone.
        Platform::DualScreen3D | Platform::Unknown => &[],
    }
}

pub struct Lesson {
    regions: &'static [(u32, u32)],
    /// One finished photograph per step done so far.
    shots: Vec<Vec<u8>>,
    /// False for every byte that moved during any photograph.
    still: Vec<bool>,
    /// The picture at each step done so far.
    looks: Vec<Grid>,
    /// For each of those: false for every square that moved while it was
    /// being photographed.
    calm: Vec<Vec<bool>>,
    /// The photograph being taken.
    taking: Option<Taking>,
}

struct Taking {
    /// The first reading of the memory and of the picture.
    memory: Vec<u8>,
    look: Grid,
    calm: Vec<bool>,
    /// Frames left.
    left: u32,
}

impl Lesson {
    pub fn new(platform: &Platform) -> Lesson {
        let regions = regions(platform);
        let size: u32 = regions.iter().map(|r| r.1).sum();
        Lesson {
            regions,
            shots: Vec::new(),
            still: vec![true; size as usize],
            looks: Vec::new(),
            calm: Vec::new(),
            taking: None,
        }
    }

    /// The step the player is on, from 0. Equal to `STEPS.len()` when done.
    pub fn step(&self) -> usize {
        self.shots.len()
    }

    pub fn is_taking(&self) -> bool {
        self.taking.is_some()
    }

    pub fn is_done(&self) -> bool {
        self.shots.len() == STEPS.len()
    }

    fn read_all(&self, read: &dyn Fn(u32, u32) -> Vec<u8>) -> Vec<u8> {
        let mut all = Vec::with_capacity(self.still.len());
        for &(start, len) in self.regions {
            let mut part = read(start, len);
            part.resize(len as usize, 0);
            all.append(&mut part);
        }
        all
    }

    /// The player pressed the key: start photographing this step.
    pub fn press(&mut self, eyes: &Eyes) {
        if self.taking.is_none() && !self.is_done() {
            let look = (eyes.look)();
            self.taking = Some(Taking {
                memory: self.read_all(eyes.read),
                calm: vec![true; look.cells.len()],
                look,
                left: WATCH_FRAMES,
            });
        }
    }

    /// Call once per emulated frame. Returns true on the frame a
    /// photograph is finished.
    pub fn frame(&mut self, eyes: &Eyes) -> bool {
        let Some(taking) = self.taking.as_mut() else {
            return false;
        };
        taking.left -= 1;
        let left = taking.left;
        if left % EVERY == 0 {
            let now = (eyes.look)();
            let taking = self.taking.as_mut().expect("checked above");
            if now.fits(&taking.look) {
                for ((calm, a), b) in taking
                    .calm
                    .iter_mut()
                    .zip(&taking.look.cells)
                    .zip(&now.cells)
                {
                    *calm &= picture::apart(*a, *b) <= SAME;
                }
            } else {
                // The picture changed size: none of it can be relied on.
                taking.calm.fill(false);
            }
            let now = self.read_all(eyes.read);
            let first = &self.taking.as_ref().expect("checked above").memory;
            for ((still, a), b) in self.still.iter_mut().zip(first).zip(&now) {
                *still &= a == b;
            }
        }
        if left > 0 {
            return false;
        }
        let taking = self.taking.take().expect("checked above");
        self.shots.push(taking.memory);
        self.looks.push(taking.look);
        self.calm.push(taking.calm);
        true
    }

    fn address(&self, mut index: usize) -> u32 {
        for &(start, len) in self.regions {
            if index < len as usize {
                return start + index as u32;
            }
            index -= len as usize;
        }
        unreachable!("index inside the watched memory")
    }

    /// What tells "the PC in my room is on" apart, or None when the six
    /// moments did not differ in any usable way.
    pub fn learned(&self) -> Option<Learned> {
        if !self.is_done() {
            return None;
        }
        let learned = Learned {
            conditions: self.conditions(),
            picture: self.picture(),
        };
        (!learned.conditions.is_empty() || learned.picture.is_some()).then_some(learned)
    }

    /// The memory conditions. Empty when no byte switched with the PC.
    fn conditions(&self) -> Vec<Condition> {
        let (switch, room) = pick(&self.shots, &self.still);
        if switch.is_empty() {
            return Vec::new();
        }
        let on = &self.shots[ON_FIRST];
        let mut found: Vec<Condition> = spread(&room, MOST_ROOM)
            .into_iter()
            .map(|i| condition(self.address(i), 0xFF, on[i]))
            .collect();
        found.extend(
            spread(&switch, MOST_SWITCH)
                .into_iter()
                .map(|(i, mask)| condition(self.address(i), mask, on[i] & mask)),
        );
        found
    }

    /// The picture of the PC's message in the room. None when too little
    /// of the screen changed with the PC.
    fn picture(&self) -> Option<Picture> {
        let on = &self.looks[ON_FIRST];
        if on.cells.is_empty() || !self.looks.iter().all(|look| look.fits(on)) {
            return None;
        }
        let differs =
            |n: usize, i: usize| picture::apart(on.cells[i], self.looks[n].cells[i]) > APART;
        let mut message = Vec::new();
        let mut room = Vec::new();
        for i in 0..on.cells.len() {
            let steady = self.calm[ON_FIRST][i]
                && self.calm[ON_AGAIN][i]
                && picture::apart(on.cells[i], self.looks[ON_AGAIN].cells[i]) <= SAME;
            if !steady {
                continue;
            }
            if [AT_PC, AWAY, MENU, OUTSIDE].iter().all(|&n| differs(n, i)) {
                message.push(i);
            } else if picture::apart(on.cells[i], self.looks[AT_PC].cells[i]) <= SAME
                && differs(OUTSIDE, i)
            {
                room.push(i);
            }
        }
        if message.len() < FEWEST_MESSAGE {
            return None;
        }
        let square = |i: usize| {
            let c = on.cells[i];
            [
                (i % on.cols) as u32,
                (i / on.cols) as u32,
                c[0] as u32,
                c[1] as u32,
                c[2] as u32,
            ]
        };
        Some(Picture {
            width: on.width as u32,
            height: on.height as u32,
            cell: picture::CELL as u32,
            tolerance: TOLERANCE,
            message: spread(&message, MOST_MESSAGE)
                .into_iter()
                .map(square)
                .collect(),
            room: spread(&room, MOST_ROOM_SQUARES)
                .into_iter()
                .map(square)
                .collect(),
        })
    }
}

fn condition(addr: u32, mask: u8, eq: u8) -> Condition {
    Condition {
        addr,
        mask: (mask != 0xFF).then_some(mask),
        eq: Some(eq),
        bit: None,
        lt: None,
    }
}

/// Sorts the watched bytes into switch bytes (with the bits that tell) and
/// room bytes, by their place in the photographs.
fn pick(shots: &[Vec<u8>], still: &[bool]) -> (Vec<(usize, u8)>, Vec<usize>) {
    let mut switch = Vec::new();
    let mut room = Vec::new();
    for i in (0..still.len()).filter(|&i| still[i]) {
        let on = shots[ON_FIRST][i];
        if shots[ON_AGAIN][i] != on {
            continue;
        }
        // Bits in which "on" differs from every other moment.
        let mask = [AT_PC, AWAY, MENU, OUTSIDE]
            .iter()
            .fold(0xFF, |mask, &n| mask & (shots[n][i] ^ on));
        if mask != 0 {
            switch.push((i, mask));
        } else if [AT_PC, AWAY, MENU].iter().all(|&n| shots[n][i] == on) && shots[OUTSIDE][i] != on
        {
            room.push(i);
        }
    }
    (switch, room)
}

/// At most `most` of the items, taken evenly from the whole list so they
/// do not all sit next to each other in memory.
fn spread<T: Copy>(items: &[T], most: usize) -> Vec<T> {
    if items.len() <= most {
        return items.to_vec();
    }
    (0..most).map(|n| items[n * items.len() / most]).collect()
}

/// The learned profile as a file, in the same form as the built-in ones.
pub fn profile_text(info: &RomInfo, learned: &Learned) -> String {
    let title = info.title.clone().unwrap_or_else(|| "Unknown game".into());
    let safe: String = title
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == ' ' || *c == '-')
        .collect();
    let platform = match info.platform {
        Platform::GameBoyAdvance => "gba",
        Platform::DualScreen => "nds",
        Platform::DualScreen3D => "3ds",
        _ => "gb",
    };
    let settle = if learned.picture.is_some() {
        SETTLE_PICTURE
    } else {
        SETTLE_MEMORY
    };
    let mut text = format!(
        "# Learned by Omniboy from what the player showed it. It holds memory\n\
         # addresses, squares of the screen and numbers only. Delete this file\n\
         # to forget it.\n\n\
         id = \"learned-{}\"\nlabel = \"{} (taught)\"\nplatform = \"{platform}\"\n\
         sha1 = [\"{}\"]\n\n[pc_on]\nsettle = {settle}\n",
        &info.sha1[..info.sha1.len().min(12)],
        safe.trim(),
        info.sha1
    );
    if !learned.conditions.is_empty() {
        text.push_str("all = [\n");
        for c in &learned.conditions {
            let eq = c.eq.unwrap_or(0);
            match c.mask {
                Some(mask) => text.push_str(&format!(
                    "  {{ addr = 0x{:04X}, mask = 0x{mask:02X}, eq = 0x{eq:02X} }},\n",
                    c.addr
                )),
                None => text.push_str(&format!(
                    "  {{ addr = 0x{:04X}, eq = 0x{eq:02X} }},\n",
                    c.addr
                )),
            }
        }
        text.push_str("]\n");
    }
    if let Some(p) = &learned.picture {
        // Each square: column, row, then its red, green and blue.
        text.push_str(&format!(
            "\n[pc_on.picture]\nwidth = {}\nheight = {}\ncell = {}\ntolerance = {}\n",
            p.width, p.height, p.cell, p.tolerance
        ));
        for (name, squares) in [("message", &p.message), ("room", &p.room)] {
            text.push_str(&format!("{name} = [\n"));
            for s in squares {
                text.push_str(&format!(
                    "  [{}, {}, {}, {}, {}],\n",
                    s[0], s[1], s[2], s[3], s[4]
                ));
            }
            text.push_str("]\n");
        }
    }
    text.push_str("\n[on_return]\nhold = \"b\"\nmax_frames = 600\n");
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::{Profile, all_hold};
    use std::cell::RefCell;

    /// A pretend game: a few bytes of working memory with known meaning,
    /// and a small picture drawn from them.
    struct Pretend {
        ram: RefCell<Vec<u8>>,
    }

    const MAP: usize = 0x10; // which room
    const X: usize = 0x11; // where the player stands
    const FLAGS: usize = 0x20; // bit 5: the room PC is on, bit 0: some menu
    const CLOCK: usize = 0x30; // counts all the time
    const MINUTE: usize = 0x31; // counts slowly
    const TEXT: usize = 0x40; // what the text box shows

    /// The pretend picture: 64 by 48 pixels, so eight squares by six.
    const W: usize = 64;
    const H: usize = 48;

    impl Pretend {
        fn new() -> Pretend {
            Pretend {
                ram: RefCell::new(vec![0; 0x2000]),
            }
        }
        fn set(&self, at: usize, value: u8) {
            self.ram.borrow_mut()[at] = value;
        }
        fn get(&self, at: usize) -> u8 {
            self.ram.borrow()[at]
        }
        fn read(&self, addr: u32) -> Option<u8> {
            self.ram.borrow().get((addr - 0xC000) as usize).copied()
        }
        fn range(&self, start: u32, len: u32) -> Vec<u8> {
            let from = (start - 0xC000) as usize;
            self.ram.borrow()[from..from + len as usize].to_vec()
        }

        /// Draws the screen. Room 7 is striped and scrolls with the
        /// player, anywhere else is plain green. A message is a white box
        /// along the bottom, the game's menu a grey box on the right. One
        /// square in the top right corner blinks with the clock.
        fn screen(&self) -> Vec<u32> {
            let mut frame = vec![0u32; W * H];
            let mut paint = |x: (usize, usize), y: (usize, usize), colour: u32| {
                for row in y.0..y.1 {
                    frame[row * W + x.0..row * W + x.1].fill(colour);
                }
            };
            if self.get(MAP) == 7 {
                for col in 0..8 {
                    let stripe = (col + self.get(X) as usize) % 4;
                    paint(
                        (col * 8, col * 8 + 8),
                        (0, H),
                        [0x802020, 0x208020, 0x202080, 0x808020][stripe],
                    );
                }
            } else {
                paint((0, W), (0, H), 0x30C030);
            }
            match self.get(TEXT) {
                0 => {}
                0x66 => paint((40, W), (0, 32), 0x909090),
                _ => paint((0, W), (32, H), 0xFFFFFF),
            }
            let blink = if self.get(CLOCK).is_multiple_of(2) {
                0xFFFFFF
            } else {
                0
            };
            paint((56, W), (0, 8), blink);
            frame
        }

        fn look(&self) -> Grid {
            Grid::of(&self.screen(), W, H)
        }
    }

    fn shoot(lesson: &mut Lesson, game: &Pretend) {
        let eyes = Eyes {
            read: &|a, n| game.range(a, n),
            look: &|| game.look(),
        };
        lesson.press(&eyes);
        loop {
            game.set(CLOCK, game.get(CLOCK).wrapping_add(1));
            if lesson.frame(&eyes) {
                break;
            }
        }
    }

    /// Shows a lesson the six moments.
    fn teach(game: &Pretend, platform: &Platform) -> Lesson {
        let mut lesson = Lesson::new(platform);
        // 1: at the PC, off.
        game.set(MAP, 7);
        game.set(X, 3);
        game.set(MINUTE, 10);
        shoot(&mut lesson, game);
        // 2: PC on.
        game.set(FLAGS, 0b0010_0000);
        game.set(TEXT, 0x55);
        shoot(&mut lesson, game);
        // 3: closed, a few steps away.
        game.set(FLAGS, 0);
        game.set(TEXT, 0);
        game.set(X, 6);
        shoot(&mut lesson, game);
        // 4: the game's menu.
        game.set(FLAGS, 0b0000_0001);
        game.set(TEXT, 0x66);
        shoot(&mut lesson, game);
        // 5: outside.
        game.set(FLAGS, 0);
        game.set(TEXT, 0);
        game.set(MAP, 8);
        game.set(MINUTE, 11);
        shoot(&mut lesson, game);
        // 6: back, PC on again.
        game.set(MAP, 7);
        game.set(X, 3);
        game.set(FLAGS, 0b0010_0000);
        game.set(TEXT, 0x55);
        game.set(MINUTE, 12);
        assert!(!lesson.is_done());
        shoot(&mut lesson, game);
        assert!(lesson.is_done());
        lesson
    }

    fn taught() -> (Pretend, Learned) {
        let game = Pretend::new();
        let learned = teach(&game, &Platform::GameBoy)
            .learned()
            .expect("the PC can be told apart");
        (game, learned)
    }

    #[test]
    fn keeps_the_switch_and_the_room_and_nothing_else() {
        let (_, learned) = taught();
        let addrs: Vec<u32> = learned.conditions.iter().map(|c| c.addr).collect();
        assert_eq!(
            addrs,
            [
                0xC000 + MAP as u32,
                0xC000 + FLAGS as u32,
                0xC000 + TEXT as u32
            ]
        );
        // Only the bit that tells is looked at.
        assert_eq!(learned.conditions[1].mask, Some(0b0010_0000));
    }

    #[test]
    fn the_learned_trigger_fires_only_for_the_room_pc() {
        let (game, learned) = taught();
        let holds = || all_hold(&learned.conditions, &|a| game.read(a));
        assert!(holds(), "PC on in the room");
        game.set(MINUTE, 40);
        game.set(X, 9);
        assert!(holds(), "time and position do not matter");
        game.set(FLAGS, 0b0010_0001);
        assert!(holds(), "other flag bits do not matter");
        game.set(MAP, 8);
        assert!(!holds(), "the same PC screen in another room");
        game.set(MAP, 7);
        game.set(FLAGS, 0);
        assert!(!holds(), "PC off");
    }

    #[test]
    fn the_picture_keeps_the_message_and_the_room() {
        let (_, learned) = taught();
        let picture = learned.picture.expect("the picture told the PC apart");
        assert_eq!((picture.width, picture.height, picture.cell), (64, 48, 8));
        // The white box fills the two bottom rows of squares.
        let mut message: Vec<(u32, u32)> = picture.message.iter().map(|s| (s[0], s[1])).collect();
        message.sort();
        let expected: Vec<(u32, u32)> = (0..8).flat_map(|col| [(col, 4), (col, 5)]).collect();
        assert_eq!(message, expected);
        assert!(picture.message.iter().all(|s| s[2..] == [255, 255, 255]));
        // The room is every square above it, but for the blinking one.
        assert_eq!(picture.room.len(), 8 * 4 - 1);
        assert!(!picture.room.iter().any(|s| (s[0], s[1]) == (7, 0)));
    }

    #[test]
    fn the_learned_picture_fires_only_for_the_room_pc() {
        let (game, learned) = taught();
        let picture = learned.picture.unwrap();
        let seen = || picture.holds(&game.screen(), W, H);
        assert!(seen(), "PC on in the room");
        game.set(CLOCK, game.get(CLOCK).wrapping_add(1));
        assert!(seen(), "the blinking square does not matter");
        game.set(MAP, 8);
        assert!(!seen(), "the same message in another place");
        game.set(MAP, 7);
        game.set(TEXT, 0);
        assert!(!seen(), "PC off");
        game.set(TEXT, 0x66);
        assert!(!seen(), "the game's menu");
        game.set(TEXT, 0x55);
        game.set(X, 5);
        assert!(!seen(), "the same message at another spot of the room");
    }

    #[test]
    fn a_game_with_no_memory_to_see_is_taught_by_its_picture() {
        let game = Pretend::new();
        let learned = teach(&game, &Platform::DualScreen3D)
            .learned()
            .expect("the picture is enough");
        assert!(learned.conditions.is_empty());
        let info = RomInfo {
            sha1: "0123456789abcdef0123456789abcdef01234567".into(),
            platform: Platform::DualScreen3D,
            title: Some("CTR-P-TEST".into()),
            size: 0,
            locked: false,
        };
        let text = profile_text(&info, &learned);
        let profile = Profile::parse(&text).expect("valid profile");
        assert_eq!(profile.label, "CTR-P-TEST (taught)");
        assert_eq!(profile.platform, "3ds");
        assert!(!profile.pc_on.has_conditions());
        assert_eq!(profile.pc_on.settle, SETTLE_PICTURE);
        assert!(
            !profile.pc_on.holds(&|a| game.read(a)),
            "no memory to go by"
        );
        assert!(profile.pc_on.seen(&game.screen(), W, H));
        game.set(TEXT, 0);
        assert!(!profile.pc_on.seen(&game.screen(), W, H));
    }

    #[test]
    fn nothing_is_learned_when_the_pc_made_no_difference() {
        let game = Pretend::new();
        let mut lesson = Lesson::new(&Platform::GameBoy);
        for _ in 0..STEPS.len() {
            shoot(&mut lesson, &game);
        }
        assert!(lesson.learned().is_none());
    }

    #[test]
    fn the_written_profile_reads_back() {
        let (_, learned) = taught();
        let info = RomInfo {
            sha1: "0123456789abcdef0123456789abcdef01234567".into(),
            platform: Platform::GameBoy,
            title: Some("POKEMON \"JAUNE\"".into()),
            size: 0,
            locked: false,
        };
        let profile = Profile::parse(&profile_text(&info, &learned)).expect("valid profile");
        assert_eq!(profile.label, "POKEMON JAUNE (taught)");
        assert_eq!(profile.sha1, [info.sha1]);
        assert_eq!(profile.pc_on.all.len(), learned.conditions.len());
        assert_eq!(profile.pc_on.all[1].mask, Some(0b0010_0000));
        let (read, written) = (
            profile.pc_on.picture.expect("the picture was written"),
            learned.picture.unwrap(),
        );
        assert_eq!(read.message, written.message);
        assert_eq!(read.room, written.room);
        assert_eq!(read.tolerance, written.tolerance);
    }
}
