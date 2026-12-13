//! End-to-end check of the host and the trigger against a real core.
//!
//! The game used here is built by the test itself: a few dozen bytes of
//! original machine code that write the two memory values the Yellow
//! profile looks for. No commercial game is involved.
//!
//! The test needs an mGBA libretro core. Point OMNIBOY_TEST_CORE at one to
//! run it; without that variable the test passes without doing anything.

mod on_windows;

use omniboy::profile::{Profile, Watcher};
use omniboy::retro::Core;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Omniboy hosts one core at a time, so these tests take turns.
static ONE_CORE: Mutex<()> = Mutex::new(());

/// A 32 KB Game Boy program: wait about 30 frames, then store 0x26 at
/// 0xD35D and set bit 5 at 0xCD60, then idle forever.
fn tiny_game() -> Vec<u8> {
    let mut rom = vec![0u8; 0x8000];
    // Entry point: nop, jp 0x0150.
    rom[0x100..0x104].copy_from_slice(&[0x00, 0xC3, 0x50, 0x01]);
    // The first four bytes of the header's logo field, which is how the
    // core tells a Game Boy program from other files.
    rom[0x104..0x108].copy_from_slice(&[0xCE, 0xED, 0x66, 0x66]);
    rom[0x134..0x13B].copy_from_slice(b"OMNIBOY");
    // Flagged as made for the Super Game Boy, like the first games Omniboy
    // supports. It must still run as a plain handheld game.
    rom[0x146] = 0x03;
    rom[0x14B] = 0x33;
    let program: &[u8] = &[
        0xF3, //             di
        0x06, 0x1E, //       ld b, 30
        // wait_frame:
        0xF0, 0x44, //       ldh a, [0x44]   ; current scanline
        0xFE, 0x90, //       cp 144
        0x20, 0xFA, //       jr nz, -6       ; until scanline 144
        // leave_line:
        0xF0, 0x44, //       ldh a, [0x44]
        0xFE, 0x90, //       cp 144
        0x28, 0xFA, //       jr z, -6        ; until it has passed
        0x05, //             dec b
        0x20, 0xF1, //       jr nz, wait_frame
        0x3E, 0x26, //       ld a, 0x26
        0xEA, 0x5D, 0xD3, // ld [0xD35D], a
        0x3E, 0x20, //       ld a, 0x20
        0xEA, 0x60, 0xCD, // ld [0xCD60], a
        0x18, 0xFE, //       jr -2
    ];
    rom[0x150..0x150 + program.len()].copy_from_slice(program);
    let sum = rom[0x134..0x14D]
        .iter()
        .fold(0u8, |x, &b| x.wrapping_sub(b).wrapping_sub(1));
    rom[0x14D] = sum;
    rom
}

#[test]
fn bedroom_pc_trigger_fires_once_in_a_real_core() {
    let _turn = ONE_CORE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(core_path) = std::env::var_os("OMNIBOY_TEST_CORE").map(PathBuf::from) else {
        eprintln!("OMNIBOY_TEST_CORE is not set, skipping");
        return;
    };
    let profile = Profile::built_in()
        .into_iter()
        .find(|p| p.id == "yellow")
        .unwrap();
    let dir = std::env::temp_dir();
    let mut core =
        Core::start(&core_path, tiny_game(), &dir.join("omniboy-test.gb"), &dir).unwrap();
    assert!(
        core.fps > 59.0 && core.fps < 60.5,
        "handheld speed, not Super Game Boy speed: {} fps",
        core.fps
    );

    let mut watcher = Watcher::default();
    let mut fired_at = Vec::new();
    for frame in 0..120 {
        core.run_frame();
        let holds = profile.pc_on.holds(&|a| core.read(a));
        if watcher.update(holds) {
            fired_at.push(frame);
        }
    }
    assert_eq!(fired_at.len(), 1, "fired at frames {fired_at:?}");
    assert!(
        fired_at[0] >= 20,
        "fired too early, at frame {}",
        fired_at[0]
    );
    core.with_frame(|pixels, w, h| {
        assert_eq!((w, h), (160, 144));
        assert_eq!(pixels.len(), w * h);
    });
    assert!(
        !core.take_audio().is_empty(),
        "the core produced no sound samples"
    );

    // Working memory can be written, the cartridge cannot.
    assert!(core.write(0xCD60, 0x00));
    assert_eq!(core.read(0xCD60), Some(0x00));
    let entry = core.read(0x0101);
    assert!(!core.write(0x0101, 0x55), "the game cartridge is read-only");
    assert_eq!(core.read(0x0101), entry);
}

/// A Game Boy Advance program: wait about half a second, then store the two
/// values the FireRed profile looks for, and idle. A dozen original
/// instructions and a header, nothing else.
fn tiny_advance_game() -> Vec<u8> {
    let mut rom = vec![0u8; 0x400];
    let words: [(usize, u32); 14] = [
        (0x00, 0xEA00_002E), // b 0xC0
        (0xC0, 0xE3A0_2602), // mov r2, #0x200000
        (0xC4, 0xE252_2001), // subs r2, r2, #1
        (0xC8, 0x1AFF_FFFD), // bne 0xC4
        (0xCC, 0xE59F_001C), // ldr r0, [0xF0]
        (0xD0, 0xE3A0_1002), // mov r1, #2
        (0xD4, 0xE5C0_1000), // strb r1, [r0]
        (0xD8, 0xE59F_0014), // ldr r0, [0xF4]
        (0xDC, 0xE3A0_108A), // mov r1, #0x8A
        (0xE0, 0xE5C0_1000), // strb r1, [r0]
        (0xE4, 0xE3A0_100E), // mov r1, #0x0E
        (0xE8, 0xE5C0_1001), // strb r1, [r0, #1]
        (0xEC, 0xEAFF_FFFE), // b 0xEC
        (0xF0, 0x0203_6E0E), // where the room number lives
    ];
    for (at, word) in words {
        rom[at..at + 4].copy_from_slice(&word.to_le_bytes());
    }
    rom[0xF4..0xF8].copy_from_slice(&0x0203_1FBCu32.to_le_bytes()); // the PC's map square
    rom[0xA0..0xAC].copy_from_slice(b"OMNIBOY TEST");
    rom[0xAC..0xB0].copy_from_slice(b"ZZZE");
    rom[0xB2] = 0x96;
    let sum = rom[0xA0..0xBD]
        .iter()
        .fold(0u8, |x, &b| x.wrapping_sub(b))
        .wrapping_sub(0x19);
    rom[0xBD] = sum;
    rom
}

#[test]
fn advance_memory_is_read_at_its_own_addresses() {
    let _turn = ONE_CORE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(core_path) = std::env::var_os("OMNIBOY_TEST_CORE").map(PathBuf::from) else {
        eprintln!("OMNIBOY_TEST_CORE is not set, skipping");
        return;
    };
    let profile = Profile::built_in()
        .into_iter()
        .find(|p| p.id == "firered")
        .unwrap();
    let dir = std::env::temp_dir();
    let mut core = Core::start(
        &core_path,
        tiny_advance_game(),
        &dir.join("omniboy-test.gba"),
        &dir,
    )
    .unwrap();
    let mut watcher = Watcher::new(profile.pc_on.settle);
    let mut first_true = None;
    let mut fired_at = Vec::new();
    for frame in 0..240 {
        core.run_frame();
        let holds = profile.pc_on.holds(&|a| core.read(a));
        if holds && first_true.is_none() {
            first_true = Some(frame);
        }
        if watcher.update(holds) {
            fired_at.push(frame);
        }
    }
    let first_true = first_true.expect("the trigger never held");
    assert!(first_true >= 5, "held too early, at frame {first_true}");
    assert_eq!(fired_at, [first_true + 20], "fires once it has settled");
    core.with_frame(|pixels, w, h| {
        assert_eq!((w, h), (240, 160));
        assert_eq!(pixels.len(), w * h);
    });
    // Switching the PC off again, the way the game does it.
    assert!(core.write(0x0203_1FBC, 0x8F));
    assert!(!profile.pc_on.holds(&|a| core.read(a)));
}

/// A Game Boy program on a cartridge with a clock: read the clock's minute
/// and store it at 0xC000, then idle.
fn tiny_clock_game() -> Vec<u8> {
    let mut rom = vec![0u8; 0x8000];
    rom[0x100..0x104].copy_from_slice(&[0x00, 0xC3, 0x50, 0x01]);
    rom[0x104..0x108].copy_from_slice(&[0xCE, 0xED, 0x66, 0x66]);
    rom[0x134..0x13B].copy_from_slice(b"OMNIBOY");
    rom[0x147] = 0x10; // memory, battery and clock
    rom[0x149] = 0x03; // 32 KB of save memory
    let program: &[u8] = &[
        0xF3, //             di
        0x3E, 0x0A, //       ld a, 0x0A
        0xEA, 0x00, 0x00, // ld [0x0000], a  ; open the cartridge memory
        0x3E, 0x09, //       ld a, 0x09
        0xEA, 0x00, 0x40, // ld [0x4000], a  ; pick the clock's minute
        0xAF, //             xor a
        0xEA, 0x00, 0x60, // ld [0x6000], a
        0x3C, //             inc a
        0xEA, 0x00, 0x60, // ld [0x6000], a  ; latch the clock
        0xFA, 0x00, 0xA0, // ld a, [0xA000]
        0xEA, 0x00, 0xC0, // ld [0xC000], a
        0x18, 0xFE, //       jr -2
    ];
    rom[0x150..0x150 + program.len()].copy_from_slice(program);
    let sum = rom[0x134..0x14D]
        .iter()
        .fold(0u8, |x, &b| x.wrapping_sub(b).wrapping_sub(1));
    rom[0x14D] = sum;
    rom
}

/// A Game Boy program on a cartridge with a battery: each time it is
/// started it adds one to the first byte of its save memory, then idles.
/// So its save is another one after every start.
fn tiny_saving_game() -> Vec<u8> {
    let mut rom = vec![0u8; 0x8000];
    rom[0x100..0x104].copy_from_slice(&[0x00, 0xC3, 0x50, 0x01]);
    rom[0x104..0x108].copy_from_slice(&[0xCE, 0xED, 0x66, 0x66]);
    rom[0x134..0x13B].copy_from_slice(b"OMNIBOY");
    rom[0x147] = 0x03; // memory and battery
    rom[0x149] = 0x02; // 8 KB of save memory
    let program: &[u8] = &[
        0xF3, //             di
        0x3E, 0x0A, //       ld a, 0x0A
        0xEA, 0x00, 0x00, // ld [0x0000], a  ; open the cartridge memory
        0xFA, 0x00, 0xA0, // ld a, [0xA000]
        0x3C, //             inc a
        0xEA, 0x00, 0xA0, // ld [0xA000], a
        0x18, 0xFE, //       jr -2
    ];
    rom[0x150..0x150 + program.len()].copy_from_slice(program);
    let sum = rom[0x134..0x14D]
        .iter()
        .fold(0u8, |x, &b| x.wrapping_sub(b).wrapping_sub(1));
    rom[0x14D] = sum;
    rom
}

/// A Game Boy program on a cartridge with a battery that never stops
/// counting in the first byte of its save memory. Its save is never
/// done changing, so Omniboy writes it at the slow pace only, or when it
/// has a reason to.
#[cfg(windows)]
fn tiny_counting_game() -> Vec<u8> {
    let mut rom = vec![0u8; 0x8000];
    rom[0x100..0x104].copy_from_slice(&[0x00, 0xC3, 0x50, 0x01]);
    rom[0x104..0x108].copy_from_slice(&[0xCE, 0xED, 0x66, 0x66]);
    rom[0x134..0x13B].copy_from_slice(b"OMNIBOY");
    rom[0x147] = 0x03; // memory and battery
    rom[0x149] = 0x02; // 8 KB of save memory
    let program: &[u8] = &[
        0xF3, //             di
        0x3E, 0x0A, //       ld a, 0x0A
        0xEA, 0x00, 0x00, // ld [0x0000], a  ; open the cartridge memory
        0x21, 0x00, 0xA0, // ld hl, 0xA000
        0x34, //             inc [hl]
        0x18, 0xFD, //       jr -3
    ];
    rom[0x150..0x150 + program.len()].copy_from_slice(program);
    let sum = rom[0x134..0x14D]
        .iter()
        .fold(0u8, |x, &b| x.wrapping_sub(b).wrapping_sub(1));
    rom[0x14D] = sum;
    rom
}

