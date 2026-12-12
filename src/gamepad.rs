//! Controllers. Every connected controller drives the game at once.

use gilrs::{Axis, Button, Gilrs};
use omniboy::retro::pad;

/// How far a stick must be pushed to count as a direction.
const STICK: f32 = 0.5;

/// How far a stick may rest off its centre and still count as let go. Worn
/// sticks do not come all the way back.
const REST: f32 = 0.2;

pub struct Gamepads {
    gilrs: Gilrs,
}

/// What the controllers hold at one moment.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Held {
    /// The buttons and the direction buttons, as a bit per `pad` number.
    pub buttons: u16,
    /// The direction each left stick points in, as `pad` bits, for menus
    /// and for games whose handheld had no stick.
    pub pointing: u16,
    /// How far the left stick is pushed, of the controller that pushes it
    /// farthest: see `tilt`. None when every stick is let go.
    pub tilt: Option<(f32, f32)>,
}

impl Held {
    /// Everything held, with a pushed stick counted as a direction button.
    pub fn all(&self) -> u16 {
        self.buttons | self.pointing
    }
}

impl Gamepads {
    pub fn open() -> Option<Gamepads> {
        Gilrs::new().ok().map(|gilrs| Gamepads { gilrs })
    }

    /// What is held right now.
    ///
    /// The bottom face button is A and the right one is B, so "accept" and
    /// "back" sit where they do on an Xbox controller.
    pub fn held(&mut self) -> Held {
        // Reading the events keeps the library's picture of each pad fresh.
        while self.gilrs.next_event().is_some() {}
        let mut held = Held::default();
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
                    held.buttons |= 1 << bit;
                }
            }
            let (x, y) = (g.value(Axis::LeftStickX), g.value(Axis::LeftStickY));
            held.pointing |= stick(x, y);
            held.tilt = farther(held.tilt, tilt(x, y));
        }
        held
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

/// How far a stick is pushed, for a game that cares: right and up are
/// positive, and the farthest push in any direction is 1. A stick resting
/// near its centre gives None, and the push grows from nothing just past
/// that rest, so a gentle push is a gentle walk and not a jump.
pub fn tilt(x: f32, y: f32) -> Option<(f32, f32)> {
    let far = x.hypot(y);
    if !far.is_finite() || far < REST {
        return None;
    }
    // Many sticks reach past 1 in their corners. The handheld's did not.
    let push = ((far - REST) / (1.0 - REST)).min(1.0);
    Some((x / far * push, y / far * push))
}

/// The stronger of two pushes.
fn farther(a: Option<(f32, f32)>, b: Option<(f32, f32)>) -> Option<(f32, f32)> {
    match (a, b) {
        (Some(a), Some(b)) if a.0.hypot(a.1) >= b.0.hypot(b.1) => Some(a),
        (a, b) => b.or(a),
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

    #[test]
    fn a_resting_stick_is_let_go_and_a_push_grows_from_nothing() {
        let near = |a: f32, b: f32| (a - b).abs() < 0.001;
        assert_eq!(tilt(0.0, 0.0), None);
        assert_eq!(tilt(0.1, -0.15), None, "a worn stick off its centre");
        let (x, y) = tilt(0.21, 0.0).expect("just past the rest");
        assert!(x > 0.0 && x < 0.05 && y == 0.0, "a gentle start, got {x}");
        let (x, y) = tilt(0.6, 0.0).expect("half way");
        assert!(near(x, 0.5) && y == 0.0);
        let (x, y) = tilt(0.0, -1.0).expect("all the way down");
        assert!(x == 0.0 && near(y, -1.0));
        // A corner of a square stick is still only a full push.
        let (x, y) = tilt(1.0, 1.0).expect("a corner");
        assert!(near(x.hypot(y), 1.0) && near(x, y));
        // The direction is kept.
        let (x, y) = tilt(-0.3, 0.4).expect("up and left");
        assert!(near(x / y, -0.75) && x < 0.0 && y > 0.0);
        assert_eq!(tilt(f32::NAN, 0.0), None);
    }

    #[test]
    fn the_stick_pushed_farthest_counts() {
        assert_eq!(farther(None, None), None);
        assert_eq!(farther(Some((0.5, 0.0)), None), Some((0.5, 0.0)));
        assert_eq!(farther(None, Some((0.0, -0.4))), Some((0.0, -0.4)));
        assert_eq!(
            farther(Some((0.3, 0.0)), Some((0.0, 0.9))),
            Some((0.0, 0.9))
        );
        assert_eq!(
            farther(Some((0.0, 0.9)), Some((0.3, 0.0))),
            Some((0.0, 0.9))
        );
    }
}
