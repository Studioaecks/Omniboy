//! Windows only: starting the program the way a double-click in the file
//! manager starts it, and reading the box it then shows.
//!
//! A program started from a test has somewhere to print, and Omniboy
//! prints there instead of showing a box. Started with no terminal and
//! nothing to print to, it shows the box a player would see, and the test
//! reads it off the screen and presses its button.
#![cfg(windows)]
#![allow(dead_code)]

use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{
    CreateProcessW, DETACHED_PROCESS, GetExitCodeProcess, PROCESS_INFORMATION, STARTUPINFOW,
    TerminateProcess, WaitForSingleObject,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GetClassNameW, GetDlgCtrlID, GetWindowTextW,
    GetWindowThreadProcessId, IsWindowVisible, PostMessageW, SMTO_ABORTIFHUNG, SendMessageTimeoutW,
    WM_COMMAND,
};
use windows_sys::core::BOOL;

/// A program started by `double_click`. It is stopped when this is let
/// go, so that a test that fails leaves nothing running.
pub struct Started {
    process: HANDLE,
    id: u32,
}

/// Starts a program with no terminal and nothing to print to, each
/// argument in quotes.
pub fn double_click(program: &Path, arguments: &[&std::ffi::OsStr]) -> Started {
    let mut line: Vec<u16> = Vec::new();
    for part in std::iter::once(program.as_os_str()).chain(arguments.iter().copied()) {
        if !line.is_empty() {
            line.push(b' ' as u16);
        }
        line.push(b'"' as u16);
        line.extend(part.encode_wide());
        line.push(b'"' as u16);
    }
    line.push(0);
    let mut startup: STARTUPINFOW = unsafe { std::mem::zeroed() };
    startup.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
    let mut info: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    let made = unsafe {
        CreateProcessW(
            std::ptr::null(),
            line.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            0,
            DETACHED_PROCESS,
            std::ptr::null(),
            std::ptr::null(),
            &startup,
            &mut info,
        )
    };
    assert!(
        made != 0,
        "could not start {}: {}",
        program.display(),
        std::io::Error::last_os_error()
    );
    unsafe { CloseHandle(info.hThread) };
    Started {
        process: info.hProcess,
        id: info.dwProcessId,
    }
}

/// What a window is called, by one of the two calls that say so.
fn name_of(window: HWND, ask: unsafe extern "system" fn(HWND, *mut u16, i32) -> i32) -> String {
    let mut name = [0u16; 4096];
    let length = unsafe { ask(window, name.as_mut_ptr(), name.len() as i32) };
    String::from_utf16_lossy(&name[..length.max(0) as usize])
}

/// What `EnumWindows` is looking for: the box of one program.
struct Search {
    id: u32,
    found: Option<HWND>,
}

unsafe extern "system" fn look(window: HWND, search: LPARAM) -> BOOL {
    let search = unsafe { &mut *(search as *mut Search) };
    let mut owner = 0;
    unsafe { GetWindowThreadProcessId(window, &mut owner) };
    // "#32770" is what Windows calls its boxes.
    if owner == search.id && name_of(window, GetClassNameW) == "#32770" {
        search.found = Some(window);
        return 0;
    }
    1
}

/// What `EnumWindows` is looking for: the window of this name that a
/// program shows.
struct Named {
    id: u32,
    title: String,
    found: Option<HWND>,
}

unsafe extern "system" fn look_for_named(window: HWND, search: LPARAM) -> BOOL {
    let search = unsafe { &mut *(search as *mut Named) };
    let mut owner = 0;
    unsafe { GetWindowThreadProcessId(window, &mut owner) };
    if owner == search.id
        && unsafe { IsWindowVisible(window) } != 0
        && name_of(window, GetWindowTextW) == search.title
    {
        search.found = Some(window);
        return 0;
    }
    1
}

