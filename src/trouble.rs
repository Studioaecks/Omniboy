//! Saying what went wrong.
//!
//! A program with a window of its own has nowhere to print on Windows. An
//! Omniboy that could not start did nothing at all when it was
//! double-clicked, and one that stopped by a fault of its own simply
//! vanished. What stops Omniboy is written to the log, printed where there
//! is somewhere to print, and on Windows shown in a box when there is not.
//!
//! That goes for a fault in machine code too, which is most often an
//! emulator core's: the system ends the program on the spot, and the last
//! thing Omniboy does is say which game was played with which core.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};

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
         before is kept.\n\n{fault}\n\nThis is also written in \
         omniboy-data/omniboy.log beside the program. Sending us that file helps us mend it."
    )
}

/// What is being played, for the words about a crash. Those are put
/// together where nothing may be locked and no memory asked for, so this
/// is a finished thing behind a pointer, and an old one is never freed: a
/// few letters for every game started.
struct Now {
    /// Windows puts its words together when the fault happens.
    #[cfg(any(windows, test))]
    game: String,
    #[cfg(any(windows, test))]
    core: String,
    /// What is written on Unix, ready to be written.
    #[cfg(unix)]
    told: Told,
}

static NOW: AtomicPtr<Now> = AtomicPtr::new(std::ptr::null_mut());

/// While this is held, a crash is told as having happened in this game.
pub struct Playing(());

/// Notes which game is about to be played with which core. An emulator
/// core is machine code from elsewhere, and a fault in it ends Omniboy
/// with no chance to say goodbye: this is what is then known.
pub fn playing(game: &Path, core: &Path) -> Playing {
    let name = |path: &Path| {
        path.file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    let (game, core) = (name(game), name(core));
    let now = Now {
        #[cfg(unix)]
        told: Told::about(Some((&game, &core))),
        #[cfg(any(windows, test))]
        game,
        #[cfg(any(windows, test))]
        core,
    };
    NOW.store(Box::into_raw(Box::new(now)), Ordering::SeqCst);
    Playing(())
}

impl Drop for Playing {
    fn drop(&mut self) {
        NOW.store(std::ptr::null_mut(), Ordering::SeqCst);
    }
}

/// What is said when a fault in machine code stops Omniboy: `what` kind of
/// fault, `inside` which program file or library when that is known, and
/// which (game, core) was `playing`.
fn crash_words(what: &str, inside: Option<&str>, playing: Option<(&str, &str)>) -> String {
    let mut words = match inside {
        Some(file) => format!("Omniboy was stopped by a fault in {file}: {what}."),
        None => format!("Omniboy was stopped by a fault in machine code: {what}."),
    };
    if let Some((game, core)) = playing {
        words += &format!(" It happened while {game} was played with the core {core}");
        words += match inside {
            Some(file) if file.eq_ignore_ascii_case(core) => ", and is a fault of that core.",
            Some(_) => ".",
            None => ", and is most likely a fault of that core.",
        };
        words += " Omniboy could not save at that moment: what the game had saved before is kept.";
    }
    words
}

/// From now on a fault in machine code, Omniboy's own or an emulator
/// core's, is written to the log and said to the player before the system
/// ends the program. Until now Omniboy simply vanished.
#[cfg(windows)]
pub fn watch_for_crashes() {
    use windows_sys::Win32::System::Diagnostics::Debug::SetUnhandledExceptionFilter;
    unsafe { SetUnhandledExceptionFilter(Some(crashed)) };
}

/// The words for the fault codes that are met in practice.
#[cfg(any(windows, test))]
fn fault_named(code: u32) -> String {
    let kind = match code {
        0xC000_0005 => "it used memory that is not its own",
        0xC000_001D => "an instruction this processor does not know",
        0xC000_0094 | 0xC000_008E => "a division that cannot be done",
        0xC000_00FD => "it ran out of room for its work (stack overflow)",
        0xC000_0409 | 0xC000_0374 => "it found its own memory damaged",
        0xE06D_7363 => "an error it did not deal with (a C++ exception)",
        _ => "a fault",
    };
    format!("{kind}, code {code:08X}")
}

/// The file name of the program or library that holds an address.
#[cfg(windows)]
fn holder_of(address: *const std::ffi::c_void) -> Option<String> {
    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
        GetModuleFileNameW, GetModuleHandleExW,
    };
    let mut module = std::ptr::null_mut();
    let found = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            address.cast(),
            &mut module,
        )
    };
    if found == 0 {
        return None;
    }
    let mut name = [0u16; 1024];
    let length = unsafe { GetModuleFileNameW(module, name.as_mut_ptr(), name.len() as u32) };
    let whole = String::from_utf16_lossy(&name[..(length as usize).min(name.len())]);
    let file = whole.rsplit(['\\', '/']).next().unwrap_or_default();
    (!file.is_empty()).then(|| file.to_string())
}

