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

use crate::library::{Platform, RomInfo};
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

/// The stretches of working memory that are watched, as (first address,
/// length), in the game's own addresses.
pub fn regions(platform: &Platform) -> &'static [(u32, u32)] {
    match platform {
        Platform::GameBoy => &[(0xC000, 0x2000)],
        Platform::GameBoyAdvance => &[(0x0200_0000, 0x4_0000), (0x0300_0000, 0x8000)],
        Platform::DualScreen => &[(0x0200_0000, 0x40_0000)],
        // Not taught yet: these games keep far more memory, in other places.
        Platform::DualScreen3D | Platform::Unknown => &[],
    }
}

pub struct Lesson {
    regions: &'static [(u32, u32)],
    /// One finished photograph per step done so far.
    shots: Vec<Vec<u8>>,
    /// False for every byte that moved during any photograph.
    still: Vec<bool>,
    /// The photograph being taken: its first reading and the frames left.
    taking: Option<(Vec<u8>, u32)>,
}

impl Lesson {
    pub fn new(platform: &Platform) -> Lesson {
        let regions = regions(platform);
        let size: u32 = regions.iter().map(|r| r.1).sum();
        Lesson {
            regions,
            shots: Vec::new(),
            still: vec![true; size as usize],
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
    pub fn press(&mut self, read: &dyn Fn(u32, u32) -> Vec<u8>) {
        if self.taking.is_none() && !self.is_done() {
            self.taking = Some((self.read_all(read), WATCH_FRAMES));
        }
    }

    /// Call once per emulated frame. Returns true on the frame a
    /// photograph is finished.
    pub fn frame(&mut self, read: &dyn Fn(u32, u32) -> Vec<u8>) -> bool {
        let Some((_, left)) = self.taking.as_mut() else {
            return false;
        };
        *left -= 1;
        let left = *left;
        if left % EVERY == 0 {
            let now = self.read_all(read);
            let first = &self.taking.as_ref().expect("checked above").0;
            for ((still, a), b) in self.still.iter_mut().zip(first).zip(&now) {
                *still &= a == b;
            }
        }
        if left > 0 {
            return false;
        }
        let (first, _) = self.taking.take().expect("checked above");
        self.shots.push(first);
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

    /// The conditions that mean "the PC in my room is on", or None when
    /// the six moments did not differ in any usable way.
    pub fn conditions(&self) -> Option<Vec<Condition>> {
        if !self.is_done() {
            return None;
        }
        let (switch, room) = pick(&self.shots, &self.still);
        if switch.is_empty() {
            return None;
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
        Some(found)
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
pub fn profile_text(info: &RomInfo, conditions: &[Condition]) -> String {
    let title = info.title.clone().unwrap_or_else(|| "Unknown game".into());
    let safe: String = title
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == ' ')
        .collect();
    let platform = match info.platform {
        Platform::GameBoyAdvance => "gba",
        Platform::DualScreen => "nds",
        Platform::DualScreen3D => "3ds",
        _ => "gb",
    };
    let mut text = format!(
        "# Learned by Omniboy from what the player showed it. It holds memory\n\
         # addresses and numbers only. Delete this file to forget it.\n\n\
         id = \"learned-{}\"\nlabel = \"{} (taught)\"\nplatform = \"{platform}\"\n\
         sha1 = [\"{}\"]\n\n[pc_on]\nsettle = 2\nall = [\n",
        &info.sha1[..info.sha1.len().min(12)],
        safe.trim(),
        info.sha1
    );
    for c in conditions {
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
    text.push_str("]\n\n[on_return]\nhold = \"b\"\nmax_frames = 600\n");
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::{Profile, all_hold};
    use std::cell::RefCell;

    /// A pretend game: a few bytes of working memory with known meaning.
    struct Pretend {
        ram: RefCell<Vec<u8>>,
    }

    const MAP: usize = 0x10; // which room
    const X: usize = 0x11; // where the player stands
    const FLAGS: usize = 0x20; // bit 5: the room PC is on, bit 0: some menu
    const CLOCK: usize = 0x30; // counts all the time
    const MINUTE: usize = 0x31; // counts slowly
    const TEXT: usize = 0x40; // what the text box shows

    impl Pretend {
        fn set(&self, at: usize, value: u8) {
            self.ram.borrow_mut()[at] = value;
        }
        fn read(&self, addr: u32) -> Option<u8> {
            self.ram.borrow().get((addr - 0xC000) as usize).copied()
        }
        fn range(&self, start: u32, len: u32) -> Vec<u8> {
            let from = (start - 0xC000) as usize;
            self.ram.borrow()[from..from + len as usize].to_vec()
        }
    }

    fn shoot(lesson: &mut Lesson, game: &Pretend) {
        lesson.press(&|a, n| game.range(a, n));
        loop {
            let clock = game.read(0xC000 + CLOCK as u32).unwrap();
            game.set(CLOCK, clock.wrapping_add(1));
            if lesson.frame(&|a, n| game.range(a, n)) {
                break;
            }
        }
    }

    fn taught() -> (Pretend, Vec<Condition>) {
        let game = Pretend {
            ram: RefCell::new(vec![0; 0x2000]),
        };
        let mut lesson = Lesson::new(&Platform::GameBoy);
        // 1: at the PC, off.
        game.set(MAP, 7);
        game.set(X, 3);
        game.set(MINUTE, 10);
        shoot(&mut lesson, &game);
        // 2: PC on.
        game.set(FLAGS, 0b0010_0000);
        game.set(TEXT, 0x55);
        shoot(&mut lesson, &game);
        // 3: closed, a few steps away.
        game.set(FLAGS, 0);
        game.set(TEXT, 0);
        game.set(X, 6);
        shoot(&mut lesson, &game);
        // 4: the game's menu.
        game.set(FLAGS, 0b0000_0001);
        game.set(TEXT, 0x66);
        shoot(&mut lesson, &game);
        // 5: outside.
        game.set(FLAGS, 0);
        game.set(TEXT, 0);
        game.set(MAP, 8);
        game.set(MINUTE, 11);
        shoot(&mut lesson, &game);
        // 6: back, PC on again.
        game.set(MAP, 7);
        game.set(X, 3);
        game.set(FLAGS, 0b0010_0000);
        game.set(TEXT, 0x55);
        game.set(MINUTE, 12);
        assert!(!lesson.is_done());
        shoot(&mut lesson, &game);
        assert!(lesson.is_done());
        let conditions = lesson.conditions().expect("the PC can be told apart");
        (game, conditions)
    }

    #[test]
    fn keeps_the_switch_and_the_room_and_nothing_else() {
        let (_, conditions) = taught();
        let addrs: Vec<u32> = conditions.iter().map(|c| c.addr).collect();
        assert_eq!(
            addrs,
            [
                0xC000 + MAP as u32,
                0xC000 + FLAGS as u32,
                0xC000 + TEXT as u32
            ]
        );
        // Only the bit that tells is looked at.
        assert_eq!(conditions[1].mask, Some(0b0010_0000));
    }

    #[test]
    fn the_learned_trigger_fires_only_for_the_room_pc() {
        let (game, conditions) = taught();
        let holds = || all_hold(&conditions, &|a| game.read(a));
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
    fn nothing_is_learned_when_the_pc_made_no_difference() {
        let game = Pretend {
            ram: RefCell::new(vec![0; 0x2000]),
        };
        let mut lesson = Lesson::new(&Platform::GameBoy);
        for _ in 0..STEPS.len() {
            shoot(&mut lesson, &game);
        }
        assert!(lesson.conditions().is_none());
    }

    #[test]
    fn the_written_profile_reads_back() {
        let (_, conditions) = taught();
        let info = RomInfo {
            sha1: "0123456789abcdef0123456789abcdef01234567".into(),
            platform: Platform::GameBoy,
            title: Some("POKEMON \"JAUNE\"".into()),
            size: 0,
            locked: false,
        };
        let profile = Profile::parse(&profile_text(&info, &conditions)).expect("valid profile");
        assert_eq!(profile.label, "POKEMON JAUNE (taught)");
        assert_eq!(profile.sha1, [info.sha1]);
        assert_eq!(profile.pc_on.all.len(), conditions.len());
        assert_eq!(profile.pc_on.all[1].mask, Some(0b0010_0000));
    }
}
