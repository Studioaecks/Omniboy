//! Typing names with the real keyboard.
//!
//! Games of this era make you pick letters from an on-screen grid. When a
//! profile describes the game's naming screen, Omniboy lets the player type
//! instead: each typed character is written into the game's own name buffer,
//! and one button tap makes the game redraw the name.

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

    /// Queues the tap that confirms the name.
    pub fn submit(&mut self, spec: &Typing) {
        if self.queue.len() < QUEUE_LIMIT {
            self.queue.push_back(Action::Tap(
                pad::by_name(&spec.submit).unwrap_or(pad::START),
            ));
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
                    1u16 << pad::by_name(&spec.redraw).unwrap_or(pad::B)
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

/// Writes one character at the end of the name in the game's buffer.
///
/// The game only redraws the name after a button press. Its "delete" button
/// does nothing but redraw when its own count of letters is zero, so the
/// count is zeroed here and the caller taps that button. The game recounts
/// the letters from the buffer as part of the redraw.
fn append(
    spec: &Typing,
    code: u8,
    read: &dyn Fn(u32) -> Option<u8>,
    write: &mut dyn FnMut(u32, u8) -> bool,
) -> bool {
    let limit = spec.limit(read) as u32;
    let mut len = 0;
    loop {
        match read(spec.buffer + len) {
            Some(b) if b == spec.terminator => break,
            Some(_) if len < limit => len += 1,
            // No terminator within the limit, or unreadable memory.
            _ => return false,
        }
    }
    if len >= limit {
        return false;
    }
    write(spec.buffer + len, code)
        && write(spec.buffer + len + 1, spec.terminator)
        && write(spec.length, 0)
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
}
