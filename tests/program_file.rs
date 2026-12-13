//! What the built program file itself must carry, and what it says when
//! it cannot start.

mod on_windows;

/// On Windows the program file shows Omniboy's icon in file lists. The
/// build script puts it there without any tool but the linker, so this
/// looks for it in the finished file: the smallest size, exactly as the
/// icon is drawn.
#[test]
#[cfg(all(windows, target_env = "msvc"))]
fn the_program_file_carries_omniboys_icon() {
    let program = std::fs::read(env!("CARGO_BIN_EXE_omniboy")).unwrap();
    let file = omniboy::icon::ico();
    // The icon file lists its four sizes in 6 + 4 x 16 bytes; the first
    // image follows, and its length is 8 bytes into its line of the list.
    let length = u32::from_le_bytes(file[14..18].try_into().unwrap()) as usize;
    let small = &file[70..70 + length];
    let found = program
        .windows(small.len())
        .any(|part| part[..8] == small[..8] && part == small);
    assert!(found, "the icon is not in the program file");
    // With the icon travels the manifest that makes Windows read the file
    // names cores are handed as UTF-8.
    let manifest = omniboy::icon::MANIFEST.as_bytes();
    assert!(
        program.windows(manifest.len()).any(|part| part == manifest),
        "the manifest is not in the program file"
    );
}

/// Everywhere, the icon the window shows is a square the system accepts:
/// four bytes for every pixel.
#[test]
fn the_window_icon_is_a_whole_square() {
    for times in [1, 2, 4] {
        let side = omniboy::icon::SIDE * times;
        assert_eq!(omniboy::icon::rgba(times).len(), side * side * 4);
    }
}

