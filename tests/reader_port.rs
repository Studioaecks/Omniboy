//! The cartridge reader's serial side, tried on a real serial port: a pair
//! of connected ports, with a pretend reader holding a made-up cartridge on
//! the far end. No reader and no cartridge are involved.
//!
//! Linux only. Opening a serial port includes giving it a speed, and macOS
//! refuses that for the made-up ports a test can create, though not for a
//! real one. Windows has no such ports at all.
#![cfg(all(target_os = "linux", feature = "reader"))]

use omniboy::reader::pretend::{self, Pretend};
use omniboy::reader::{Link, Operator, Problem, Reader, Step};
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::FromRawFd;
use std::path::PathBuf;
use std::time::Duration;

/// A pair of connected ports. The far end is a plain file for the pretend
/// reader. The near end is a serial port with a path, as a reader's is;
/// the file that comes with it keeps the pair alive until it is dropped.
fn pair() -> (File, PathBuf, File) {
    let (mut far, mut near) = (0, 0);
    let mut name = [0 as libc::c_char; 256];
    let made = unsafe {
        libc::openpty(
            &mut far,
            &mut near,
            name.as_mut_ptr(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    assert_eq!(made, 0, "no pair of ports could be made");
    let path = unsafe { std::ffi::CStr::from_ptr(name.as_ptr()) };
    let path = PathBuf::from(path.to_str().unwrap());
    unsafe { (File::from_raw_fd(far), path, File::from_raw_fd(near)) }
}

/// Runs a pretend reader on `far` until the other end hangs up, then hands
/// it back for a look at what it was told.
fn stand_in(mut far: File, mut pretend: Pretend) -> std::thread::JoinHandle<Pretend> {
    std::thread::spawn(move || {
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
    let (far, path, keep) = pair();
    let game = pretend::game("OMNI TEST", 0x20000, true);
    let save: Vec<u8> = (0..0x2000).map(|at| (at % 251) as u8).collect();
    // Opened by its path, as a real reader's port is.
    let mut operator = Operator::open(&path).unwrap();
    let device = stand_in(far, Pretend::new(game.clone(), save.clone()));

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

    drop((operator, keep));
    let pretend = device.join().unwrap();
    assert!(pretend.was_only_read());
}

#[test]
fn an_empty_slot_is_told_from_a_silent_port() {
    // A reader with nothing in it answers, and says so.
    let (far, path, keep) = pair();
    let mut operator = Operator::open(&path).unwrap();
    let mut empty = Pretend::new(pretend::game("X", 0x8000, false), Vec::new());
    empty.cartridge = false;
    let device = stand_in(far, empty);
    assert_eq!(
        Reader::new(&mut operator).cartridge(),
        Err(Problem::NoCartridge)
    );
    drop((operator, keep));
    device.join().unwrap();

    // A port with nobody on the far end is given up on, not waited for
    // without end.
    let (_far, path, _keep) = pair();
    let mut operator = Operator::open(&path).unwrap();
    let problem = Reader::new(&mut operator).cartridge().unwrap_err();
    assert!(matches!(problem, Problem::Silent { .. }), "{problem:?}");
}
