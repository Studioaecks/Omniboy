//! Typing names with the real keyboard.
//!
//! Games of this era make you pick letters from an on-screen grid. When a
//! profile describes the game's naming screen, Omniboy lets the player type
//! instead: each typed character is written into the game's own name buffer.
//! Some games then need one button tap to redraw the name. Others redraw it
//! every frame by themselves.

use crate::profile::Typing;
use crate::retro::pad;
use std::collections::VecDeque;

/// Frames a button is held for a tap, and frames it stays released after.
const PRESS_FRAMES: u32 = 6;
const RELEASE_FRAMES: u32 = 6;
/// Typed characters waiting to be entered. More than this are dropped.
const QUEUE_LIMIT: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    /// Append this game character code to the name.
    Char(u8),
    /// Tap this `pad` button.
    Tap(u32),
}

#[derive(Debug, Default)]
pub struct Typist {
    queue: VecDeque<Action>,
    /// The tap in progress: buttons, press frames left, release frames left.
    tap: Option<(u16, u32, u32)>,
}

impl Typist {
    /// Queues a typed character. Returns false when the game has no such
    /// character or the queue is full.
    pub fn type_char(&mut self, spec: &Typing, ch: char) -> bool {
        match spec.code_for(ch) {
            Some(code) if self.queue.len() < QUEUE_LIMIT => {
                self.queue.push_back(Action::Char(code));
                true
            }
            _ => false,
        }
    }

    /// Queues the taps that confirm the name.
    pub fn submit(&mut self, spec: &Typing) {
        for button in spec.submit.split(',') {
            if let Some(button) = pad::by_name(button.trim())
                && self.queue.len() < QUEUE_LIMIT
            {
                self.queue.push_back(Action::Tap(button));
            }
        }
    }

    pub fn is_busy(&self) -> bool {
        self.tap.is_some() || !self.queue.is_empty()
    }

    /// Forgets everything waiting, for example when the naming screen closed.
    pub fn clear(&mut self) {
        self.queue.clear();
        self.tap = None;
    }

    /// Call once per frame while the naming screen is open, before the
    /// frame is emulated. Returns the buttons to hold this frame, or None
    /// when the typist has nothing to do and the player's own input applies.
    pub fn step(
        &mut self,
        spec: &Typing,
        read: &dyn Fn(u32) -> Option<u8>,
        write: &mut dyn FnMut(u32, u8) -> bool,
    ) -> Option<u16> {
        if self.tap.is_none() {
            let buttons = match self.queue.pop_front()? {
                Action::Tap(button) => 1u16 << button,
                Action::Char(code) => {
                    if !append(spec, code, read, write) {
                        // Name full or memory unreadable: skip this one and
                        // let the player's own input through this frame.
                        return None;
                    }
                    // A game that redraws by itself gets a short pause with
                    // nothing held, so letters still arrive one at a time.
                    spec.redraw
                        .as_deref()
                        .and_then(pad::by_name)
                        .map_or(0, |b| 1u16 << b)
                }
            };
            self.tap = Some((buttons, PRESS_FRAMES, RELEASE_FRAMES));
        }
        let (buttons, press, release) = self.tap?;
        if press > 0 {
            self.tap = Some((buttons, press - 1, release));
            Some(buttons)
        } else if release > 1 {
            self.tap = Some((buttons, 0, release - 1));
            Some(0)
        } else {
            self.tap = None;
            Some(0)
        }
    }
}

/// Writes one character at the end of the name.
fn append(
    spec: &Typing,
    code: u8,
    read: &dyn Fn(u32) -> Option<u8>,
    write: &mut dyn FnMut(u32, u8) -> bool,
) -> bool {
    match (spec.buffer, spec.pointer) {
        (Some(buffer), _) => append_to_buffer(spec, buffer, code, read, write),
        (None, Some(pointer)) => append_through_pointer(spec, pointer, code, read, write),
        (None, None) => false,
    }
}

/// For a game that keeps the name in one fixed buffer.
///
/// The game only redraws the name after a button press. Its "delete" button
/// does nothing but redraw when its own count of letters is zero, so the
/// count is zeroed here and the caller taps that button. The game recounts
/// the letters from the buffer as part of the redraw.
fn append_to_buffer(
    spec: &Typing,
    buffer: u32,
    code: u8,
    read: &dyn Fn(u32) -> Option<u8>,
    write: &mut dyn FnMut(u32, u8) -> bool,
) -> bool {
    let limit = spec.max_letters(read) as u32;
    let mut len = 0;
    loop {
        match read(buffer + len) {
            Some(b) if b == spec.terminator => break,
            Some(_) if len < limit => len += 1,
            // No terminator within the limit, or unreadable memory.
            _ => return false,
        }
    }
    if len >= limit {
        return false;
    }
    write(buffer + len, code) && write(buffer + len + 1, spec.terminator) && write(spec.length, 0)
}

