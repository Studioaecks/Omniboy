//! Saying what went wrong.
//!
//! A program with a window of its own has nowhere to print on Windows. An
//! Omniboy that could not start did nothing at all when it was
//! double-clicked, and one that stopped by a fault of its own simply
//! vanished. What stops Omniboy is written to the log, printed where there
//! is somewhere to print, and on Windows shown in a box when there is not.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

/// Set when Omniboy is the "desktop" of this account. When it stops there
/// is nothing behind it, so the box also offers the ways out.
pub static IN_PLACE_OF_A_DESKTOP: AtomicBool = AtomicBool::new(false);

/// The log is cut back to its newest part when it has grown past this.
const LOG_MOST: u64 = 1 << 20;
/// How much of a log that has grown too long is kept.
const LOG_KEPT: u64 = 256 << 10;

/// Says what stopped Omniboy, wherever somebody will see it.
pub fn tell(words: &str) {
    super::report_line(words.to_string());
    show(words);
}

/// From now on a fault in the program itself is written to the log, and
/// said to the player when it is the one that stops Omniboy.
pub fn watch_for_faults() {
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |fault| {
        // Prints it for whoever started Omniboy from a terminal.
        usual(fault);
        super::log_line(&format!("a fault in the program: {fault}"));
        // A fault in a helper thread ends that thread only.
        if std::thread::current().name() == Some("main") {
            show(&fault_words(&fault.to_string()));
        }
    }));
}

/// What the player is told when a fault stops Omniboy.
fn fault_words(fault: &str) -> String {
    format!(
        "Omniboy stopped because of a fault in the program itself. What your game had saved \
         up to ten seconds before is kept.\n\n{fault}\n\nThis is also written in \
         omniboy-data/omniboy.log beside the program. Sending us that file helps us mend it."
    )
}

/// True when the program was started straight out of the archive it came
/// in. Double-clicking it there unpacks that one file into a folder of
/// passing files, named after the archive, with none of the folders that
/// belong beside it: no cores to play with, and saves that would be thrown
/// away with the folder.
pub fn inside_its_archive(program_dir: &Path) -> bool {
    !program_dir.join("cores").exists()
        && program_dir.components().any(|part| {
            let name = part.as_os_str().to_string_lossy().to_ascii_lowercase();
            // Windows itself, 7-Zip and WinRAR.
            name.ends_with(".zip") || name.starts_with("7zo") || name.starts_with("rar$")
        })
}

/// Cuts a log that has grown too long back to its newest lines, so that a
/// message repeated for years cannot fill the drive.
pub fn keep_short(log: &Path) {
    let _ = cut_back(log, LOG_MOST, LOG_KEPT);
}

fn cut_back(log: &Path, most: u64, kept: u64) -> std::io::Result<()> {
    let mut file = std::fs::File::open(log)?;
    let size = file.metadata()?.len();
    if size <= most {
        return Ok(());
    }
    file.seek(SeekFrom::Start(size - kept.min(size)))?;
    let mut newest = Vec::new();
    file.read_to_end(&mut newest)?;
    drop(file);
    // From the first whole line on.
    let whole = newest
        .iter()
        .position(|&byte| byte == b'\n')
        .map_or(0, |end| end + 1);
    let mut text = b"(older messages were dropped)\n".to_vec();
    text.extend_from_slice(&newest[whole..]);
    std::fs::write(log, text)
}

/// Shows the words in a box when nobody would read them otherwise: when
/// Omniboy was started by a double-click, or is the account's desktop.
#[cfg(windows)]
fn show(words: &str) {
    use super::account;
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IDNO, MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO, MessageBoxW,
    };
    let wide = |text: &str| text.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let title = wide("Omniboy");
    let alone = IN_PLACE_OF_A_DESKTOP.load(Ordering::Relaxed);
    if alone {
        // With Omniboy gone this account shows an empty screen. Both ways
        // on from here end at the sign-in screen.
        let text = wide(&format!(
            "{words}\n\nThis account starts in the game, so there is no desktop behind it.\n\n\
             Yes: sign out. Omniboy starts again at the next sign-in.\n\
             No: give this account its normal desktop back, then sign out."
        ));
        let answer = unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                text.as_ptr(),
                title.as_ptr(),
                MB_YESNO | MB_ICONERROR | MB_SETFOREGROUND | MB_TOPMOST,
            )
        };
        if answer == IDNO
            && let Err(e) = account::restore()
        {
            super::log_line(&format!("the normal desktop could not be given back: {e}"));
        }
        if let Err(e) = account::sign_out() {
            super::log_line(&format!("signing out did not work: {e}"));
        }
        return;
    }
    let printed = unsafe { GetStdHandle(STD_ERROR_HANDLE) };
    if !printed.is_null() && printed != INVALID_HANDLE_VALUE {
        // It was printed, to a terminal or into a file.
        return;
    }
    let text = wide(words);
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONERROR | MB_SETFOREGROUND | MB_TOPMOST,
        )
    };
}

/// Elsewhere a program started from the desktop still has somewhere to
/// print, and the log holds the words.
#[cfg(not(windows))]
fn show(_words: &str) {
    let _ = IN_PLACE_OF_A_DESKTOP.load(Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("omniboy-trouble-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_program_run_out_of_its_archive_is_told_from_an_unpacked_one() {
        let dir = scratch("archive");
        // The folders Windows, 7-Zip and WinRAR unpack one file into.
        for passing in [
            "Temp1_omniboy-windows.zip",
            "7zO4A1B22C7",
            "Rar$EXa5912.30744",
        ] {
            let folder = dir.join(passing).join("omniboy");
            std::fs::create_dir_all(&folder).unwrap();
            assert!(inside_its_archive(&folder), "{passing}");
            // A whole Omniboy unpacked into a folder of such a name is
            // fine where it is.
            std::fs::create_dir_all(folder.join("cores")).unwrap();
            assert!(!inside_its_archive(&folder), "{passing} with cores");
        }
        // A build folder has no cores beside the program either.
        let built = dir.join("target").join("debug");
        std::fs::create_dir_all(&built).unwrap();
        assert!(!inside_its_archive(&built));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_long_log_keeps_its_newest_whole_lines() {
        let dir = scratch("log");
        let log = dir.join("omniboy.log");
        let lines: Vec<String> = (0..100).map(|n| format!("message number {n:03}")).collect();
        std::fs::write(&log, lines.join("\n") + "\n").unwrap();
        let whole = std::fs::read_to_string(&log).unwrap();

        // Short enough: left as it is.
        cut_back(&log, 4096, 1024).unwrap();
        assert_eq!(std::fs::read_to_string(&log).unwrap(), whole);

        // Too long: the newest lines stay, none of them cut in two.
        cut_back(&log, 1000, 200).unwrap();
        let kept = std::fs::read_to_string(&log).unwrap();
        let mut kept = kept.lines();
        assert_eq!(kept.next(), Some("(older messages were dropped)"));
        let kept: Vec<&str> = kept.collect();
        assert_eq!(kept.len(), 10);
        assert_eq!(
            kept,
            lines[90..].iter().map(String::as_str).collect::<Vec<_>>()
        );

        // No log at all is nothing to do.
        keep_short(&dir.join("none.log"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_fault_is_told_with_where_it_is_written() {
        let words = fault_words("panicked at src/main.rs:1:1:\nsomething");
        assert!(words.contains("panicked at src/main.rs:1:1:\nsomething"));
        assert!(words.contains("omniboy-data/omniboy.log"));
    }
}