/// Windows calls this when a fault is about to end the program.
#[cfg(windows)]
unsafe extern "system" fn crashed(
    info: *const windows_sys::Win32::System::Diagnostics::Debug::EXCEPTION_POINTERS,
) -> i32 {
    use windows_sys::Win32::System::Diagnostics::Debug::EXCEPTION_EXECUTE_HANDLER;
    // A second fault while the first is being told is not told.
    static TOLD: AtomicBool = AtomicBool::new(false);
    if TOLD.swap(true, Ordering::SeqCst) {
        return EXCEPTION_EXECUTE_HANDLER;
    }
    let record = unsafe { info.as_ref().and_then(|info| info.ExceptionRecord.as_ref()) };
    let (code, address) = record.map_or((0, std::ptr::null()), |record| {
        (
            record.ExceptionCode as u32,
            record.ExceptionAddress.cast_const(),
        )
    });
    let inside = holder_of(address);
    let now = unsafe { NOW.load(Ordering::SeqCst).as_ref() };
    let words = crash_words(
        &fault_named(code),
        inside.as_deref(),
        now.map(|now| (now.game.as_str(), now.core.as_str())),
    );
    super::report_line(words.clone());
    show(&format!(
        "{words}\n\nThis is also written in omniboy-data/omniboy.log beside the program. \
         Sending us that file helps us mend it."
    ));
    EXCEPTION_EXECUTE_HANDLER
}

/// What is written when a fault ends Omniboy on Unix, in two parts with
/// the kind of fault to go between them. It is written from inside the
/// fault, where only the plainest writing is allowed.
#[cfg(unix)]
struct Told {
    before: Vec<u8>,
    after: Vec<u8>,
}

#[cfg(unix)]
impl Told {
    fn about(playing: Option<(&str, &str)>) -> Told {
        let words = crash_words("\u{1}", None, playing);
        let (before, after) = words.split_once('\u{1}').unwrap_or((&words, ""));
        Told {
            before: format!("\n{before}").into_bytes(),
            after: format!("{after}\n").into_bytes(),
        }
    }
}

/// The words for a fault that happens while no game is played.
#[cfg(unix)]
static IDLE: std::sync::OnceLock<Told> = std::sync::OnceLock::new();

/// The log, opened ahead of time: a file cannot be opened from inside a
/// fault.
#[cfg(unix)]
static LOG: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

/// From now on a fault in machine code, Omniboy's own or an emulator
/// core's, is written to the terminal and the log before the system ends
/// the program.
#[cfg(unix)]
pub fn watch_for_crashes() {
    IDLE.get_or_init(|| Told::about(None));
    for signal in [
        libc::SIGSEGV,
        libc::SIGBUS,
        libc::SIGILL,
        libc::SIGFPE,
        libc::SIGABRT,
    ] {
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = crashed as extern "C" fn(libc::c_int) as usize;
            // Once only: after the words, the fault happens again and the
            // system ends the program as it would have.
            action.sa_flags = libc::SA_RESETHAND | libc::SA_ONSTACK;
            libc::sigemptyset(&mut action.sa_mask);
            libc::sigaction(signal, &action, std::ptr::null_mut());
        }
    }
}

/// Set when the system asked Omniboy to end.
static ASKED_TO_END: AtomicBool = AtomicBool::new(false);

/// From now on, when the system asks Omniboy to end (the account is
/// signed out, the computer is shut down, `kill`, Ctrl+C in a terminal),
/// Omniboy is told and can save and leave in good order, where it used
/// to be ended on the spot. Asked a second time, it is ended as before.
///
/// Call it only where `asked_to_end` is then looked at.
#[cfg(unix)]
pub fn heed_the_system() {
    for signal in [libc::SIGTERM, libc::SIGHUP, libc::SIGINT] {
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = asked as extern "C" fn(libc::c_int) as usize;
            action.sa_flags = libc::SA_RESETHAND | libc::SA_RESTART;
            libc::sigemptyset(&mut action.sa_mask);
            libc::sigaction(signal, &action, std::ptr::null_mut());
        }
    }
}

