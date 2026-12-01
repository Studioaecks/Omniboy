//! Controllers. Every connected controller drives the game at once.

use gilrs::{Axis, Button, Gilrs};
use omniboy::retro::pad;

/// How far a stick must be pushed to count as a direction.
const STICK: f32 = 0.5;

pub struct Gamepads {
    gilrs: Gilrs,
}

impl Gamepads {
    pub fn open() -> Option<Gamepads> {
        Gilrs::new().ok().map(|gilrs| Gamepads { gilrs })
    }

    /// The buttons held right now, as a bit per `pad` number.
    ///
    /// The bottom face button is A and the right one is B, so "accept" and
    /// "back" sit where they do on an Xbox controller.
    pub fn buttons(&mut self) -> u16 {
        // Reading the events keeps the library's picture of each pad fresh.
        while self.gilrs.next_event().is_some() {}
        let mut bits = 0u16;
        for (_, g) in self.gilrs.gamepads() {
            let map = [
                (Button::South, pad::A),
                (Button::East, pad::B),
                (Button::North, pad::X),
                (Button::West, pad::Y),
                (Button::Start, pad::START),
                (Button::Select, pad::SELECT),
                (Button::DPadUp, pad::UP),
                (Button::DPadDown, pad::DOWN),
                (Button::DPadLeft, pad::LEFT),
                (Button::DPadRight, pad::RIGHT),
                (Button::LeftTrigger, pad::L),
                (Button::RightTrigger, pad::R),
            ];
            for (button, bit) in map {
                if g.is_pressed(button) {
                    bits |= 1 << bit;
                }
            }
            bits |= stick(g.value(Axis::LeftStickX), g.value(Axis::LeftStickY));
        }
        bits
    }
}

/// Turns a stick position into at most one direction, the stronger one.
/// Up is positive on the vertical axis.
pub fn stick(x: f32, y: f32) -> u16 {
    if x.abs().max(y.abs()) < STICK {
        0
    } else if x.abs() > y.abs() {
        1 << if x > 0.0 { pad::RIGHT } else { pad::LEFT }
    } else {
        1 << if y > 0.0 { pad::UP } else { pad::DOWN }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stick_gives_one_direction_past_the_dead_zone() {
        assert_eq!(stick(0.2, -0.3), 0);
        assert_eq!(stick(0.9, 0.4), 1 << pad::RIGHT);
        assert_eq!(stick(-0.6, 0.1), 1 << pad::LEFT);
        assert_eq!(stick(0.3, 0.8), 1 << pad::UP);
        assert_eq!(stick(0.0, -1.0), 1 << pad::DOWN);
    }
}
