//! The cartridge reader's serial side, tried on a real serial port: a pair
//! of connected ports, with a pretend reader holding a made-up cartridge on
//! the far end. No reader and no cartridge are involved.
#![cfg(all(unix, feature = "reader"))]

use omniboy::reader::pretend::{self, Pretend};
use omniboy::reader::{Link, Operator, Problem, Reader, Step};
use serial2::SerialPort;
use std::path::Path;
use std::time::Duration;

/// Runs a pretend reader on `far` until the other end hangs up, then hands
/// it back for a look at what it was told.
fn stand_in(far: SerialPort, mut pretend: Pretend) -> std::thread::JoinHandle<Pretend> {
    std::thread::spawn(move || {
        let mut far = far;
        far.set_read_timeout(Duration::from_secs(3)).unwrap();
        let mut packet = [0u8; 64];
        while far.read_exact(&mut packet).is_ok() {
            pretend.send(&packet).unwrap();
            let mut answer = Vec::new();
            while pretend.receive(&mut answer, Duration::ZERO).unwrap() > 0 {}
            if far.write_all(&answer).is_err() {
                break;
            }
        }
        pretend
    })
}

#[test]
fn a_cartridge_is_copied_through_a_serial_port() {
    let (near, far) = SerialPort::pair().unwrap();
    let game = pretend::game("OMNI TEST", 0x20000, true);
    let save: Vec<u8> = (0..0x2000).map(|at| (at % 251) as u8).collect();
    let device = stand_in(far, Pretend::new(game.clone(), save.clone()));

    let mut operator = Operator::on(near, Path::new("pretend"));
    let mut seen = Vec::new();
    let copied = Reader::new(&mut operator)
        .copy(&mut |step, got, of| {
            if got == of {
                seen.push((step, of));
            }
        })
        .unwrap();
    assert_eq!(copied.game, game);
    assert_eq!(copied.save, Some(save));
    assert!(!copied.doubtful);
    assert_eq!(seen, [(Step::Game, 0x20000), (Step::Save, 0x2000)]);

    drop(operator);
    let pretend = device.join().unwrap();
    assert!(pretend.was_only_read());
}

#[test]
fn an_empty_slot_is_told_from_a_silent_port() {
    // A reader with nothing in it answers, and says so.
    let (near, far) = SerialPort::pair().unwrap();
    let mut empty = Pretend::new(pretend::game("X", 0x8000, false), Vec::new());
    empty.cartridge = false;
    let device = stand_in(far, empty);
    let mut operator = Operator::on(near, Path::new("pretend"));
    assert_eq!(
        Reader::new(&mut operator).cartridge(),
        Err(Problem::NoCartridge)
    );
    drop(operator);
    device.join().unwrap();
}