/// On Windows the system asks through the window: `heed_the_session`.
#[cfg(not(unix))]
pub fn heed_the_system() {}

/// Set when Windows asked whether the session may end.
#[cfg(windows)]
static ASKED_TO_SAVE: AtomicBool = AtomicBool::new(false);

/// The window's own procedure, which ours hands every message on to.
#[cfg(windows)]
static WINDOW_PROCEDURE: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// From now on, when Windows is about to end the session (the account
/// is signed out, the computer shut down or restarted), Omniboy is told
/// and can save. Windows says so to the program's window, twice: first
/// it asks whether the session may end, then it says that it does, and
/// once that is answered the program may be ended at any moment. The
/// window library passes neither on, so Omniboy listens in front of it.
///
/// What is heard has to be acted on before the answer is given. The one
/// door from here into the game is the window's request to close, which
/// the window library hands to Omniboy at once: it is sent, and Omniboy
/// then finds out here what was really asked (`asked_to_save`,
/// `asked_to_end`).
///
/// # Safety
/// `window` must be a window of this thread, and this must be called
/// once.
#[cfg(windows)]
pub unsafe fn heed_the_session(window: windows_sys::Win32::Foundation::HWND) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GWLP_WNDPROC, SetWindowLongPtrW};
    let ours = session_ending
        as unsafe extern "system" fn(
            windows_sys::Win32::Foundation::HWND,
            u32,
            windows_sys::Win32::Foundation::WPARAM,
            windows_sys::Win32::Foundation::LPARAM,
        ) -> windows_sys::Win32::Foundation::LRESULT;
    let theirs = unsafe { SetWindowLongPtrW(window, GWLP_WNDPROC, ours as usize as isize) };
    WINDOW_PROCEDURE.store(theirs, Ordering::SeqCst);
}

#[cfg(windows)]
unsafe extern "system" fn session_ending(
    window: windows_sys::Win32::Foundation::HWND,
    message: u32,
    w: windows_sys::Win32::Foundation::WPARAM,
    l: windows_sys::Win32::Foundation::LPARAM,
) -> windows_sys::Win32::Foundation::LRESULT {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallWindowProcW, SendMessageW, WM_CLOSE, WM_ENDSESSION, WM_QUERYENDSESSION, WNDPROC,
    };
    let asked = match message {
        WM_QUERYENDSESSION => Some(&ASKED_TO_SAVE),
        // Told with a zero that the session goes on after all.
        WM_ENDSESSION if w != 0 => Some(&ASKED_TO_END),
        _ => None,
    };
    if let Some(asked) = asked {
        asked.store(true, Ordering::SeqCst);
        unsafe { SendMessageW(window, WM_CLOSE, 0, 0) };
    }
    let theirs: WNDPROC = unsafe { std::mem::transmute(WINDOW_PROCEDURE.load(Ordering::SeqCst)) };
    unsafe { CallWindowProcW(theirs, window, message, w, l) }
}

/// True once, after Windows has asked whether the session may end: the
/// moment to save, since the session may then end at any time.
pub fn asked_to_save() -> bool {
    #[cfg(windows)]
    return ASKED_TO_SAVE.swap(false, Ordering::SeqCst);
    #[cfg(not(windows))]
    false
}

#[cfg(unix)]
extern "C" fn asked(_: libc::c_int) {
    ASKED_TO_END.store(true, Ordering::SeqCst);
}

/// True once the system has asked Omniboy to end.
pub fn asked_to_end() -> bool {
    ASKED_TO_END.load(Ordering::SeqCst)
}