/// Signing out, shutting down and restarting on Windows: the system asks
/// each program's window whether the session may end, then says that it
/// does, and ends the program soon after. Omniboy saves the game at the
/// question and leaves in good order at the announcement. The test says
/// to the window what the system would.
///
/// Needs OMNIBOY_TEST_CORE.
#[cfg(windows)]
#[test]
fn windows_ending_the_session_saves_the_game_and_ends_omniboy() {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    use windows_sys::Win32::UI::WindowsAndMessaging::{WM_ENDSESSION, WM_QUERYENDSESSION};

    let _turn = ONE_CORE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(core_path) = std::env::var_os("OMNIBOY_TEST_CORE").map(PathBuf::from) else {
        eprintln!("OMNIBOY_TEST_CORE is not set, skipping");
        return;
    };
    let built = PathBuf::from(env!("CARGO_BIN_EXE_omniboy"));
    let dir = std::env::temp_dir().join(format!("omniboy-session-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("games")).unwrap();
    let program = dir.join(built.file_name().unwrap());
    std::fs::copy(&built, &program).unwrap();
    let game = dir.join("games/Counter.gb");
    std::fs::write(&game, tiny_counting_game()).unwrap();
    let said_file = dir.join("said.txt");
    // Stopped when the test is over, however it ends.
    struct Running(std::process::Child);
    impl Drop for Running {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let mut running = Running(
        Command::new(&program)
            .arg("--windowed")
            .arg("--core")
            .arg(&core_path)
            .arg(&game)
            .args(["--frames", "100000"])
            .stdout(Stdio::null())
            .stderr(std::fs::File::create(&said_file).unwrap())
            .spawn()
            .unwrap(),
    );
    let window = on_windows::window_of(running.0.id(), "Omniboy", Duration::from_secs(120))
        .expect("Omniboy's window");
    // The game plays for a little while: well under the ten seconds
    // after which its save is written whatever happens.
    std::thread::sleep(Duration::from_secs(2));
    let save = dir.join("omniboy-data/saves/Counter.sav");
    let had_saved = save.is_file();
    assert!(!had_saved, "a save that keeps changing is not written yet");

    // "May the session end?" Omniboy saves before it answers, and does
    // not stand in the way. The session may still go on, so it plays on.
    let answer = on_windows::say(window, WM_QUERYENDSESSION, 0);
    assert!(
        matches!(answer, Some(yes) if yes != 0),
        "asked whether the session may end, Omniboy answered {answer:?}"
    );
    assert!(save.is_file(), "the game is saved before the answer");
    assert!(
        running.0.try_wait().unwrap().is_none(),
        "the session may go on, and so does the game"
    );

    // "The session ends." Omniboy leaves as by Save and quit.
    let _ = on_windows::say(window, WM_ENDSESSION, 1);
    let begun = Instant::now();
    let ended = loop {
        match running.0.try_wait().unwrap() {
            Some(status) => break Some(status),
            None if begun.elapsed() > Duration::from_secs(60) => break None,
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    };
    let said = std::fs::read_to_string(&said_file).unwrap_or_default();
    to_the_log(&format!(
        "Windows ending the session: saved before the question {had_saved}, \
         answered {answer:?}, ended {ended:?} after {:.2} s, and said:\n{said}",
        begun.elapsed().as_secs_f64()
    ));
    let ended = ended.unwrap_or_else(|| panic!("Omniboy did not end\n{said}"));
    assert!(ended.success(), "{ended:?}\n{said}");
    assert!(
        said.contains("the session may be about to end: the game is saved"),
        "{said}"
    );
    assert!(said.contains("the system asked Omniboy to end"), "{said}");
    // Left in good order: the game is not held against the next start.
    assert!(!dir.join("omniboy-data/starting.txt").exists());
    drop(running);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_cartridge_clock_travels_with_the_save() {
    let _turn = ONE_CORE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(core_path) = std::env::var_os("OMNIBOY_TEST_CORE").map(PathBuf::from) else {
        eprintln!("OMNIBOY_TEST_CORE is not set, skipping");
        return;
    };
    let dir = std::env::temp_dir();
    let start = || {
        Core::start(
            &core_path,
            tiny_clock_game(),
            &dir.join("omniboy-clock.gb"),
            &dir,
        )
        .unwrap()
    };
    let core = start();
    let empty = core.save_ram();
    assert_eq!(empty.len(), 0x8000 + 48, "save memory plus the clock");
    drop(core);

    // A save whose clock says 42 minutes, last looked at just now.
    let mut save = empty;
    save[100] = 0x5A;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let clock = &mut save[0x8000..];
    clock.fill(0);
    clock[4..8].copy_from_slice(&42u32.to_le_bytes()); // minute
    clock[24..28].copy_from_slice(&42u32.to_le_bytes()); // latched minute
    clock[40..48].copy_from_slice(&now.to_le_bytes());
    let mut core = start();
    core.load_save_ram(&save);
    for _ in 0..10 {
        core.run_frame();
    }
    assert_eq!(
        core.read(0xC000),
        Some(42),
        "the game reads the saved minute"
    );
    let after = core.save_ram();
    assert_eq!(after.len(), save.len());
    assert_eq!(after[100], 0x5A);
}

/// Teaching against a real core: the six moments are staged by writing the
/// working memory of the idle test program, the way a game would change
/// it, and its video memory, so that the picture changes too.
#[test]
fn a_lesson_learns_the_pc_from_a_real_cores_memory_and_picture() {
    use omniboy::library::{self, Platform};
    use omniboy::picture::Grid;
    use omniboy::teach::{self, Eyes, Lesson, STEPS};

    let _turn = ONE_CORE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(core_path) = std::env::var_os("OMNIBOY_TEST_CORE").map(PathBuf::from) else {
        eprintln!("OMNIBOY_TEST_CORE is not set, skipping");
        return;
    };
    let dir = std::env::temp_dir();
    let rom = tiny_game();
    let info = library::identify(&rom, None);
    assert_eq!(info.platform, Platform::GameBoy);
    let mut core = Core::start(&core_path, rom, &dir.join("omniboy-teach.gb"), &dir).unwrap();
    for _ in 0..120 {
        core.run_frame();
    }

    // Addresses the test program leaves alone.
    const ROOM: u32 = 0xD100;
    const SWITCH: u32 = 0xD200;
    const PLACE: u32 = 0xD300;
    const TICKS: u32 = 0xD400;
    // The screen is a grid of 20 by 18 tiles, each a square of the
    // picture. Tile 1 is made solid dark and tile 2 striped, then the grid
    // is filled the way a game would draw: a "room" pattern that depends
    // on the room and scrolls with the player, and a "message" along the
    // bottom rows.
    for i in 0..16 {
        assert!(core.write(0x8010 + i, 0xFF), "video memory can be written");
        core.write(0x8020 + i, if i % 4 < 2 { 0xFF } else { 0x00 });
    }
    let draw = |core: &mut Core, room: u8, place: u8, message: bool| {
        for row in 0..18u32 {
            for col in 0..20u32 {
                let tile = if message && row >= 14 {
                    1
                } else if room == 5 && (col + place as u32).is_multiple_of(5) {
                    2
                } else if room != 5 && (col + row) % 2 == 0 {
                    1
                } else {
                    0
                };
                core.write(0x9800 + row * 32 + col, tile);
            }
        }
    };
    // Each moment: room, switch byte, where the player stands, message.
    let moments: [(u8, u8, u8, bool); 6] = [
        (5, 0x00, 1, false), // at the PC, off
        (5, 0x21, 1, true),  // PC on
        (5, 0x00, 4, false), // a few steps away
        (5, 0x01, 4, false), // the game's menu
        (6, 0x00, 9, false), // outside
        (5, 0x21, 1, true),  // PC on again
    ];
    let mut lesson = Lesson::new(&info.platform);
    let mut ticks = 0u8;
    for (step, (room, switch, place, message)) in moments.into_iter().enumerate() {
        assert_eq!(lesson.step(), step);
        assert!(core.write(ROOM, room));
        assert!(core.write(SWITCH, switch));
        assert!(core.write(PLACE, place));
        draw(&mut core, room, place, message);
        core.run_frame();
        core.run_frame();
        lesson.press(&Eyes {
            read: &|a, n| core.read_range(a, n),
            look: &|| core.with_frame(Grid::of),
        });
        loop {
            ticks = ticks.wrapping_add(1);
            core.write(TICKS, ticks);
            core.run_frame();
            let taken = lesson.frame(&Eyes {
                read: &|a, n| core.read_range(a, n),
                look: &|| core.with_frame(Grid::of),
            });
            if taken {
                break;
            }
        }
    }
    assert_eq!(lesson.step(), STEPS.len());
    let learned = lesson.learned().expect("the PC can be told apart");
    let addrs: Vec<u32> = learned.conditions.iter().map(|c| c.addr).collect();
    assert_eq!(addrs, [ROOM, SWITCH]);
    assert_eq!(learned.conditions[1].mask, Some(0x20));
    let picture = learned.picture.as_ref().expect("the picture told it apart");
    assert_eq!((picture.width, picture.height), (160, 144));
    assert!(
        picture.message.iter().all(|s| s[1] >= 14),
        "message squares are in the bottom rows: {:?}",
        picture.message
    );
    assert!(!picture.room.is_empty());

    let profile = Profile::parse(&teach::profile_text(&info, &learned)).unwrap();
    let seen = |core: &Core| core.with_frame(|f, w, h| profile.pc_on.seen(f, w, h));
    assert!(profile.pc_on.holds(&|a| core.read(a)), "PC on in the room");
    assert!(seen(&core), "and it looks like it");
    core.write(ROOM, 6);
    assert!(!profile.pc_on.holds(&|a| core.read(a)), "another room");
    core.write(ROOM, 5);
    core.write(SWITCH, 0x01);
    assert!(!profile.pc_on.holds(&|a| core.read(a)), "PC off");

    // The picture alone: the message goes, comes back, and shows up in
    // another place.
    draw(&mut core, 5, 1, false);
    core.run_frame();
    core.run_frame();
    assert!(!seen(&core), "no message");
    draw(&mut core, 5, 1, true);
    core.run_frame();
    core.run_frame();
    assert!(seen(&core), "the message again");
    draw(&mut core, 6, 9, true);
    core.run_frame();
    core.run_frame();
    assert!(!seen(&core), "the same message somewhere else");
}

/// A dual-screen program: the main processor paints the top 24 rows of the
/// upper screen red, stores 0x5A at 0x02100000 and idles. Nineteen
/// original instructions and a header.
fn tiny_dual_screen_game() -> Vec<u8> {
    // Assembled from these lines; the comments are the source.
    let program: [u32; 21] = [
        0xE3A0_0301, // mov  r0, #0x04000000      the hardware registers
        0xE59F_1040, // ldr  r1, =0x8003          screens on, main one on top
        0xE280_2C03, // add  r2, r0, #0x300
        0xE582_1004, // str  r1, [r2, #4]
        0xE3A0_1080, // mov  r1, #0x80            video memory block A on
        0xE280_2D09, // add  r2, r0, #0x240
        0xE5C2_1000, // strb r1, [r2]
        0xE3A0_1802, // mov  r1, #0x20000         show block A as a picture
        0xE580_1000, // str  r1, [r0]
        0xE3A0_251A, // mov  r2, #0x06800000      block A
        0xE59F_1020, // ldr  r1, =0x801F          red
        0xE3A0_3B06, // mov  r3, #0x1800          24 rows of 256
        0xE0C2_10B2, // strh r1, [r2], #2
        0xE253_3001, // subs r3, r3, #1
        0x1AFF_FFFC, // bne  back to strh
        0xE3A0_0621, // mov  r0, #0x02100000
        0xE3A0_105A, // mov  r1, #0x5A
        0xE5C0_1000, // strb r1, [r0]
        0xEAFF_FFFE, // b    .
        0x0000_8003,
        0x0000_801F,
    ];
    a_dual_screen_game_of(b"OMNT", &program)
}

/// A dual-screen program that draws in 3D: at every picture the main
/// processor sends four shapes that cover the upper screen, each nearer
/// than the last, with a red, a green, a blue and a white corner, so the
/// colours run into each other across the screen. Behind them is plain
/// blue. Sixty-three original instructions and a header.
fn tiny_dual_screen_3d_game() -> Vec<u8> {
    // Assembled from these lines; the comments are the source.
    let program: [u32; 73] = [
        0xE3A0_0301, // mov  r0, #0x04000000      the hardware registers
        0xE59F_10F0, // ldr  r1, =0x820F          screens, 2D and 3D engines on
        0xE280_2C03, // add  r2, r0, #0x300
        0xE582_1004, // str  r1, [r2, #4]
        0xE59F_10E8, // ldr  r1, =0x00010108      layer 0 shown; it is the 3D picture
        0xE580_1000, // str  r1, [r0]
        0xE3A0_1000, // mov  r1, #0
        0xE1C0_16B0, // strh r1, [r0, #0x60]      plain 3D: no textures, no blending
        0xE280_4B01, // add  r4, r0, #0x400       the 3D ports
        0xE59F_10D8, // ldr  r1, =0x001F7C00      behind everything: solid blue
        0xE582_1050, // str  r1, [r2, #0x50]
        0xE59F_10D4, // ldr  r1, =0x7FFF          and as far away as can be
        0xE1C2_15B4, // strh r1, [r2, #0x54]
        0xE59F_10D0, // ldr  r1, =0xBFFF0000      draw on the whole screen
        0xE584_1180, // str  r1, [r4, #0x180]
        0xE1D0_10B6, // frame: ldrh r1, [r0, #6]  wait for the line below the picture
        0xE351_00C0, // cmp  r1, #192
        0x1AFF_FFFC, // bne  frame
        0xE3A0_1000, // mov  r1, #0
        0xE584_1040, // str  r1, [r4, #0x40]      projection: none
        0xE584_1054, // str  r1, [r4, #0x54]
        0xE3A0_1002, // mov  r1, #2
        0xE584_1040, // str  r1, [r4, #0x40]      position: none
        0xE584_1054, // str  r1, [r4, #0x54]
        0xE59F_10A8, // ldr  r1, =0x001F00C0      solid, both faces drawn
        0xE584_10A4, // str  r1, [r4, #0xA4]
        0xE3A0_1000, // mov  r1, #0
        0xE584_10A8, // str  r1, [r4, #0xA8]      no texture
        0xE3A0_1001, // mov  r1, #1
        0xE584_1100, // str  r1, [r4, #0x100]     four-cornered shapes follow
        0xE3A0_5004, // mov  r5, #4               this many, each nearer than the last
        0xE245_603C, // quad: sub r6, r5, #60
        0xE1A0_6B06, // mov  r6, r6, lsl #22
        0xE1A0_6126, // mov  r6, r6, lsr #2       how near, in its place in a corner
        0xE3A0_101F, // mov  r1, #0x1F            red
        0xE584_1080, // str  r1, [r4, #0x80]
        0xE59F_107C, // ldr  r1, =0x000F03C0      left, bottom
        0xE181_1006, // orr  r1, r1, r6
        0xE584_1090, // str  r1, [r4, #0x90]
        0xE3A0_1E3E, // mov  r1, #0x3E0           green
        0xE584_1080, // str  r1, [r4, #0x80]
        0xE59F_106C, // ldr  r1, =0x000F0040      right, bottom
        0xE181_1006, // orr  r1, r1, r6
        0xE584_1090, // str  r1, [r4, #0x90]
        0xE3A0_1B1F, // mov  r1, #0x7C00          blue
        0xE584_1080, // str  r1, [r4, #0x80]
        0xE59F_105C, // ldr  r1, =0x00010040      right, top
        0xE181_1006, // orr  r1, r1, r6
        0xE584_1090, // str  r1, [r4, #0x90]
        0xE59F_103C, // ldr  r1, =0x7FFF          white
        0xE584_1080, // str  r1, [r4, #0x80]
        0xE59F_104C, // ldr  r1, =0x000103C0      left, top
        0xE181_1006, // orr  r1, r1, r6
        0xE584_1090, // str  r1, [r4, #0x90]
        0xE255_5001, // subs r5, r5, #1
        0x1AFF_FFE6, // bne  quad
        0xE584_1104, // str  r1, [r4, #0x104]     the shapes end
        0xE3A0_1000, // mov  r1, #0
        0xE584_1140, // str  r1, [r4, #0x140]     show them at the next picture
        0xE1D0_10B6, // shown: ldrh r1, [r0, #6]  wait for that line to pass
        0xE351_00C0, // cmp  r1, #192
        0x0AFF_FFFC, // beq  shown
        0xEAFF_FFCF, // b    frame
        0x0000_820F,
        0x0001_0108,
        0x001F_7C00,
        0x0000_7FFF,
        0xBFFF_0000,
        0x001F_00C0,
        0x000F_03C0,
        0x000F_0040,
        0x0001_0040,
        0x0001_03C0,
    ];
    a_dual_screen_game_of(b"OMN3", &program)
}

/// A dual-screen game file around a program for the main processor. The
/// second processor idles. The header's logo area is left empty.
fn a_dual_screen_game_of(code: &[u8; 4], program: &[u32]) -> Vec<u8> {
    assert!(
        program.len() <= 0x80,
        "the second processor's program follows"
    );
    let mut rom = vec![0u8; 0x4400];
    rom[..12].copy_from_slice(b"OMNIBOY TEST");
    rom[12..16].copy_from_slice(code);
    let word =
        |rom: &mut Vec<u8>, at: usize, v: u32| rom[at..at + 4].copy_from_slice(&v.to_le_bytes());
    // Main processor: where its program is in the file, where it starts,
    // where it is loaded, how long it is.
    word(&mut rom, 0x20, 0x4000);
    word(&mut rom, 0x24, 0x0200_0000);
    word(&mut rom, 0x28, 0x0200_0000);
    word(&mut rom, 0x2C, 4 * program.len() as u32);
    // Second processor.
    word(&mut rom, 0x30, 0x4200);
    word(&mut rom, 0x34, 0x0238_0000);
    word(&mut rom, 0x38, 0x0238_0000);
    word(&mut rom, 0x3C, 4);
    word(&mut rom, 0x80, 0x4400);
    word(&mut rom, 0x84, 0x4000);
    rom[0x15C] = 0x56;
    rom[0x15D] = 0xCF;
    let mut crc: u16 = 0xFFFF;
    for &b in &rom[..0x15E] {
        crc ^= b as u16;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xA001
            } else {
                crc >> 1
            };
        }
    }
    rom[0x15E..0x160].copy_from_slice(&crc.to_le_bytes());
    for (i, &w) in program.iter().enumerate() {
        word(&mut rom, 0x4000 + 4 * i, w);
    }
    word(&mut rom, 0x4200, 0xEAFF_FFFE); // b .
    rom
}

/// Needs a DeSmuME libretro core: point OMNIBOY_TEST_DS_CORE at one.
#[test]
fn a_dual_screen_game_runs_and_its_memory_is_read_at_its_own_addresses() {
    use omniboy::library::{self, Platform};

    let _turn = ONE_CORE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(core_path) = std::env::var_os("OMNIBOY_TEST_DS_CORE").map(PathBuf::from) else {
        eprintln!("OMNIBOY_TEST_DS_CORE is not set, skipping");
        return;
    };
    let rom = tiny_dual_screen_game();
    let info = library::identify(&rom, None);
    assert_eq!(info.platform, Platform::DualScreen);
    assert_eq!(info.title.as_deref(), Some("OMNIBOY TESTOMNT"));

    // This core reads the game from its file.
    let dir = std::env::temp_dir().join("omniboy-ds-test");
    std::fs::create_dir_all(dir.join("saves")).unwrap();
    let file = dir.join("omniboy-test.nds");
    std::fs::write(&file, &rom).unwrap();
    let mut core = Core::start(&core_path, rom, &file, &dir).unwrap();
    core.set_ram_address(0x0200_0000);
    for _ in 0..30 {
        core.run_frame();
    }
    core.with_frame(|pixels, w, h| {
        assert_eq!((w, h), (256, 384), "two screens, one above the other");
        assert_eq!(pixels.len(), w * h);
        // The picture is the right way up and its colours are in order:
        // red rows at the very top, none further down.
        assert_eq!(
            pixels[0] & 0xF8F8F8,
            0xF80000,
            "top left: {:06x}",
            pixels[0]
        );
        assert_eq!(pixels[23 * w + 255] & 0xF8F8F8, 0xF80000);
        assert_ne!(pixels[24 * w] & 0xF8F8F8, 0xF80000);
        assert_ne!(pixels[383 * w] & 0xF8F8F8, 0xF80000);
    });
    assert!(core.fps > 59.0 && core.fps < 60.5, "{} fps", core.fps);

    // The program itself sits where it was loaded, and what it stored is
    // where it stored it.
    assert_eq!(core.read_range(0x0200_0000, 4), [0x01, 0x03, 0xA0, 0xE3]);
    assert_eq!(core.read(0x0210_0000), Some(0x5A));
    assert_eq!(core.read(0x0210_0001), Some(0x00));
    assert!(core.write(0x0210_0001, 0x77));
    assert_eq!(core.read_range(0x0210_0000, 2), [0x5A, 0x77]);
    assert_eq!(core.read(0x0240_0000), None, "past the end of memory");

    // A pen on the lower screen and the extra buttons are taken.
    core.set_touch(Some((0.5, 0.75)));
    core.set_buttons(1 << omniboy::retro::pad::X | 1 << omniboy::retro::pad::Y);
    for _ in 0..5 {
        core.run_frame();
    }
    core.set_touch(None);
    core.run_frame();
}

/// The dual-screen core draws 3D pictures by itself, on as many processor
/// cores as Omniboy tells it to use: each draws a band of the screen. The
/// picture has to be whole all the same.
///
/// Needs a DeSmuME libretro core: point OMNIBOY_TEST_DS_CORE at one.
#[test]
fn a_dual_screen_game_draws_in_3d_on_several_processor_cores() {
    let _turn = ONE_CORE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(core_path) = std::env::var_os("OMNIBOY_TEST_DS_CORE").map(PathBuf::from) else {
        eprintln!("OMNIBOY_TEST_DS_CORE is not set, skipping");
        return;
    };
    let rom = tiny_dual_screen_3d_game();
    let dir = std::env::temp_dir().join("omniboy-ds-3d-test");
    std::fs::create_dir_all(dir.join("saves")).unwrap();
    let file = dir.join("omniboy-test-3d.nds");
    std::fs::write(&file, &rom).unwrap();
    let mut core = Core::start(&core_path, rom, &file, &dir).unwrap();
    for _ in 0..30 {
        core.run_frame();
    }
    core.with_frame(|pixels, w, h| {
        assert_eq!((w, h), (256, 384));
        let at = |x: usize, y: usize| {
            let p = pixels[y * w + x];
            [(p >> 16) & 0xFF, (p >> 8) & 0xFF, p & 0xFF]
        };
        // The four corners of the upper screen have their colours, and
        // the middle has some of each.
        let near = |x: usize, y: usize, want: [u32; 3]| {
            let got = at(x, y);
            assert!(
                (0..3).all(|c| got[c].abs_diff(want[c]) <= 16),
                "at {x},{y}: {got:?}, not {want:?}"
            );
        };
        near(0, 0, [255, 255, 255]);
        near(255, 0, [0, 0, 255]);
        near(0, 191, [255, 0, 0]);
        near(255, 191, [0, 255, 0]);
        near(128, 96, [132, 132, 132]);
        // From one row to the next the colours change little: no band of
        // the screen is missing, shifted or drawn twice.
        for y in 1..192 {
            for x in 0..256 {
                let (above, here) = (at(x, y - 1), at(x, y));
                assert!(
                    (0..3).all(|c| above[c].abs_diff(here[c]) <= 16),
                    "a seam at {x},{y}: {above:?} above {here:?}"
                );
            }
        }
        // The lower screen has no part in it.
        assert_eq!(at(128, 288), at(0, 192));
    });
    to_the_log(&format!(
        "a dual-screen game drew in 3D with {} processor cores in this computer",
        std::thread::available_parallelism().map_or(1, |n| n.get())
    ));
}

/// A tiny home-made program for the 3D dual-screen handheld, in the
/// homebrew format ("3DSX"). It asks the console's display service for the
/// screens, fills one picture in video memory with red and one with blue,
/// shows the red one on the upper screen and the blue one on the lower,
/// then sleeps a frame at a time, for ever. Fifty-seven original
/// instructions, a table and a header.
fn tiny_3d_program() -> Vec<u8> {
    // Assembled from these lines; the comments are the source.
    let program: [u32; 103] = [
        0xEE1D_4F70, // mrc  p15, 0, r4, c13, c0, 3  this thread's own storage
        0xE284_4080, // add  r4, r4, #0x80           where messages to services go
        0xE28F_10D4, // adr  r1, port_name
        0xEF00_002D, // svc  0x2D                    connect to the service manager
        0xE1A0_5001, // mov  r5, r1
        0xE59F_0168, // ldr  r0, =0x00010002         message: register with it
        0xE584_0000, // str  r0, [r4]
        0xE3A0_0020, // mov  r0, #0x20
        0xE584_0004, // str  r0, [r4, #4]
        0xE1A0_0005, // mov  r0, r5
        0xEF00_0032, // svc  0x32                    send
        0xE59F_0154, // ldr  r0, =0x00050100         message: ask for a service by name
        0xE584_0000, // str  r0, [r4]
        0xE28F_10B0, // adr  r1, display_name
        0xE591_0000, // ldr  r0, [r1]
        0xE584_0004, // str  r0, [r4, #4]
        0xE591_0004, // ldr  r0, [r1, #4]
        0xE584_0008, // str  r0, [r4, #8]
        0xE3A0_0008, // mov  r0, #8                  the name's length
        0xE584_000C, // str  r0, [r4, #12]
        0xE3A0_0000, // mov  r0, #0
        0xE584_0010, // str  r0, [r4, #16]
        0xE1A0_0005, // mov  r0, r5
        0xEF00_0032, // svc  0x32
        0xE594_600C, // ldr  r6, [r4, #12]           the display service
        0xE59F_0120, // ldr  r0, =0x00160042         message: ask for the screens
        0xE584_0000, // str  r0, [r4]
        0xE3A0_0000, // mov  r0, #0
        0xE584_0004, // str  r0, [r4, #4]
        0xE584_0008, // str  r0, [r4, #8]
        0xE59F_0110, // ldr  r0, =0xFFFF8001         "this program"
        0xE584_000C, // str  r0, [r4, #12]
        0xE1A0_0006, // mov  r0, r6
        0xEF00_0032, // svc  0x32
        0xE28F_7064, // adr  r7, table               eighteen registers to write
        0xE3A0_8012, // mov  r8, #18
        0xE597_1000, // next: ldr r1, [r7]           which register
        0xE287_2004, // add  r2, r7, #4              where its new value is
        0xEB00_0006, // bl   write_register
        0xE287_7008, // add  r7, r7, #8
        0xE258_8001, // subs r8, r8, #1
        0x1AFF_FFF9, // bne  next
        0xE59F_00E4, // idle: ldr r0, =16000000      nanoseconds to sleep
        0xE3A0_1000, // mov  r1, #0
        0xEF00_000A, // svc  0x0A                    sleep
        0xEAFF_FFFB, // b    idle
        0xE59F_00D8, // write_register: ldr r0, =0x00010082   message: write a register
        0xE584_0000, // str  r0, [r4]
        0xE584_1004, // str  r1, [r4, #4]
        0xE3A0_0004, // mov  r0, #4                  four bytes
        0xE584_0008, // str  r0, [r4, #8]
        0xE59F_00B0, // ldr  r0, =0x00010002         "four bytes follow, at:"
        0xE584_000C, // str  r0, [r4, #12]
        0xE584_2010, // str  r2, [r4, #16]
        0xE1A0_0006, // mov  r0, r6
        0xEF00_0032, // svc  0x32
        0xE12F_FF1E, // bx   lr
        0x3A76_7273, // port_name: "srv:"
        0x0000_0000,
        0x3A70_7367, // display_name: "gsp::Gpu"
        0x7570_473A,
        0x0040_0010, // table: fill video memory from its start...
        0x0300_0000,
        0x0040_0014, // ...to 240 x 400 pixels later...
        0x0300_5DC0,
        0x0040_0018, // ...with red...
        0x0000_F800,
        0x0040_001C, // ...now
        0x0000_0001,
        0x0040_0020, // and after that, from here...
        0x0300_6000,
        0x0040_0024, // ...to 240 x 320 pixels later...
        0x0300_AB00,
        0x0040_0028, // ...with blue...
        0x0000_001F,
        0x0040_002C, // ...now
        0x0000_0001,
        0x0040_045C, // upper screen: 240 x 400, lying on its side
        0x0190_00F0,
        0x0040_0468, // its picture is at the start of video memory
        0x1800_0000,
        0x0040_0470, // 16 bits a pixel
        0x0000_0002,
        0x0040_0478, // show the first picture
        0x0000_0000,
        0x0040_0490, // 480 bytes a line
        0x0000_01E0,
        0x0040_055C, // lower screen: 240 x 320
        0x0140_00F0,
        0x0040_0568, // its picture is the second one
        0x1803_0000,
        0x0040_0570, // 16 bits a pixel
        0x0000_0002,
        0x0040_0578, // show the first picture
        0x0000_0000,
        0x0040_0590, // 480 bytes a line
        0x0000_01E0,
        0x0001_0002, // the values loaded with "ldr =" above
        0x0005_0100,
        0x0016_0042,
        0xFFFF_8001,
        0x00F4_2400,
        0x0001_0082,
    ];
    let mut file = Vec::new();
    file.extend_from_slice(b"3DSX");
    file.extend_from_slice(&0x20u16.to_le_bytes()); // header length
    file.extend_from_slice(&8u16.to_le_bytes()); // length of a relocation header
    for v in [0u32, 0, 4 * program.len() as u32, 4, 4, 0] {
        // version, flags, then the lengths of code, constants, data, and
        // of the data that starts out empty
        file.extend_from_slice(&v.to_le_bytes());
    }
    file.extend_from_slice(&[0u8; 24]); // nothing to relocate, three times
    for w in program {
        file.extend_from_slice(&w.to_le_bytes());
    }
    file.extend_from_slice(&[0u8; 8]); // constants and data
    file
}

/// Needs an Azahar libretro core: point OMNIBOY_TEST_3DS_CORE at one. No
/// graphics card is lent here, so the core draws by itself.
#[test]
fn a_program_for_the_3d_handheld_runs() {
    use omniboy::library::{self, Platform};

    let _turn = ONE_CORE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(core_path) = std::env::var_os("OMNIBOY_TEST_3DS_CORE").map(PathBuf::from) else {
        eprintln!("OMNIBOY_TEST_3DS_CORE is not set, skipping");
        return;
    };
    let dir = std::env::temp_dir().join("omniboy-3ds-test");
    std::fs::create_dir_all(dir.join("saves")).unwrap();
    let file = dir.join("omniboy-test.3dsx");
    std::fs::write(&file, tiny_3d_program()).unwrap();
    let head = library::read_game(&file).unwrap();
    let info = library::identify(&head, Some(&file));
    assert_eq!(info.platform, Platform::DualScreen3D);
    assert!(!info.locked);

    let mut core = Core::start(&core_path, head, &file, &dir).unwrap();
    assert!(!core.uses_gl());
    for _ in 0..30 {
        core.run_frame();
    }
    core.with_frame(|pixels, w, h| {
        assert_eq!((w, h), (400, 480), "two screens, one above the other");
        assert_eq!(pixels.len(), w * h);
        // The right way up and the colours in order: the upper screen
        // red, the narrower lower one blue.
        let at = |x: usize, y: usize| pixels[y * w + x] & 0xFFFFFF;
        assert_eq!(at(0, 0), 0xFF0000, "top left");
        assert_eq!(at(399, 239), 0xFF0000);
        assert_eq!(at(200, 240), 0x0000FF);
        assert_eq!(at(200, 479), 0x0000FF);
        assert_ne!(at(0, 479), 0x0000FF, "beside the lower screen");
    });
    assert!(core.fps > 59.0 && core.fps < 60.5, "{} fps", core.fps);
    core.set_touch(Some((0.5, 0.75)));
    core.set_buttons(1 << omniboy::retro::pad::X);
    core.set_stick(1 << omniboy::retro::pad::UP | 1 << omniboy::retro::pad::LEFT);
    for _ in 0..5 {
        core.run_frame();
    }
    // A controller's stick pushed part of the way.
    core.set_stick_at(0.3, -0.6);
    for _ in 0..5 {
        core.run_frame();
    }
}

/// Teaching a program for the 3D handheld, whose memory the core does not
/// show: the six moments are staged by painting the video memory the test
/// program shows on the upper screen, and the PC is learned from the
/// picture alone. Needs OMNIBOY_TEST_3DS_CORE.
#[test]
fn a_program_for_the_3d_handheld_is_taught_by_its_picture() {
    use omniboy::library;
    use omniboy::picture::Grid;
    use omniboy::teach::{self, Eyes, Lesson};

    let _turn = ONE_CORE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(core_path) = std::env::var_os("OMNIBOY_TEST_3DS_CORE").map(PathBuf::from) else {
        eprintln!("OMNIBOY_TEST_3DS_CORE is not set, skipping");
        return;
    };
    let dir = std::env::temp_dir().join("omniboy-3ds-teach");
    std::fs::create_dir_all(dir.join("saves")).unwrap();
    let file = dir.join("omniboy-teach.3dsx");
    std::fs::write(&file, tiny_3d_program()).unwrap();
    let head = library::read_game(&file).unwrap();
    let info = library::identify(&head, Some(&file));
    let mut core = Core::start(&core_path, head, &file, &dir).unwrap();
    for _ in 0..30 {
        core.run_frame();
    }

    // The upper screen's picture lies on its side in video memory: 400
    // lines of 240 pixels, each line one column of the screen from its
    // bottom to its top, two bytes a pixel.
    let fill = |core: &mut Core, x: (u32, u32), y: (u32, u32), colour: u16| {
        for col in x.0..x.1 {
            for row in y.0..y.1 {
                let at = 0x1F00_0000 + col * 480 + (239 - row) * 2;
                assert!(core.write(at, colour as u8));
                core.write(at + 1, (colour >> 8) as u8);
            }
        }
    };
    const RED: u16 = 0xF800;
    const GREEN: u16 = 0x07E0;
    const YELLOW: u16 = 0xFFE0;
    const GREY: u16 = 0x8410;
    const WHITE: u16 = 0xFFFF;
    #[derive(Clone, Copy, PartialEq)]
    enum Box {
        None,
        Message,
        Menu,
    }
    // The room is bands of colour that scroll with the player. Outside is
    // plain green. A message is a white box along the bottom of the upper
    // screen, the game's menu a grey box on its right.
    let draw = |core: &mut Core, room: bool, place: u32, shown: Box| {
        for band in 0..10 {
            let colour = match (room, (band + place) % 3) {
                (false, _) => GREEN,
                (true, 0) => RED,
                (true, 1) => YELLOW,
                (true, _) => GREY,
            };
            fill(core, (band * 40, band * 40 + 40), (0, 240), colour);
        }
        match shown {
            Box::None => {}
            Box::Message => fill(core, (0, 400), (176, 240), WHITE),
            Box::Menu => fill(core, (280, 400), (0, 160), 0x4208),
        }
    };
    let moments = [
        (true, 1, Box::None),    // at the PC, off
        (true, 1, Box::Message), // PC on
        (true, 5, Box::None),    // a few steps away
        (true, 5, Box::Menu),    // the game's menu
        (false, 0, Box::None),   // outside
        (true, 1, Box::Message), // PC on again
    ];
    let mut lesson = Lesson::new(&info.platform);
    for (room, place, shown) in moments {
        draw(&mut core, room, place, shown);
        core.run_frame();
        core.run_frame();
        lesson.press(&Eyes {
            read: &|a, n| core.read_range(a, n),
            look: &|| core.with_frame(Grid::of),
        });
        loop {
            core.run_frame();
            let taken = lesson.frame(&Eyes {
                read: &|a, n| core.read_range(a, n),
                look: &|| core.with_frame(Grid::of),
            });
            if taken {
                break;
            }
        }
    }
    let learned = lesson.learned().expect("the picture tells the PC apart");
    assert!(learned.conditions.is_empty(), "no memory to learn from");
    let picture = learned.picture.as_ref().expect("a picture was learned");
    assert_eq!((picture.width, picture.height), (400, 480));
    assert!(
        picture.message.iter().all(|s| (22..30).contains(&s[1])),
        "the message is at the bottom of the upper screen: {:?}",
        picture.message
    );
    assert!(
        picture.room.iter().all(|s| s[1] < 22),
        "the room is above the message, and the lower screen never changed"
    );
    assert!(picture.room.len() > 20);

    let text = teach::profile_text(&info, &learned);
    let profile = Profile::parse(&text).unwrap();
    assert_eq!(profile.platform, "3ds");
    let on = |core: &Core| {
        profile.pc_on.holds(&|a| core.read(a))
            || core.with_frame(|f, w, h| profile.pc_on.seen(f, w, h))
    };
    let mut watcher = Watcher::new(profile.pc_on.settle);
    let mut fired = 0;
    let mut show = |core: &mut Core, room: bool, place: u32, shown: Box| {
        draw(core, room, place, shown);
        for _ in 0..30 {
            core.run_frame();
            if watcher.update(on(core)) {
                fired += 1;
            }
        }
        on(core)
    };
    // It is on right now, which counts as the first time.
    assert!(show(&mut core, true, 1, Box::Message), "PC on in the room");
    assert!(!show(&mut core, true, 1, Box::None), "PC off");
    assert!(!show(&mut core, true, 5, Box::Menu), "the game's menu");
    assert!(
        !show(&mut core, false, 0, Box::Message),
        "the same message outside"
    );
    assert!(
        !show(&mut core, true, 2, Box::Message),
        "the message elsewhere in the room"
    );
    assert!(show(&mut core, true, 1, Box::Message), "PC on again");
    assert_eq!(fired, 2, "once each time the PC was switched on");
}

/// The whole program, from outside: `omniboy --try` starts the test game
/// with nobody at the controls and reports on it, without touching the
/// saves. Needs OMNIBOY_TEST_CORE.
#[test]
fn the_program_tries_a_game_and_reports() {
    use std::process::Command;

    let _turn = ONE_CORE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(core_path) = std::env::var_os("OMNIBOY_TEST_CORE").map(PathBuf::from) else {
        eprintln!("OMNIBOY_TEST_CORE is not set, skipping");
        return;
    };
    // A copy of the program in a folder of its own, as when unpacked.
    let built = PathBuf::from(env!("CARGO_BIN_EXE_omniboy"));
    let dir = std::env::temp_dir().join(format!("omniboy-try-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("games")).unwrap();
    let program = dir.join(built.file_name().unwrap());
    std::fs::copy(&built, &program).unwrap();
    std::fs::write(dir.join("games/tiny.gb"), tiny_game()).unwrap();
    std::fs::write(dir.join("games/tiny.sav"), [0x55; 8192]).unwrap();
    std::fs::write(dir.join("games/letter.txt"), "not a game").unwrap();

    let out = Command::new(&program)
        .arg("--try")
        .arg(dir.join("games"))
        .arg("--core")
        .arg(&core_path)
        .args(["--frames", "120"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{text}\n{said}");
    assert!(text.contains("== tiny.gb =="), "{text}");
    assert!(
        text.contains("system:   Game Boy or Game Boy Color"),
        "{text}"
    );
    assert!(text.contains("ran:      120 of 120 frames"), "{text}");
    assert!(text.contains("result:   starts and runs"), "{text}");
    assert!(text.contains("1 of 1 started and ran."), "{text}");

    // The report is kept beside the program's data, and the trial kept
    // away from the saves and from the save beside the game.
    let kept = std::fs::read_to_string(dir.join("omniboy-data/try-report.txt")).unwrap();
    assert_eq!(kept, text);
    assert_eq!(
        std::fs::read_dir(dir.join("omniboy-data/saves"))
            .unwrap()
            .count(),
        0
    );
    assert_eq!(
        std::fs::read(dir.join("games/tiny.sav")).unwrap(),
        [0x55; 8192]
    );

    // A file that is no game makes the trial fail, and says so.
    std::fs::write(dir.join("games/broken.gb"), "not a game either").unwrap();
    let out = Command::new(&program)
        .arg("--try")
        .arg(dir.join("games"))
        .arg("--core")
        .arg(&core_path)
        .args(["--frames", "30"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(!out.status.success(), "{text}");
    assert!(text.contains("1 of 2 started and ran."), "{text}");

    // The dual-screen core prints a good deal of its own while it starts.
    // The report holds the lines about the game and nothing else; what the
    // core said goes beside it.
    if let Some(ds_core) = std::env::var_os("OMNIBOY_TEST_DS_CORE") {
        let game = dir.join("Shapes.nds");
        std::fs::write(&game, tiny_dual_screen_3d_game()).unwrap();
        let out = Command::new(&program)
            .arg("--try")
            .arg(&game)
            .arg("--core")
            .arg(&ds_core)
            .args(["--frames", "60"])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{text}\n{said}");
        let about_the_game: Vec<&str> = text
            .lines()
            .skip_while(|line| *line != "== Shapes.nds ==")
            .skip(1)
            .take_while(|line| !line.is_empty())
            .collect();
        let whats: Vec<&str> = about_the_game
            .iter()
            .map(|line| line.split(':').next().unwrap_or_default())
            .collect();
        assert_eq!(
            whats,
            [
                "system", "title", "PC", "core", "drawing", "ran", "picture", "sound", "memory",
                "result"
            ],
            "{text}"
        );
        to_the_log(&format!(
            "a dual-screen 3D test program in a trial: {}; its core said {} lines beside the report",
            about_the_game
                .iter()
                .find(|line| line.starts_with("ran:"))
                .unwrap_or(&""),
            said.lines().count()
        ));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Writes a zip that holds one file.
fn zip_of(path: &Path, name: &str, data: &[u8]) {
    use std::io::Write;
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    zip.start_file(name, zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(data).unwrap();
    zip.finish().unwrap();
}

/// A game kept in a zip is played out of it, by the program itself. The
/// core of the small handhelds takes the game from memory, the dual-screen
/// core reads a file, so that one gets an unpacked copy. Needs
/// OMNIBOY_TEST_CORE, and OMNIBOY_TEST_DS_CORE for the second half.
#[test]
fn a_game_is_played_out_of_a_zip() {
    use std::process::Command;

    let _turn = ONE_CORE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(core_path) = std::env::var_os("OMNIBOY_TEST_CORE").map(PathBuf::from) else {
        eprintln!("OMNIBOY_TEST_CORE is not set, skipping");
        return;
    };
    let built = PathBuf::from(env!("CARGO_BIN_EXE_omniboy"));
    let dir = std::env::temp_dir().join(format!("omniboy-zip-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("games")).unwrap();
    let program = dir.join(built.file_name().unwrap());
    std::fs::copy(&built, &program).unwrap();
    let try_it = |game: &Path, core: &Path| {
        let out = Command::new(&program)
            .arg("--try")
            .arg(game)
            .arg("--core")
            .arg(core)
            .args(["--frames", "60"])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        (out.status.success(), format!("{text}\n{said}"))
    };

    let packed = dir.join("games/Packed.zip");
    zip_of(&packed, "folder/tiny.gb", &tiny_game());
    let before = std::fs::read(&packed).unwrap();
    let (fine, text) = try_it(&packed, &core_path);
    assert!(fine, "{text}");
    assert!(text.contains("== Packed.zip =="), "{text}");
    assert!(
        text.contains("system:   Game Boy or Game Boy Color"),
        "{text}"
    );
    assert!(text.contains("result:   starts and runs"), "{text}");
    assert!(
        !dir.join("omniboy-data/try/unpacked").exists(),
        "this core needs no unpacked copy"
    );

    // In a folder of games the zip is one of them, and a zip with no game
    // in it is not.
    zip_of(&dir.join("games/Letters.zip"), "letter.txt", b"not a game");
    let (fine, text) = try_it(&dir.join("games"), &core_path);
    assert!(fine, "{text}");
    assert!(text.contains("1 of 1 started and ran."), "{text}");

    // A zip that cannot be played says why, in words.
    let both = dir.join("Both.zip");
    {
        use std::io::Write;
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&both).unwrap());
        for name in ["one.gb", "two.gb"] {
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(&tiny_game()).unwrap();
        }
        zip.finish().unwrap();
    }
    let (fine, text) = try_it(&both, &core_path);
    assert!(!fine, "{text}");
    assert!(text.contains("That zip holds 2 games"), "{text}");

    if let Some(ds_core) = std::env::var_os("OMNIBOY_TEST_DS_CORE").map(PathBuf::from) {
        let dual = dir.join("games/Dual.zip");
        zip_of(&dual, "inner name.nds", &tiny_dual_screen_game());
        let (fine, text) = try_it(&dual, &ds_core);
        assert!(fine, "{text}");
        assert!(text.contains("== Dual.zip =="), "{text}");
        assert!(text.contains("system:   dual-screen handheld"), "{text}");
        assert!(text.contains("result:   starts and runs"), "{text}");
        // The copy is called what the zip is called, in a folder of its
        // own, so the save this core keeps is named after the zip.
        let homes: Vec<PathBuf> = std::fs::read_dir(dir.join("omniboy-data/try/unpacked"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        assert_eq!(homes.len(), 1, "{homes:?}");
        assert_eq!(
            std::fs::read(homes[0].join("Dual.nds")).unwrap(),
            tiny_dual_screen_game()
        );
        // A second start uses the copy that is there.
        let (fine, text) = try_it(&dual, &ds_core);
        assert!(fine, "{text}");
        assert_eq!(
            std::fs::read_dir(dir.join("omniboy-data/try/unpacked"))
                .unwrap()
                .count(),
            1
        );
    } else {
        eprintln!("OMNIBOY_TEST_DS_CORE is not set, skipping the dual-screen half");
    }

    // The zips are only ever read.
    assert_eq!(std::fs::read(&packed).unwrap(), before);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A save that sits beside a dual-screen game reaches the core. That core
/// keeps its saves by itself and looks for one while it loads the game, so
/// Omniboy has to bring the player's save in before that, and as a copy.
/// Needs OMNIBOY_TEST_DS_CORE.
#[test]
fn a_save_beside_a_dual_screen_game_reaches_its_core() {
    use std::process::Command;

    let _turn = ONE_CORE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(core_path) = std::env::var_os("OMNIBOY_TEST_DS_CORE").map(PathBuf::from) else {
        eprintln!("OMNIBOY_TEST_DS_CORE is not set, skipping");
        return;
    };
    let built = PathBuf::from(env!("CARGO_BIN_EXE_omniboy"));
    let dir = std::env::temp_dir().join(format!("omniboy-ds-save-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("games")).unwrap();
    let program = dir.join(built.file_name().unwrap());
    std::fs::copy(&built, &program).unwrap();
    let try_it = |game: &Path| {
        let out = Command::new(&program)
            .arg("--try")
            .arg(game)
            .arg("--core")
            .arg(&core_path)
            .args(["--frames", "30"])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{text}\n{said}");
    };
    // A save as a cartridge reader or another emulator leaves it: the
    // plain contents of a 512 KB save chip.
    let plain: Vec<u8> = (0..512 * 1024u32).map(|n| (n % 251) as u8).collect();
    let saves = dir.join("omniboy-data/try/saves");

    // Beside a plain game file.
    std::fs::write(dir.join("games/Plain.nds"), tiny_dual_screen_game()).unwrap();
    std::fs::write(dir.join("games/Plain.sav"), &plain).unwrap();
    try_it(&dir.join("games/Plain.nds"));
    let kept = std::fs::read(saves.join("Plain.dsv")).expect("the core's own save file");
    assert!(kept.len() >= plain.len(), "{} bytes", kept.len());
    assert!(kept[..plain.len()] == plain[..], "the save's contents");

    // Beside a zip, and in the core's own kind of file.
    zip_of(
        &dir.join("games/Packed.zip"),
        "another name.nds",
        &tiny_dual_screen_game(),
    );
    std::fs::write(dir.join("games/Packed.dsv"), &kept).unwrap();
    try_it(&dir.join("games/Packed.zip"));
    let again = std::fs::read(saves.join("Packed.dsv")).expect("the save beside the zip");
    assert!(again[..plain.len()] == plain[..]);

    // The player's own files are as they were.
    assert!(std::fs::read(dir.join("games/Plain.sav")).unwrap() == plain);
    assert!(std::fs::read(dir.join("games/Packed.dsv")).unwrap() == kept);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Games, and Omniboy itself, may sit in folders named in any language:
/// a player called José, a folder of games named in Japanese. The cores
/// are handed such names too, in UTF-8, for the game and for where saves
/// go. On Windows a core has to turn them into the system's Unicode
/// itself, or have the system read them as UTF-8; this shows that each
/// packaged core finds its game and keeps its save under such a name.
#[test]
fn games_in_folders_named_in_any_language_start() {
    use std::process::Command;

    let _turn = ONE_CORE.lock().unwrap_or_else(|e| e.into_inner());
    let cores = [
        ("OMNIBOY_TEST_CORE", "Pokémon Größe.gb", tiny_game()),
        (
            "OMNIBOY_TEST_DS_CORE",
            "Pokémon Größe.nds",
            tiny_dual_screen_game(),
        ),
        (
            "OMNIBOY_TEST_3DS_CORE",
            "Pokémon Größe.3dsx",
            tiny_3d_program(),
        ),
    ];
    let built = PathBuf::from(env!("CARGO_BIN_EXE_omniboy"));
    let dir = std::env::temp_dir()
        .join(format!("omniboy-letters-test-{}", std::process::id()))
        .join("Jeux de José 日本");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("games")).unwrap();
    let program = dir.join(built.file_name().unwrap());
    std::fs::copy(&built, &program).unwrap();
    // A save as a cartridge reader leaves it, beside each game.
    let plain: Vec<u8> = (0..512 * 1024u32).map(|n| (n % 251) as u8).collect();
    for (env, name, game) in cores {
        let Some(core_path) = std::env::var_os(env).map(PathBuf::from) else {
            eprintln!("{env} is not set, skipping {name}");
            continue;
        };
        let file = dir.join("games").join(name);
        std::fs::write(&file, game).unwrap();
        std::fs::write(file.with_extension("sav"), &plain).unwrap();
        let out = Command::new(&program)
            .arg("--try")
            .arg(&file)
            .arg("--core")
            .arg(&core_path)
            .args(["--frames", "30"])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        // Into the build log, where it shows how each system ran it.
        to_the_log(&format!("{name} tried through the program:\n{text}"));
        assert!(out.status.success(), "{name}\n{text}\n{said}");
        // On a slow machine "but too slowly" follows, which is no matter
        // here.
        assert!(text.contains("result:   starts and runs"), "{name}\n{text}");
        if name.ends_with(".nds") {
            // The core for these games keeps the save itself, under the
            // game's name, in a folder whose name it was handed.
            let kept = std::fs::read(dir.join("omniboy-data/try/saves/Pokémon Größe.dsv"))
                .expect("the core's own save file");
            assert!(kept[..plain.len()] == plain[..], "the save's contents");
        }
    }
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

/// Writes to the build log. What a test prints the usual way is kept back
/// unless the test fails; this is for what is worth seeing when it
/// passes, such as how a machine nobody sits at ran a game.
fn to_the_log(words: &str) {
    use std::io::Write;
    let _ = writeln!(std::io::stderr(), "{words}");
}

/// Omniboy itself, with its window, playing a game: the whole of it, as a
/// player starts it, on every system that has a screen to open a window
/// on. `--frames` has it play by itself and close, so nobody needs to
/// press anything: the window opens, the core runs the game in it, sound
/// is asked for, the save is written and Omniboy ends well. A program
/// that is still running after four minutes is stopped, and that is a
/// failure.
#[test]
fn the_program_plays_in_its_window_and_closes_by_itself() {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    let _turn = ONE_CORE.lock().unwrap_or_else(|e| e.into_inner());
    let screen = ["DISPLAY", "WAYLAND_DISPLAY"]
        .iter()
        .any(|name| std::env::var_os(name).is_some());
    if cfg!(target_os = "linux") && !screen {
        eprintln!("there is no screen to open a window on, skipping");
        return;
    }
    let games = [
        ("OMNIBOY_TEST_CORE", "Clock.gb", tiny_clock_game()),
        ("OMNIBOY_TEST_DS_CORE", "Dual.nds", tiny_dual_screen_game()),
        ("OMNIBOY_TEST_3DS_CORE", "Deep.3dsx", tiny_3d_program()),
    ];
    let built = PathBuf::from(env!("CARGO_BIN_EXE_omniboy"));
    let dir = std::env::temp_dir().join(format!("omniboy-window-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("games")).unwrap();
    let program = dir.join(built.file_name().unwrap());
    std::fs::copy(&built, &program).unwrap();
    // Plays a game for 90 frames and returns what Omniboy said.
    let play = |core_path: &Path, name: &str| {
        let file = dir.join("games").join(name);
        let said = dir.join("said.txt");
        let mut child = Command::new(&program)
            .arg("--windowed")
            .arg("--core")
            .arg(core_path)
            .arg(&file)
            .args(["--frames", "90"])
            .stdout(Stdio::null())
            .stderr(std::fs::File::create(&said).unwrap())
            .spawn()
            .unwrap();
        let begun = Instant::now();
        let ended = loop {
            match child.try_wait().unwrap() {
                Some(status) => break Some(status),
                None if begun.elapsed() > Duration::from_secs(240) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                None => std::thread::sleep(Duration::from_millis(100)),
            }
        };
        let said = std::fs::read_to_string(&said).unwrap_or_default();
        to_the_log(&format!(
            "{name} played in the window for {:.1} s, ended {ended:?}, and said:\n{said}",
            begun.elapsed().as_secs_f64()
        ));
        let ended = ended.unwrap_or_else(|| panic!("{name}: Omniboy did not close by itself"));
        assert!(ended.success(), "{name}: {ended:?}\n{said}");
        assert!(said.contains("played 90 frames as asked"), "{name}\n{said}");
        said
    };
    for (env, name, game) in games {
        let Some(core_path) = std::env::var_os(env).map(PathBuf::from) else {
            eprintln!("{env} is not set, skipping {name}");
            continue;
        };
        std::fs::write(dir.join("games").join(name), game).unwrap();
        play(&core_path, name);
    }
    if let Some(core_path) = std::env::var_os("OMNIBOY_TEST_CORE").map(PathBuf::from) {
        // The game with a clock was saved as Omniboy closed, and is the
        // game to start with next time.
        let saves = dir.join("omniboy-data/saves");
        let save = std::fs::read(saves.join("Clock.sav")).expect("the save");
        assert_eq!(save.len(), 0x8000 + 48, "save memory plus the clock");
        let settings = std::fs::read_to_string(dir.join("omniboy-data/config.toml")).unwrap();
        assert!(settings.contains("Clock.gb"), "{settings}");
        // Left in good order, no game is held against the next start.
        assert!(!dir.join("omniboy-data/starting.txt").exists());
        // It had no save when it was first started, so none was set
        // aside. Started again, the save it now has is kept as it stands
        // before the game goes on with it.
        let earlier = saves.join(omniboy::earlier::FOLDER);
        assert!(!earlier.exists(), "nothing to keep the first time");
        let said = play(&core_path, "Clock.gb");
        assert!(said.contains("kept the save as it was"), "{said}");
        let kept: Vec<PathBuf> = std::fs::read_dir(&earlier)
            .expect("the folder of earlier saves")
            .map(|entry| entry.unwrap().path())
            .collect();
        assert_eq!(kept.len(), 1, "{kept:?}");
        let name = kept[0].file_name().unwrap().to_string_lossy().into_owned();
        // Named after the game and the day: "Clock 2026-12-12.sav".
        assert!(
            name.starts_with("Clock 20") && name.ends_with(".sav"),
            "{name}"
        );
        assert_eq!(name.len(), "Clock 2026-12-12.sav".len(), "{name}");
        assert!(
            std::fs::read(&kept[0]).unwrap() == save,
            "the save of the first run"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The menu, the list of earlier saves and the game list, gone through on
/// a real screen with nobody at the controls: `--keys` has Omniboy press
/// the keys itself while `--frames` plays the game. The volume is turned
/// down and kept, the game is started again from the save of an earlier
/// day while the save of now is set aside, another game is picked from
/// the list, and a dual-screen game's screens are put side by side.
///
/// Needs a screen, and OMNIBOY_TEST_CORE. The dual-screen part needs
/// OMNIBOY_TEST_DS_CORE as well.
#[test]
fn the_program_goes_through_its_menu_by_itself() {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    let _turn = ONE_CORE.lock().unwrap_or_else(|e| e.into_inner());
    let screen = ["DISPLAY", "WAYLAND_DISPLAY"]
        .iter()
        .any(|name| std::env::var_os(name).is_some());
    if cfg!(target_os = "linux") && !screen {
        eprintln!("there is no screen to open a window on, skipping");
        return;
    }
    let Some(core_path) = std::env::var_os("OMNIBOY_TEST_CORE").map(PathBuf::from) else {
        eprintln!("OMNIBOY_TEST_CORE is not set, skipping");
        return;
    };
    let built = PathBuf::from(env!("CARGO_BIN_EXE_omniboy"));
    let dir = std::env::temp_dir().join(format!("omniboy-keys-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("games")).unwrap();
    let program = dir.join(built.file_name().unwrap());
    std::fs::copy(&built, &program).unwrap();
    // Two games on the shelf. The one played counts its starts in the
    // first byte of its save and leaves the rest as it found it.
    std::fs::write(dir.join("games/Saver.gb"), tiny_saving_game()).unwrap();
    std::fs::write(dir.join("games/Other.gb"), tiny_clock_game()).unwrap();
    // Plays a game for so many frames, pressing the keys meanwhile, and
    // returns what Omniboy said.
    let play_with = |core: &Path, game: &str, frames: &str, keys: &str| {
        let said = dir.join("said.txt");
        let mut child = Command::new(&program)
            .arg("--windowed")
            .arg("--core")
            .arg(core)
            .arg(dir.join("games").join(game))
            .args(["--frames", frames, "--keys", keys])
            .stdout(Stdio::null())
            .stderr(std::fs::File::create(&said).unwrap())
            .spawn()
            .unwrap();
        let begun = Instant::now();
        let ended = loop {
            match child.try_wait().unwrap() {
                Some(status) => break Some(status),
                None if begun.elapsed() > Duration::from_secs(240) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                None => std::thread::sleep(Duration::from_millis(100)),
            }
        };
        let said = std::fs::read_to_string(&said).unwrap_or_default();
        to_the_log(&format!(
            "with the keys {keys} Omniboy ran for {:.1} s, ended {ended:?}, and said:\n{said}",
            begun.elapsed().as_secs_f64()
        ));
        let ended = ended.unwrap_or_else(|| panic!("{keys}: Omniboy did not close by itself"));
        assert!(ended.success(), "{keys}: {ended:?}\n{said}");
        assert!(
            said.contains(&format!("played {frames} frames as asked")),
            "{keys}\n{said}"
        );
        said
    };
    let play = |frames: &str, keys: &str| play_with(&core_path, "Saver.gb", frames, keys);
    let data = dir.join("omniboy-data");
    let settings = || std::fs::read_to_string(data.join("config.toml")).unwrap();

    // The volume. The menu of a game Omniboy knows no PC in, with no
    // earlier saves: Back to game, Change game, Teach the PC, Volume.
    // Three steps down from the loudest, and back to the game.
    // (An Omniboy built without sound has no such entry, and the keys
    // do nothing there.)
    let sounds = cfg!(feature = "audio");
    play("200", "Escape,Down,Down,Down,Left,Left,Left,Backspace");
    assert_eq!(settings().contains("volume = 7"), sounds, "{}", settings());

    // An earlier save. The game has a save from that first run. It is
    // marked as today's, and a copy marked otherwise is put among the
    // earlier saves under a day long past.
    let save_file = data.join("saves/Saver.sav");
    let save = std::fs::read(&save_file).expect("the save of the first run");
    assert_eq!(save.len(), 0x2000, "8 KB of save memory");
    let earlier = data.join("saves").join(omniboy::earlier::FOLDER);
    std::fs::create_dir_all(&earlier).unwrap();
    std::fs::write(&save_file, vec![0x11u8; 0x2000]).unwrap();
    std::fs::write(earlier.join("Saver 2026-01-02.sav"), vec![0x22u8; 0x2000]).unwrap();
    // Now the menu has Earlier saves after Teach the PC. Its list has
    // today's save first (set aside as the game started) and then the
    // old day: one down, Enter to pick it, Enter to say yes.
    let said = play("300", "Escape,Down,Down,Down,Enter,Down,Enter,Enter");
    assert!(said.contains("kept the save as it was"), "{said}");
    assert!(said.contains("went back to the save kept as"), "{said}");
    // The game went on from the old day's save: started once more from
    // it, it has counted one up from 0x22.
    let now = std::fs::read(&save_file).unwrap();
    assert_eq!(now[0], 0x23, "{said}");
    assert!(now[1..].iter().all(|&b| b == 0x22), "{said}");
    // The save that was left behind is set aside: today's, which the
    // game had counted one up in.
    let before = std::fs::read(earlier.join("Saver before going back.sav"))
        .expect("the save from before going back");
    assert_eq!(before[0], 0x12, "{said}");
    assert!(before[1..].iter().all(|&b| b == 0x11));
    // And so is the one the game was started with today.
    let kept = std::fs::read_dir(&earlier).unwrap().count();
    assert_eq!(kept, 3, "the old day, today, and before going back");
    assert_eq!(settings().contains("volume = 7"), sounds, "{}", settings());

    // Another game. Change game is the second entry; the list goes by
    // the alphabet with the game played last picked, so the other one
    // is the one above it.
    let said = play("200", "Escape,Down,Enter,Up,Enter");
    let last = settings()
        .lines()
        .find(|line| line.starts_with("game = "))
        .map(str::to_string)
        .unwrap_or_default();
    assert!(last.contains("Other.gb"), "{last}\n{said}");
    assert!(data.join("saves/Other.sav").is_file(), "{said}");
    // Left in good order each time.
    assert!(!data.join("starting.txt").exists());

    // The two screens of a dual-screen game. Its menu has Screens after
    // the volume. Chosen once, the screens are side by side: a picture
    // eight wide for every three tall, where it was two for every three.
    if let Some(ds_core) = std::env::var_os("OMNIBOY_TEST_DS_CORE").map(PathBuf::from) {
        std::fs::write(dir.join("games/Dual.nds"), tiny_dual_screen_game()).unwrap();
        let keys = if sounds {
            "Escape,Down,Down,Down,Down,Enter,Backspace"
        } else {
            "Escape,Down,Down,Down,Enter,Backspace"
        };
        // The picture's width and height in the window, from what
        // Omniboy says as the screens are laid out anew.
        let drawn = |said: &str, how: &str| -> (u32, u32) {
            let line = said
                .lines()
                .find(|line| line.contains(how))
                .unwrap_or_else(|| panic!("nothing about {how}:\n{said}"));
            let mut numbers = line
                .split(|ch: char| !ch.is_ascii_digit())
                .filter_map(|word| word.parse::<u32>().ok());
            (numbers.next().unwrap(), numbers.next().unwrap())
        };
        let said = play_with(&ds_core, "Dual.nds", "200", keys);
        let (w, h) = drawn(&said, "drawn side by side");
        assert!(w > 0 && w * 3 == h * 8, "{w} x {h}\n{said}");
        assert!(settings().contains("side_by_side = true"), "{}", settings());
        // It is kept: the game starts that way the next time, and the
        // same keys put the screens back one above the other.
        let said = play_with(&ds_core, "Dual.nds", "200", keys);
        let (w, h) = drawn(&said, "drawn one above the other");
        assert!(w > 0 && w * 3 == h * 2, "{w} x {h}\n{said}");
        assert!(
            settings().contains("side_by_side = false"),
            "{}",
            settings()
        );
    } else {
        eprintln!("OMNIBOY_TEST_DS_CORE is not set, skipping the two screens");
    }

    // Keys that leave Omniboy outside the game, where the run cannot
    // come to its end, are given up after ten seconds, as a failure.
    let stuck = Command::new(&program)
        .arg("--windowed")
        .arg("--core")
        .arg(&core_path)
        .arg(dir.join("games/Saver.gb"))
        .args(["--frames", "100000", "--keys", "Escape"])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&stuck.stderr);
    assert!(!stuck.status.success(), "{said}");
    assert!(said.contains("left Omniboy outside the game"), "{said}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A game whose save cannot be written is not left without a word. The
/// program presses the keys itself: Change game is held back once with
/// the reason, chosen again it leaves, and the save that was on the drive
/// before is still there, whole. Once the trouble is gone the game goes
/// on from that save and writes its next one.
///
/// Needs a screen, and OMNIBOY_TEST_CORE.
#[test]
fn a_game_that_cannot_be_saved_is_left_only_when_chosen_twice() {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    let _turn = ONE_CORE.lock().unwrap_or_else(|e| e.into_inner());
    let screen = ["DISPLAY", "WAYLAND_DISPLAY"]
        .iter()
        .any(|name| std::env::var_os(name).is_some());
    if cfg!(target_os = "linux") && !screen {
        eprintln!("there is no screen to open a window on, skipping");
        return;
    }
    let Some(core_path) = std::env::var_os("OMNIBOY_TEST_CORE").map(PathBuf::from) else {
        eprintln!("OMNIBOY_TEST_CORE is not set, skipping");
        return;
    };
    let built = PathBuf::from(env!("CARGO_BIN_EXE_omniboy"));
    let dir = std::env::temp_dir().join(format!("omniboy-unsaved-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("games")).unwrap();
    let program = dir.join(built.file_name().unwrap());
    std::fs::copy(&built, &program).unwrap();
    // The game counts its starts in the first byte of its save.
    std::fs::write(dir.join("games/Saver.gb"), tiny_saving_game()).unwrap();
    // Plays the game for so many frames, pressing the keys meanwhile.
    // Returns whether Omniboy ended well, and what it said.
    let play = |frames: &str, keys: &str| {
        let said = dir.join("said.txt");
        let mut run = Command::new(&program);
        run.arg("--windowed")
            .arg("--core")
            .arg(&core_path)
            .arg(dir.join("games/Saver.gb"))
            .args(["--frames", frames]);
        if !keys.is_empty() {
            run.args(["--keys", keys]);
        }
        let mut child = run
            .stdout(Stdio::null())
            .stderr(std::fs::File::create(&said).unwrap())
            .spawn()
            .unwrap();
        let begun = Instant::now();
        let ended = loop {
            match child.try_wait().unwrap() {
                Some(status) => break Some(status),
                None if begun.elapsed() > Duration::from_secs(240) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                None => std::thread::sleep(Duration::from_millis(100)),
            }
        };
        let said = std::fs::read_to_string(&said).unwrap_or_default();
        to_the_log(&format!(
            "with the keys [{keys}] Omniboy ran for {:.1} s, ended {ended:?}, and said:\n{said}",
            begun.elapsed().as_secs_f64()
        ));
        let ended = ended.unwrap_or_else(|| panic!("[{keys}]: Omniboy did not close by itself"));
        (ended.success(), said)
    };
    let saves = dir.join("omniboy-data/saves");
    let save_file = saves.join("Saver.sav");
    let save = || std::fs::read(&save_file).expect("the game's save");

    // A first run in good order: the game's first save. (Memory that
    // was never written is all ones, and the game has counted one up.)
    let (well, said) = play("120", "");
    assert!(well, "{said}");
    let first = save();
    assert_eq!(first.len(), 0x2000, "8 KB of save memory");
    assert_eq!(first[0], 0, "{said}");
    assert!(!said.contains("cannot be written"), "{said}");

    // Now the save cannot be written: where Omniboy writes the new one
    // before it takes the old one's place, there is a folder. (The saves
    // folder itself still takes a file, so nothing is wrong at the
    // start.) Change game is the menu's second entry. Chosen, the menu
    // stays; chosen again, the list of games comes, where Enter starts
    // the same game again, to play out the frames.
    let in_the_way = saves.join("Saver.sav.tmp");
    std::fs::create_dir(&in_the_way).unwrap();
    let (well, said) = play("400", "Escape,Down,Enter,Enter,Enter");
    let told = said.matches("the game's save cannot be written").count();
    // Said when the save was first refused and once more for the game
    // started again, not at every try.
    assert!((1..=2).contains(&told), "{said}");
    assert_eq!(
        said.matches("the game is not left yet: Not saved: ")
            .count(),
        1,
        "{said}"
    );
    assert!(
        said.contains("Choose it again to leave without saving."),
        "{said}"
    );
    assert_eq!(
        said.matches("the game is left without its save").count(),
        1,
        "{said}"
    );
    // The run says at its end that the save is not on the drive, and
    // ends as a failure: a script that plays a game hears of it too.
    assert!(
        said.contains("played 400 frames as asked, closing (the save could not be written)"),
        "{said}"
    );
    assert!(!well, "{said}");
    // The save of the first run is as it was, all of it.
    assert!(save() == first, "{said}");

    // The trouble is gone: the game goes on from the save that was
    // kept, and its next save is written.
    std::fs::remove_dir(&in_the_way).unwrap();
    let (well, said) = play("120", "");
    assert!(well, "{said}");
    assert!(!said.contains("cannot be written"), "{said}");
    let next = save();
    assert_eq!(next[0], 1, "{said}");
    assert!(next[1..] == first[1..], "{said}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// When a game's screen says "saved", the player may switch the computer
/// off: the save has to be on the drive about then, not up to ten seconds
/// later. And where the system can ask a program to end (the account is
/// signed out, the computer shut down, `kill`), Omniboy saves and leaves
/// in good order where it used to be ended on the spot.
///
/// Needs a screen, and OMNIBOY_TEST_CORE.
#[test]
fn a_save_reaches_the_drive_soon_and_the_system_can_end_omniboy() {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    let _turn = ONE_CORE.lock().unwrap_or_else(|e| e.into_inner());
    let screen = ["DISPLAY", "WAYLAND_DISPLAY"]
        .iter()
        .any(|name| std::env::var_os(name).is_some());
    if cfg!(target_os = "linux") && !screen {
        eprintln!("there is no screen to open a window on, skipping");
        return;
    }
    let Some(core_path) = std::env::var_os("OMNIBOY_TEST_CORE").map(PathBuf::from) else {
        eprintln!("OMNIBOY_TEST_CORE is not set, skipping");
        return;
    };
    let built = PathBuf::from(env!("CARGO_BIN_EXE_omniboy"));
    let dir = std::env::temp_dir().join(format!("omniboy-soon-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("games")).unwrap();
    let program = dir.join(built.file_name().unwrap());
    std::fs::copy(&built, &program).unwrap();
    let game = dir.join("games/Clock.gb");
    std::fs::write(&game, tiny_clock_game()).unwrap();
    let said = dir.join("said.txt");
    let start = |frames: &str| {
        Command::new(&program)
            .arg("--windowed")
            .arg("--core")
            .arg(&core_path)
            .arg(&game)
            .args(["--frames", frames])
            .stdout(Stdio::null())
            .stderr(std::fs::File::create(&said).unwrap())
            .spawn()
            .unwrap()
    };

    // The game has no save yet, so the memory it starts with is new to
    // the drive. It plays for 400 frames, well under the ten seconds
    // after which a save is written whatever happens.
    let save = dir.join("omniboy-data/saves/Clock.sav");
    let mut child = start("400");
    let begun = Instant::now();
    let mut on_drive = None;
    let ended = loop {
        if on_drive.is_none() && save.is_file() {
            on_drive = Some(begun.elapsed());
        }
        match child.try_wait().unwrap() {
            Some(status) => break status,
            None if begun.elapsed() > Duration::from_secs(240) => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("Omniboy did not close by itself");
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    let closed = begun.elapsed();
    let words = std::fs::read_to_string(&said).unwrap_or_default();
    assert!(ended.success(), "{ended:?}\n{words}");
    let on_drive = on_drive.expect("the save was on the drive while the game was played");
    to_the_log(&format!(
        "the save was on the drive {:.1} s after the start, and Omniboy closed after {:.1} s",
        on_drive.as_secs_f64(),
        closed.as_secs_f64()
    ));
    assert!(
        closed - on_drive > Duration::from_secs(3),
        "the save was written {on_drive:?} after the start, only as Omniboy closed ({closed:?})"
    );

    // Asked to end by the system in the middle of a game.
    #[cfg(unix)]
    {
        let starting = dir.join("omniboy-data/starting.txt");
        let mut child = start("100000");
        let begun = Instant::now();
        while !starting.exists() && begun.elapsed() < Duration::from_secs(120) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(starting.exists(), "the game was never started");
        std::thread::sleep(Duration::from_secs(1));
        assert_eq!(
            unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGTERM) },
            0
        );
        let asked = Instant::now();
        let ended = loop {
            match child.try_wait().unwrap() {
                Some(status) => break status,
                None if asked.elapsed() > Duration::from_secs(60) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    panic!("Omniboy did not end when the system asked it to");
                }
                None => std::thread::sleep(Duration::from_millis(20)),
            }
        };
        let words = std::fs::read_to_string(&said).unwrap_or_default();
        to_the_log(&format!(
            "asked to end by the system, Omniboy ended {ended:?} after {:.2} s and said:\n{words}",
            asked.elapsed().as_secs_f64()
        ));
        assert!(ended.success(), "{ended:?}\n{words}");
        assert!(words.contains("the system asked Omniboy to end"), "{words}");
        assert!(!starting.exists(), "left in good order");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The core for the 3D handheld draws with a graphics card that Omniboy
/// lends it: a hidden window, a picture to draw into, and reading that
/// picture back. This runs the whole of it through the program itself.
///
/// It needs a system that can draw with OpenGL 4.3, which a build machine
/// has only where a stand-in is set up. So it runs where OMNIBOY_TEST_GL
/// is set (and OMNIBOY_TEST_3DS_CORE names the core). When
/// OMNIBOY_TEST_GL names a folder, the files in it are put beside the
/// program first: on Windows that is how a stand-in graphics driver is
/// given to one program alone.
#[test]
fn the_3d_core_draws_with_a_lent_graphics_card() {
    use std::process::Command;

    let _turn = ONE_CORE.lock().unwrap_or_else(|e| e.into_inner());
    let (Some(core_path), Some(gl)) = (
        std::env::var_os("OMNIBOY_TEST_3DS_CORE").map(PathBuf::from),
        std::env::var_os("OMNIBOY_TEST_GL").map(PathBuf::from),
    ) else {
        eprintln!("OMNIBOY_TEST_3DS_CORE and OMNIBOY_TEST_GL are not both set, skipping");
        return;
    };
    let built = PathBuf::from(env!("CARGO_BIN_EXE_omniboy"));
    let dir = std::env::temp_dir().join(format!("omniboy-gl-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("games")).unwrap();
    let program = dir.join(built.file_name().unwrap());
    std::fs::copy(&built, &program).unwrap();
    if gl.is_dir() {
        for entry in std::fs::read_dir(&gl).unwrap() {
            let file = entry.unwrap().path();
            if file.is_file() {
                std::fs::copy(&file, dir.join(file.file_name().unwrap())).unwrap();
            }
        }
    }
    let game = dir.join("games/test.3dsx");
    std::fs::write(&game, tiny_3d_program()).unwrap();

    let out = Command::new(&program)
        .arg("--try")
        .arg(&game)
        .arg("--core")
        .arg(&core_path)
        .args(["--frames", "60"])
        // The handheld's own size, whatever screen the machine has.
        .env("OMNIBOY_3DS_SCALE", "1")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    let said = String::from_utf8_lossy(&out.stderr);
    let log = std::fs::read_to_string(dir.join("omniboy-data/omniboy.log")).unwrap_or_default();
    let all = format!("{text}\n{said}\n{log}");
    // A build step looks for the report's "drawing:" line here, to know
    // that this test was not skipped.
    to_the_log(&format!(
        "the core for the 3D handheld with a lent graphics card:\n{all}"
    ));
    assert!(out.status.success(), "{all}");
    assert!(text.contains("system:   3D dual-screen handheld"), "{all}");
    assert!(
        text.contains("drawing:  with the graphics card"),
        "the core did not draw with the lent graphics card:\n{all}"
    );
    assert!(text.contains("ran:      60 of 60 frames"), "{all}");
    // Both screens came back the right size, and not as one flat colour:
    // the test program paints the upper screen and the lower one.
    assert!(text.contains("picture:  400 x 480, 3 colours"), "{all}");
    assert!(text.contains("result:   starts and runs"), "{all}");

    // Finer drawing goes through the same lent picture, twice the size.
    let out = Command::new(&program)
        .arg("--try")
        .arg(&game)
        .arg("--core")
        .arg(&core_path)
        .args(["--frames", "30"])
        .env("OMNIBOY_3DS_SCALE", "2")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    let said = String::from_utf8_lossy(&out.stderr);
    to_the_log(&format!("and drawn twice as fine:\n{text}\n{said}"));
    assert!(out.status.success(), "{text}\n{said}");
    assert!(
        text.contains("picture:  800 x 960 (2 times the handheld's own size), 3 colours"),
        "{text}\n{said}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// An emulator core that plays twenty frames of nothing and then writes
/// to memory that is not its own, as source for `rustc`. Built with
/// `--cfg hangs` it never comes back from its twenty-first frame instead.
const A_CORE_THAT_FALLS_OVER: &str = r#"
use std::ffi::c_void;
use std::os::raw::{c_char, c_uint};
use std::sync::atomic::{AtomicU32, Ordering};

#[repr(C)]
pub struct SystemInfo {
    library_name: *const c_char,
    library_version: *const c_char,
    valid_extensions: *const c_char,
    need_fullpath: bool,
    block_extract: bool,
}

#[repr(C)]
pub struct AvInfo {
    base_width: c_uint,
    base_height: c_uint,
    max_width: c_uint,
    max_height: c_uint,
    aspect_ratio: f32,
    fps: f64,
    sample_rate: f64,
}

static FRAMES: AtomicU32 = AtomicU32::new(0);

#[no_mangle]
pub extern "C" fn retro_api_version() -> c_uint {
    1
}
#[no_mangle]
pub extern "C" fn retro_set_environment(_: *const c_void) {}
#[no_mangle]
pub extern "C" fn retro_set_video_refresh(_: *const c_void) {}
#[no_mangle]
pub extern "C" fn retro_set_audio_sample(_: *const c_void) {}
#[no_mangle]
pub extern "C" fn retro_set_audio_sample_batch(_: *const c_void) {}
#[no_mangle]
pub extern "C" fn retro_set_input_poll(_: *const c_void) {}
#[no_mangle]
pub extern "C" fn retro_set_input_state(_: *const c_void) {}
#[no_mangle]
pub extern "C" fn retro_init() {}
#[no_mangle]
pub extern "C" fn retro_deinit() {}
#[no_mangle]
pub unsafe extern "C" fn retro_get_system_info(info: *mut SystemInfo) {
    (*info).library_name = b"Falls over\0".as_ptr().cast();
    (*info).library_version = b"1\0".as_ptr().cast();
    (*info).valid_extensions = b"gb\0".as_ptr().cast();
    (*info).need_fullpath = false;
    (*info).block_extract = false;
}
#[no_mangle]
pub unsafe extern "C" fn retro_get_system_av_info(info: *mut AvInfo) {
    *info = AvInfo {
        base_width: 160,
        base_height: 144,
        max_width: 160,
        max_height: 144,
        aspect_ratio: 0.0,
        fps: 60.0,
        sample_rate: 44100.0,
    };
}
#[no_mangle]
pub extern "C" fn retro_load_game(_: *const c_void) -> bool {
    true
}
#[no_mangle]
pub extern "C" fn retro_unload_game() {}
#[no_mangle]
pub unsafe extern "C" fn retro_run() {
    if FRAMES.fetch_add(1, Ordering::SeqCst) == 20 {
        #[cfg(hangs)]
        loop {
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
        #[cfg(not(hangs))]
        std::ptr::write_volatile(16 as *mut u32, 1);
    }
}
#[no_mangle]
pub extern "C" fn retro_get_memory_data(_: c_uint) -> *mut c_void {
    std::ptr::null_mut()
}
#[no_mangle]
pub extern "C" fn retro_get_memory_size(_: c_uint) -> usize {
    0
}
"#;

/// Builds the core above into `dir` with the compiler that built this
/// test, so it runs on every system and no core has to be named.
fn a_core_built_here(dir: &Path, name: &str, hangs: bool) -> PathBuf {
    use std::process::Command;

    let source = dir.join("falls_over.rs");
    std::fs::write(&source, A_CORE_THAT_FALLS_OVER).unwrap();
    let core = dir.join(format!("{name}.{}", std::env::consts::DLL_EXTENSION));
    // The compiler is beside the cargo that runs this test.
    let beside =
        Path::new(env!("CARGO")).with_file_name(format!("rustc{}", std::env::consts::EXE_SUFFIX));
    let rustc = if beside.exists() {
        beside
    } else {
        PathBuf::from("rustc")
    };
    let mut command = Command::new(&rustc);
    command
        .args(["--edition", "2021", "--crate-type", "cdylib", "-C"])
        .args(["panic=abort", "-A", "warnings"]);
    if hangs {
        command.args(["--cfg", "hangs"]);
    }
    let made = command
        .arg("-o")
        .arg(&core)
        .arg(&source)
        .current_dir(dir)
        .output()
        .unwrap_or_else(|e| panic!("could not run {}: {e}", rustc.display()));
    assert!(
        made.status.success(),
        "the test core was not built:\n{}",
        String::from_utf8_lossy(&made.stderr)
    );
    core
}

/// An emulator core is machine code from elsewhere, and the cores for the
/// newer handhelds have never run a real game under Omniboy. When one
/// falls over, the system ends Omniboy on the spot. Omniboy has to have
/// said, by then, that it was a fault and whose, with the game and the
/// core by name. And a trial of a folder of games has to go on with the
/// next game: it is how a player finds out which of their games work.
#[test]
fn a_core_that_falls_over_is_named_and_the_trial_goes_on() {
    use std::process::Command;

    let _turn = ONE_CORE.lock().unwrap_or_else(|e| e.into_inner());
    let built = PathBuf::from(env!("CARGO_BIN_EXE_omniboy"));
    let dir = std::env::temp_dir().join(format!("omniboy-crash-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("games")).unwrap();
    let program = dir.join(built.file_name().unwrap());
    std::fs::copy(&built, &program).unwrap();
    let core = a_core_built_here(&dir, "falls_over_libretro", false);
    let core_name = core.file_name().unwrap().to_string_lossy().into_owned();
    for name in ["First.gb", "Second.gb"] {
        std::fs::write(dir.join("games").join(name), tiny_game()).unwrap();
    }

    // A trial of the folder: both games are tried, each in a program of
    // its own, and the report says what stopped each.
    let out = Command::new(&program)
        .arg("--try")
        .arg(dir.join("games"))
        .arg("--core")
        .arg(&core)
        .output()
        .unwrap();
    let report = String::from_utf8_lossy(&out.stdout).into_owned();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    to_the_log(&format!(
        "a core that falls over, tried: Omniboy ended with {:?} and reported:\n{report}",
        out.status
    ));
    assert_eq!(out.status.code(), Some(1), "{report}\n{said}");
    assert!(report.contains("0 of 2 started and ran."), "{report}");
    let kept = std::fs::read_to_string(dir.join("omniboy-data/try-report.txt")).unwrap();
    assert_eq!(kept, report, "the report is kept as it was printed");
    for game in ["First.gb", "Second.gb"] {
        let about = report
            .split(&format!("== {game} ==\n"))
            .nth(1)
            .unwrap_or_else(|| panic!("{game} is not in the report:\n{report}"))
            .split("\n\n")
            .next()
            .unwrap();
        // What was found out before the core fell over is there.
        assert!(about.contains("system:   Game Boy"), "{about}");
        let result = about
            .lines()
            .find(|line| line.starts_with("result:"))
            .unwrap_or_else(|| panic!("{game} has no result:\n{about}"));
        assert!(
            result.contains("stops Omniboy: Omniboy was stopped by a fault in"),
            "{result}"
        );
        assert!(
            result.contains(&format!(
                "while {game} was played with the core {core_name}"
            )),
            "{result}"
        );
        assert!(
            result.contains("it used memory that is not its own"),
            "{result}"
        );
        assert!(
            !result.contains("could not save"),
            "a trial has no save to speak of: {result}"
        );
        // Windows can tell which file the fault is in.
        if cfg!(windows) {
            assert!(
                result.contains(&format!("a fault in {core_name}: ")),
                "{result}"
            );
            assert!(result.contains("and is a fault of that core"), "{result}");
        }
    }
    // The words were also printed where they always are.
    assert!(said.contains("Omniboy was stopped by a fault in"), "{said}");

    // A core that hangs is given up after a while, and said to have hung.
    let hangs = a_core_built_here(&dir, "hangs_libretro", true);
    let out = Command::new(&program)
        .arg("--try")
        .arg(dir.join("games/First.gb"))
        .arg("--core")
        .arg(&hangs)
        .env("OMNIBOY_TRY_PATIENCE", "3")
        .output()
        .unwrap();
    let report = String::from_utf8_lossy(&out.stdout).into_owned();
    to_the_log(&format!(
        "a core that hangs, tried: Omniboy ended with {:?} and reported:\n{report}",
        out.status
    ));
    assert_eq!(out.status.code(), Some(1), "{report}");
    assert!(
        report.contains("result:   did not finish in 3 s and was stopped"),
        "{report}"
    );
    assert!(report.contains("0 of 1 started and ran."), "{report}");

    // Played, not tried: the words are in the log, which is all there is
    // to read once Omniboy is gone. This needs a screen for the window.
    let screen = ["DISPLAY", "WAYLAND_DISPLAY"]
        .iter()
        .any(|name| std::env::var_os(name).is_some());
    if cfg!(target_os = "linux") && !screen {
        eprintln!("there is no screen to open a window on, skipping the played game");
    } else {
        let out = Command::new(&program)
            .arg("--windowed")
            .arg("--core")
            .arg(&core)
            .arg(dir.join("games/First.gb"))
            .args(["--frames", "300"])
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        let log = std::fs::read_to_string(dir.join("omniboy-data/omniboy.log")).unwrap_or_default();
        to_the_log(&format!(
            "a core that falls over, played: Omniboy ended with {:?} and its log holds:\n{log}",
            out.status
        ));
        assert!(!out.status.success(), "{:?}\n{said}", out.status);
        let played = format!("It happened while First.gb was played with the core {core_name}");
        for (place, words) in [("the terminal", &said), ("the log", &log)] {
            assert!(
                words.contains("Omniboy was stopped by a fault in"),
                "{place}:\n{words}"
            );
            assert!(words.contains(&played), "{place}:\n{words}");
        }

        // Started again with no game named, Omniboy would play the game
        // it played last. That game ended it, so this time it shows the
        // list and says why, where it would have fallen over again: the
        // player gets past a game that does not work, also in an account
        // that starts in the game.
        let out = Command::new(&program)
            .arg("--windowed")
            .arg("--core")
            .arg(&core)
            .args(["--frames", "30"])
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        to_the_log(&format!(
            "started again after the fall: Omniboy ended with {:?} and said:\n{said}",
            out.status
        ));
        assert_eq!(out.status.code(), Some(1), "{said}");
        assert!(
            said.contains("First.gb did not get going last time, so it was not started"),
            "{said}"
        );
        assert!(!said.contains("Omniboy was stopped by a fault"), "{said}");
        // Asked for by name, the game is tried again all the same.
        let out = Command::new(&program)
            .arg("--windowed")
            .arg("--core")
            .arg(&core)
            .arg(dir.join("games/First.gb"))
            .args(["--frames", "300"])
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(said.contains("Omniboy was stopped by a fault in"), "{said}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The same fall as a player meets it on Windows: Omniboy was started by
/// a double-click and has nowhere to print, so the words are in a box on
/// the screen. The test reads the box and presses OK, and the system ends
/// Omniboy the way it ends a program that crashed.
#[test]
#[cfg(windows)]
fn double_clicked_a_core_that_falls_over_is_told_in_a_box() {
    use std::ffi::OsStr;
    use std::time::Duration;

    let _turn = ONE_CORE.lock().unwrap_or_else(|e| e.into_inner());
    let built = PathBuf::from(env!("CARGO_BIN_EXE_omniboy"));
    let dir = std::env::temp_dir().join(format!("omniboy-crash-box-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("games")).unwrap();
    let program = dir.join(built.file_name().unwrap());
    std::fs::copy(&built, &program).unwrap();
    let core = a_core_built_here(&dir, "falls_over_libretro", false);
    let game = dir.join("games").join("First.gb");
    std::fs::write(&game, tiny_game()).unwrap();

    let started = on_windows::double_click(
        &program,
        &[
            OsStr::new("--windowed"),
            OsStr::new("--core"),
            core.as_os_str(),
            game.as_os_str(),
        ],
    );
    let (the_box, words) = started
        .its_box(Duration::from_secs(120))
        .expect("a box on the screen");
    to_the_log(&format!("the box Omniboy showed:\n{words}"));
    assert!(
        words.contains("Omniboy was stopped by a fault in falls_over_libretro.dll"),
        "{words}"
    );
    assert!(
        words.contains("while First.gb was played with the core falls_over_libretro.dll"),
        "{words}"
    );
    assert!(words.contains("omniboy-data/omniboy.log"), "{words}");
    assert_eq!(
        started.ended(Duration::ZERO),
        None,
        "it waits for the player"
    );
    assert!(started.press(the_box, "OK"), "the box has an OK button");
    // An access violation, as the system counts it.
    assert_eq!(started.ended(Duration::from_secs(30)), Some(0xC000_0005));
    let log = std::fs::read_to_string(dir.join("omniboy-data/omniboy.log")).unwrap_or_default();
    assert!(log.contains("Omniboy was stopped by a fault in"), "{log}");
    drop(started);
    let _ = std::fs::remove_dir_all(&dir);
}