/// The window called `title` that the program with this process number
/// shows. Waits up to `wait` for it to open.
pub fn window_of(process: u32, title: &str, wait: Duration) -> Option<HWND> {
    let begun = Instant::now();
    loop {
        let mut search = Named {
            id: process,
            title: title.to_string(),
            found: None,
        };
        unsafe { EnumWindows(Some(look_for_named), &mut search as *mut Named as LPARAM) };
        if search.found.is_some() || begun.elapsed() > wait {
            return search.found;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Says something to a window the way the system does, and waits for its
/// answer. None when no answer came within ten seconds.
pub fn say(window: HWND, message: u32, w: usize) -> Option<isize> {
    let mut answer = 0usize;
    let answered = unsafe {
        SendMessageTimeoutW(window, message, w, 0, SMTO_ABORTIFHUNG, 10_000, &mut answer)
    };
    (answered != 0).then_some(answer as isize)
}

unsafe extern "system" fn gather(part: HWND, words: LPARAM) -> BOOL {
    let words = unsafe { &mut *(words as *mut Vec<String>) };
    let text = name_of(part, GetWindowTextW);
    if !text.is_empty() {
        words.push(text);
    }
    1
}

/// What `EnumChildWindows` is looking for: the button with these words.
struct Wanted {
    label: String,
    found: Option<HWND>,
}

unsafe extern "system" fn find_button(part: HWND, wanted: LPARAM) -> BOOL {
    let wanted = unsafe { &mut *(wanted as *mut Wanted) };
    // An "&" marks the letter that presses the button from the keyboard.
    if name_of(part, GetClassNameW).eq_ignore_ascii_case("Button")
        && name_of(part, GetWindowTextW).replace('&', "") == wanted.label
    {
        wanted.found = Some(part);
        return 0;
    }
    1
}

impl Started {
    /// The number the program ended with, or None when it is still
    /// running after `wait`.
    pub fn ended(&self, wait: Duration) -> Option<u32> {
        let waited = unsafe { WaitForSingleObject(self.process, wait.as_millis() as u32) };
        if waited != WAIT_OBJECT_0 {
            return None;
        }
        let mut code = 0;
        unsafe { GetExitCodeProcess(self.process, &mut code) };
        Some(code)
    }

    /// The box the program shows: its window, and the words in it and on
    /// its buttons, a line for each. Waits up to `wait` for the box, and
    /// gives up at once when the program has ended without one.
    pub fn its_box(&self, wait: Duration) -> Option<(HWND, String)> {
        let begun = Instant::now();
        loop {
            let mut search = Search {
                id: self.id,
                found: None,
            };
            unsafe { EnumWindows(Some(look), &mut search as *mut Search as LPARAM) };
            if let Some(window) = search.found {
                let mut words: Vec<String> = Vec::new();
                unsafe {
                    EnumChildWindows(
                        window,
                        Some(gather),
                        &mut words as *mut Vec<String> as LPARAM,
                    )
                };
                // The words may arrive a moment after the window.
                if !words.is_empty() {
                    return Some((window, words.join("\n")));
                }
            }
            if begun.elapsed() > wait || self.ended(Duration::ZERO).is_some() {
                return None;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Presses the button of the box that carries these words. False
    /// when the box has no such button. The button is told to the box by
    /// the number the box itself gave it: a box with OK alone does not
    /// number that button the way a box with more buttons does.
    pub fn press(&self, the_box: HWND, label: &str) -> bool {
        let mut wanted = Wanted {
            label: label.to_string(),
            found: None,
        };
        unsafe {
            EnumChildWindows(
                the_box,
                Some(find_button),
                &mut wanted as *mut Wanted as LPARAM,
            )
        };
        let Some(button) = wanted.found else {
            return false;
        };
        let number = unsafe { GetDlgCtrlID(button) };
        unsafe { PostMessageW(the_box, WM_COMMAND, number as usize, button as LPARAM) != 0 }
    }
}

impl Drop for Started {
    fn drop(&mut self) {
        unsafe {
            TerminateProcess(self.process, 99);
            CloseHandle(self.process);
        }
    }
}
