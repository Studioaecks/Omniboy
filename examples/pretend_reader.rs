//! A pretend cartridge reader on a serial port, for trying Omniboy's
//! cartridge copying without a reader or a cartridge.
//!
//! Make a pair of connected ports, for example with
//! `socat -d -d pty,raw,echo=0 pty,raw,echo=0`, run this on one of them and
//! Omniboy on the other:
//!
//! ```text
//! cargo run --example pretend_reader -- /dev/pts/3
//! omniboy --read-cartridge --reader /dev/pts/4
//! ```
//!
//! The cartridge it holds is made up here: a title, sums that add up and
//! filler. Give a second argument to leave the slot empty.

use omniboy::reader::Link;
use omniboy::reader::pretend::{self, Pretend};
use std::time::Duration;

fn main() -> std::io::Result<()> {
    let mut args = std::env::args().skip(1);
    let Some(path) = args.next() else {
        eprintln!("usage: pretend_reader PORT [empty]");
        std::process::exit(2);
    };
    let mut port = serial2::SerialPort::open(&path, 115_200)?;
    port.set_read_timeout(Duration::from_secs(3600))?;
    let save: Vec<u8> = (0..0x8000).map(|at| (at % 251) as u8).collect();
    let mut pretend = Pretend::new(pretend::game("PRETEND GAME", 0x40000, true), save);
    pretend.cartridge = args.next().is_none();
    pretend.piece = 4096;
    eprintln!("pretend reader on {path}");
    let mut packet = [0u8; 64];
    loop {
        port.read_exact(&mut packet)?;
        pretend
            .send(&packet)
            .expect("the pretend reader takes anything");
        let mut answer = Vec::new();
        while pretend.receive(&mut answer, Duration::ZERO).unwrap_or(0) > 0 {}
        port.write_all(&answer)?;
        eprintln!("heard {:#04x}, answered {} bytes", packet[0], answer.len());
    }
}