/// Unix calls this in the middle of the fault. Nothing may be locked or
/// allotted here, so everything is ready and only written out.
#[cfg(unix)]
extern "C" fn crashed(signal: libc::c_int) {
    // A core that mends some faults by itself (one that translates the
    // game's code does) has put its own listener in front of this one and
    // passes on what it cannot mend, again and again. Whoever listens by
    // now: the next time this fault ends the program.
    unsafe { libc::signal(signal, libc::SIG_DFL) };
    static TOLD: AtomicBool = AtomicBool::new(false);
    if TOLD.swap(true, Ordering::SeqCst) {
        return;
    }
    let what: &[u8] = match signal {
        libc::SIGSEGV | libc::SIGBUS => b"it used memory that is not its own",
        libc::SIGILL => b"an instruction this processor does not know",
        libc::SIGFPE => b"a division that cannot be done",
        libc::SIGABRT => b"it gave up by itself (abort)",
        _ => b"a fault",
    };
    let now = unsafe { NOW.load(Ordering::SeqCst).as_ref() };
    let Some(told) = now.map(|now| &now.told).or_else(|| IDLE.get()) else {
        return;
    };
    for to in [2, LOG.load(Ordering::SeqCst)] {
        if to < 0 {
            continue;
        }
        for part in [told.before.as_slice(), what, told.after.as_slice()] {
            unsafe { libc::write(to, part.as_ptr().cast(), part.len()) };
        }
    }
}

/// Tells the crash watcher where the log is, once Omniboy knows.
pub fn crashes_are_logged_in(log: &Path) {
    #[cfg(unix)]
    if let Ok(file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
    {
        use std::os::fd::IntoRawFd;
        LOG.store(file.into_raw_fd(), Ordering::SeqCst);
    }
    // On Windows the log is opened when it is needed.
    #[cfg(not(unix))]
    let _ = log;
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
    fn a_crash_is_told_with_what_was_played_and_whose_fault_it_is() {
        // Windows knows which file the fault is in.
        let in_core = crash_words(
            &fault_named(0xC000_0005),
            Some("DESMUME_LIBRETRO.DLL"),
            Some(("White.nds", "desmume_libretro.dll")),
        );
        assert_eq!(
            in_core,
            "Omniboy was stopped by a fault in DESMUME_LIBRETRO.DLL: it used memory that is \
             not its own, code C0000005. It happened while White.nds was played with the core \
             desmume_libretro.dll, and is a fault of that core. Omniboy could not save at that \
             moment: what the game had saved before is kept."
        );
        let in_omniboy = crash_words(
            &fault_named(0xC000_0094),
            Some("omniboy.exe"),
            Some(("Yellow.gb", "mgba_libretro.dll")),
        );
        assert!(in_omniboy.contains("a fault in omniboy.exe: a division that cannot be done"));
        assert!(in_omniboy.contains("with the core mgba_libretro.dll. Omniboy could not save"));
        assert!(!in_omniboy.contains("fault of that core"));
        // Elsewhere only what was played is known.
        let somewhere = crash_words(
            "it gave up by itself (abort)",
            None,
            Some(("X.3ds", "a.so")),
        );
        assert!(somewhere.starts_with("Omniboy was stopped by a fault in machine code: it gave"));
        assert!(somewhere.contains("with the core a.so, and is most likely a fault of that core."));
        // On the start screen there is no game to name and no save to
        // speak of.
        assert_eq!(
            crash_words(&fault_named(0x1234), Some("omniboy.exe"), None),
            "Omniboy was stopped by a fault in omniboy.exe: a fault, code 00001234."
        );
    }

    #[test]
    fn what_is_played_is_noted_for_as_long_as_it_is_played() {
        assert!(NOW.load(Ordering::SeqCst).is_null());
        let held = playing(
            Path::new("games/My game.gb"),
            Path::new("cores/mgba_libretro.so"),
        );
        let now = unsafe { NOW.load(Ordering::SeqCst).as_ref() }.expect("noted");
        assert_eq!(
            (now.game.as_str(), now.core.as_str()),
            ("My game.gb", "mgba_libretro.so")
        );
        #[cfg(unix)]
        {
            let before = String::from_utf8_lossy(&now.told.before);
            let after = String::from_utf8_lossy(&now.told.after);
            assert_eq!(before, "\nOmniboy was stopped by a fault in machine code: ");
            assert!(after.starts_with(". It happened while My game.gb was played with"));
            assert!(after.ends_with("is kept.\n"));
        }
        drop(held);
        assert!(NOW.load(Ordering::SeqCst).is_null());
    }

    #[test]
    fn a_fault_is_told_with_where_it_is_written() {
        let words = fault_words("panicked at src/main.rs:1:1:\nsomething");
        assert!(words.contains("panicked at src/main.rs:1:1:\nsomething"));
        assert!(words.contains("omniboy-data/omniboy.log"));
    }
}