/// For a game that writes the name straight to its destination and redraws
/// it every frame. This does what the game's own "add a letter" routine
/// does: store the letter, count it, and put the cursor mark on the next
/// place unless the name ends there.
fn append_through_pointer(
    spec: &Typing,
    pointer: u32,
    code: u8,
    read: &dyn Fn(u32) -> Option<u8>,
    write: &mut dyn FnMut(u32, u8) -> bool,
) -> bool {
    let (Some(low), Some(high), Some(len)) = (read(pointer), read(pointer + 1), read(spec.length))
    else {
        return false;
    };
    let name = u32::from(u16::from_le_bytes([low, high]));
    let mut limit = spec.max_letters(read);
    if let Some(own) = spec.limit.and_then(read) {
        limit = limit.min(own);
    }
    // A name never lives in the cartridge or in video memory.
    if len >= limit || name < 0xC000 {
        return false;
    }
    let at = name + u32::from(len);
    if !(write(at, code) && write(spec.length, len + 1)) {
        return false;
    }
    match (read(at + 1), spec.cursor) {
        (Some(next), Some(cursor)) if next != spec.terminator => write(at + 1, cursor),
        (Some(_), _) => true,
        (None, _) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::Profile;
    use std::cell::RefCell;
    use std::collections::HashMap;

    const BUFFER: u32 = 0xCF4A;
    const LENGTH: u32 = 0xCEE9;
    const KIND: u32 = 0xD07C;
    const END: u8 = 0x50;

    fn spec() -> Typing {
        Profile::built_in()
            .into_iter()
            .find(|p| p.id == "yellow")
            .unwrap()
            .typing
            .unwrap()
    }

    /// A stand-in for the game's naming screen: memory, plus what the game
    /// does when its delete button goes from released to pressed.
    struct FakeGame {
        mem: RefCell<HashMap<u32, u8>>,
        b_was_down: bool,
        redraws: u32,
    }

    impl FakeGame {
        fn new(kind: u8) -> FakeGame {
            let mem = HashMap::from([(BUFFER, END), (LENGTH, 0), (KIND, kind)]);
            FakeGame {
                mem: RefCell::new(mem),
                b_was_down: false,
                redraws: 0,
            }
        }

        fn name(&self) -> Vec<u8> {
            let mem = self.mem.borrow();
            (0..)
                .map(|i| mem[&(BUFFER + i)])
                .take_while(|&b| b != END)
                .collect()
        }

        fn frame(&mut self, typist: &mut Typist, spec: &Typing) -> Option<u16> {
            let buttons = {
                let read = |a: u32| self.mem.borrow().get(&a).copied();
                let mut write =
                    |a: u32, v: u8| self.mem.borrow_mut().insert(a, v).is_some() || true;
                typist.step(spec, &read, &mut write)
            };
            let b_down = buttons.is_some_and(|b| b & (1 << pad::B) != 0);
            if b_down && !self.b_was_down {
                // The game's handler: delete the last letter unless its
                // count is zero, then redraw and recount.
                let len = self.name().len() as u32;
                let mut mem = self.mem.borrow_mut();
                if mem[&LENGTH] != 0 && len > 0 {
                    mem.insert(BUFFER + len - 1, END);
                }
                let recount = if mem[&LENGTH] != 0 && len > 0 {
                    len - 1
                } else {
                    len
                };
                mem.insert(LENGTH, recount as u8);
                self.redraws += 1;
            }
            self.b_was_down = b_down;
            buttons
        }
    }

    #[test]
    fn typed_letters_land_in_the_name_and_each_causes_one_redraw() {
        let spec = spec();
        let mut game = FakeGame::new(0);
        let mut typist = Typist::default();
        for ch in "Alex".chars() {
            assert!(typist.type_char(&spec, ch));
        }
        for _ in 0..200 {
            game.frame(&mut typist, &spec);
        }
        assert_eq!(
            game.name(),
            [0x80, 0xAB, 0xA4, 0xB7],
            "A l e x in the game's character codes"
        );
        assert_eq!(game.redraws, 4);
        assert!(!typist.is_busy());
    }

    #[test]
    fn player_names_stop_at_seven_letters_and_others_at_ten() {
        let spec = spec();
        for (kind, expect) in [(0u8, 7usize), (1, 7), (2, 10)] {
            let mut game = FakeGame::new(kind);
            let mut typist = Typist::default();
            for ch in "ABCDEFGHIJKL".chars() {
                typist.type_char(&spec, ch);
            }
            for _ in 0..400 {
                game.frame(&mut typist, &spec);
            }
            assert_eq!(game.name().len(), expect, "naming screen kind {kind}");
        }
    }

    #[test]
    fn characters_the_game_lacks_are_refused() {
        let spec = spec();
        let mut typist = Typist::default();
        assert!(!typist.type_char(&spec, '@'));
        assert!(!typist.type_char(&spec, 'é'));
        assert!(typist.type_char(&spec, ' '));
        assert!(typist.type_char(&spec, '-'));
    }

    #[test]
    fn every_tap_is_released_before_the_next_one() {
        let spec = spec();
        let mut game = FakeGame::new(2);
        let mut typist = Typist::default();
        typist.type_char(&spec, 'a');
        typist.type_char(&spec, 'b');
        typist.submit(&spec);
        let mut seen = Vec::new();
        while typist.is_busy() {
            seen.push(game.frame(&mut typist, &spec).unwrap_or(0));
        }
        let b = 1u16 << pad::B;
        let start = 1u16 << pad::START;
        let presses: Vec<u16> = seen
            .iter()
            .copied()
            .filter(|&x| x != 0)
            .collect::<Vec<_>>()
            .chunks(PRESS_FRAMES as usize)
            .map(|c| c[0])
            .collect();
        assert_eq!(presses, [b, b, start]);
        assert!(
            seen.windows(2)
                .all(|w| w[0] == w[1] || w[0] == 0 || w[1] == 0),
            "no button changes without a gap"
        );
    }

    /// Memory as a second-generation naming screen leaves it for a name of
    /// `max` letters stored at `NAME`.
    fn gen2(max: u8) -> RefCell<HashMap<u32, u8>> {
        const NAME: u32 = 0xD47D;
        let mut mem = HashMap::from([
            (0xC6D0, NAME as u8),
            (0xC6D1, (NAME >> 8) as u8),
            (0xC6D2, 0),
            (0xC6D3, max),
            (NAME, 0xF2),
            (NAME + u32::from(max), END),
        ]);
        for i in 1..u32::from(max) {
            mem.insert(NAME + i, 0xEB);
        }
        RefCell::new(mem)
    }

    fn type_into(mem: &RefCell<HashMap<u32, u8>>, text: &str) -> Vec<u16> {
        let spec = Profile::built_in()
            .into_iter()
            .find(|p| p.id == "crystal")
            .unwrap()
            .typing
            .unwrap();
        let mut typist = Typist::default();
        for ch in text.chars() {
            typist.type_char(&spec, ch);
        }
        typist.submit(&spec);
        let mut held = Vec::new();
        for _ in 0..400 {
            let read = |a: u32| mem.borrow().get(&a).copied();
            let mut write = |a: u32, v: u8| mem.borrow_mut().insert(a, v).is_some();
            held.push(typist.step(&spec, &read, &mut write).unwrap_or(0));
        }
        held
    }

    #[test]
    fn second_generation_names_are_written_where_the_game_keeps_them() {
        let mem = gen2(7);
        let held = type_into(&mem, "Alex");
        let m = mem.borrow();
        let name: Vec<u8> = (0..8).map(|i| m[&(0xD47D + i)]).collect();
        assert_eq!(
            name,
            [0x80, 0xAB, 0xA4, 0xB7, 0xF2, 0xEB, 0xEB, END],
            "A l e x, the cursor mark, two empty places, the end"
        );
        assert_eq!(m[&0xC6D2], 4, "the game's letter count");
        let taps: Vec<u16> = held
            .iter()
            .copied()
            .filter(|&b| b != 0)
            .collect::<Vec<_>>()
            .chunks(PRESS_FRAMES as usize)
            .map(|c| c[0])
            .collect();
        assert_eq!(
            taps,
            [1 << pad::START, 1 << pad::A],
            "no redraw taps, then Start and A to confirm"
        );
    }

    #[test]
    fn second_generation_names_stop_at_the_games_own_limit() {
        let mem = gen2(7);
        type_into(&mem, "ABCDEFGHIJ");
        let m = mem.borrow();
        assert_eq!(m[&0xC6D2], 7);
        assert_eq!(m[&(0xD47D + 6)], 0x86, "the seventh letter is G");
        assert_eq!(m[&(0xD47D + 7)], END, "the end of the name is untouched");
    }
}