/// The tests that start the program take turns. Starting a program is a
/// fork: started while another test is still writing its copy of the
/// program, the fork holds that copy open for writing for a moment, and
/// the system then refuses to run the copy ("text file busy").
static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// A copy of the built program in a folder of its own, named as the
/// caller says, so that it looks for its folders there.
fn program_in(folder: &std::path::Path) -> std::path::PathBuf {
    let built = std::path::PathBuf::from(env!("CARGO_BIN_EXE_omniboy"));
    std::fs::create_dir_all(folder).unwrap();
    let program = folder.join(built.file_name().unwrap());
    std::fs::copy(&built, &program).unwrap();
    program
}

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("omniboy-start-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// An Omniboy that cannot start says why and ends with a failure, where
/// it used to say it to nobody on Windows.
#[test]
fn an_option_omniboy_does_not_know_is_said() {
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_omniboy"))
        .arg("--no-such-option")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(said.contains("unknown option --no-such-option"), "{said}");
}

/// Double-clicked inside the zip it came in, the program is unpacked alone
/// into a folder named after the zip. It says to unpack the whole zip, and
/// leaves no data folder behind in that passing place.
#[test]
fn a_program_started_inside_its_zip_says_to_unpack_it() {
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let dir = scratch("zip");
    let folder = dir.join("Temp1_omniboy-windows.zip").join("omniboy");
    let program = program_in(&folder);
    let out = std::process::Command::new(&program)
        .args(["--try", "games"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(said.contains("inside the zip file"), "{said}");
    assert!(said.contains("Unpack the whole zip first"), "{said}");
    assert!(!folder.join("omniboy-data").exists());
    assert!(!folder.join("games").exists());
    std::fs::remove_dir_all(&dir).ok();
}

/// The same, as it really happens: double-clicked, Omniboy has nowhere
/// to print, and says it in a box on the screen. The test reads the box
/// and presses OK, and Omniboy ends.
#[test]
#[cfg(windows)]
fn double_clicked_inside_its_zip_omniboy_says_so_in_a_box() {
    use std::io::Write;
    use std::time::Duration;

    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let dir = scratch("box");
    let folder = dir.join("Temp1_omniboy-windows.zip").join("omniboy");
    let program = program_in(&folder);
    let started = on_windows::double_click(&program, &[]);
    let (the_box, words) = started
        .its_box(Duration::from_secs(60))
        .expect("a box on the screen");
    // In the build log, since nobody sits at this screen.
    let _ = writeln!(std::io::stderr(), "the box Omniboy showed:\n{words}");
    assert!(words.contains("inside the zip file"), "{words}");
    assert!(words.contains("Unpack the whole zip first"), "{words}");
    assert!(words.lines().any(|line| line == "OK"), "{words}");
    assert_eq!(
        started.ended(Duration::ZERO),
        None,
        "it waits for the player"
    );
    assert!(started.press(the_box, "OK"), "the box has an OK button");
    assert_eq!(started.ended(Duration::from_secs(30)), Some(1));
    assert!(!folder.join("omniboy-data").exists());
    std::fs::remove_dir_all(&dir).ok();
}

/// Where Omniboy cannot make its data folder it says which folder, and
/// what to do about it.
#[test]
fn a_folder_omniboy_cannot_keep_saves_in_is_said() {
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let dir = scratch("data");
    let program = program_in(&dir);
    // Something that is no folder is in the data folder's place.
    std::fs::write(dir.join("omniboy-data"), b"in the way").unwrap();
    let out = std::process::Command::new(&program)
        .args(["--try", "games"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(said.contains("could not make it in"), "{said}");
    // The folder is named, however the system spells the way to it.
    let name = dir.file_name().unwrap().to_string_lossy().into_owned();
    assert!(said.contains(&name), "{said}");
    assert!(said.contains("Move the whole Omniboy folder"), "{said}");
    std::fs::remove_dir_all(&dir).ok();
}

/// On Windows the built program asks for the file names that cores hand
/// the system to be read as UTF-8, and says in its trial report whether
/// that took. What this test program itself is given, having asked for
/// nothing, is written to the build log beside it: where the two differ,
/// the asking is what made the difference.
#[test]
#[cfg(all(windows, target_env = "msvc"))]
fn the_program_has_windows_read_file_names_as_unicode() {
    use std::io::Write;
    unsafe extern "system" {
        fn GetACP() -> u32;
    }
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let dir = scratch("names");
    let program = program_in(&dir);
    std::fs::create_dir_all(dir.join("cores")).unwrap();
    std::fs::create_dir_all(dir.join("games")).unwrap();
    let out = std::process::Command::new(&program)
        .arg("--try")
        .arg(dir.join("games"))
        .output()
        .unwrap();
    let report = String::from_utf8_lossy(&out.stdout);
    let own = unsafe { GetACP() };
    // Straight to the log: what a test prints the usual way is kept back
    // unless the test fails.
    let _ = writeln!(
        std::io::stderr(),
        "code page of a program that asks for nothing: {own}; the report of the built \
         program begins: {:?}",
        report.lines().take(2).collect::<Vec<_>>()
    );
    assert!(
        report.contains("File names reach the cores as Unicode (UTF-8)."),
        "{report}"
    );
    std::fs::remove_dir_all(&dir).ok();
}

/// Looking for a cartridge reader goes through the system's own lists of
/// what is plugged in: the registry on Windows, the device tree on macOS,
/// the system folders on Linux. On a machine with no reader the search
/// ends with words for the player and a log of where it looked, which is
/// also written to the build log here, since that is the only place the
/// search is seen on all three systems. (With a reader plugged in, this
/// copies its cartridge into the test's own folder. Nothing is ever
/// written to a cartridge.)
#[test]
#[cfg(feature = "reader")]
fn a_reader_that_is_not_there_is_looked_for_and_the_search_kept() {
    use std::io::Write;
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let dir = scratch("reader");
    let program = program_in(&dir);
    let out = std::process::Command::new(&program)
        .arg("--read-cartridge")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    let log = std::fs::read_to_string(dir.join("omniboy-data").join("reader-log.txt"))
        .expect("the log of the search");
    let _ = writeln!(
        std::io::stderr(),
        "the search for a cartridge reader on this machine:\n{log}"
    );
    assert!(log.starts_with("Omniboy "), "{log}");
    assert!(log.contains("looking for the reader"), "{log}");
    if !log.contains("At the reader on") {
        assert_eq!(out.status.code(), Some(1), "{said}");
        assert!(said.contains("GB Operator"), "{said}");
        assert!(said.contains("reader-log.txt"), "{said}");
    }
    std::fs::remove_dir_all(&dir).ok();
}
