//! Handing the screen to the real operating system and taking it back.
//!
//! Two ways exist today:
//!
//! * `Desktop`: Omniboy steps aside inside the session it is running in.
//!   Works everywhere and needs no setup.
//! * `Login`: Omniboy sends the computer to its login screen. On a machine
//!   set up with a dedicated Omniboy account, the player signs in to their
//!   own account there, and signing out or switching back returns to the
//!   game. This is the mode the "game as operating system" setup uses.
//!
//! The same split is what a bootable Omniboy system needs later: there the
//! "login" side starts a desktop session instead of locking one.

use std::io;
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Desktop,
    Login,
}

impl Mode {
    pub fn parse(text: &str) -> Option<Mode> {
        match text.to_ascii_lowercase().as_str() {
            "desktop" => Some(Mode::Desktop),
            "login" => Some(Mode::Login),
            _ => None,
        }
    }
}

/// Sends the computer to its login screen. The Omniboy session stays alive
/// behind it.
#[cfg(windows)]
pub fn go_to_login() -> io::Result<()> {
    use windows_sys::Win32::System::Shutdown::LockWorkStation;
    if unsafe { LockWorkStation() } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// True while the player can see and use the Omniboy session, false while
/// the login screen or another account is in front of it.
#[cfg(windows)]
pub fn session_in_front() -> bool {
    use windows_sys::Win32::System::StationsAndDesktops::{CloseDesktop, OpenInputDesktop};
    const DESKTOP_SWITCHDESKTOP: u32 = 0x0100;
    // While the secure desktop (login, lock) is showing, a normal program
    // is refused access to the input desktop.
    let desk = unsafe { OpenInputDesktop(0, 0, DESKTOP_SWITCHDESKTOP) };
    if desk.is_null() {
        return false;
    }
    unsafe { CloseDesktop(desk) };
    true
}

#[cfg(target_os = "linux")]
pub fn go_to_login() -> io::Result<()> {
    // LightDM can show its greeter while keeping this session. Other
    // display managers get a plain session lock.
    let tried = [
        ("dm-tool", &["switch-to-greeter"][..]),
        ("loginctl", &["lock-session"][..]),
    ];
    let mut last = io::Error::other("no way to reach the login screen was found");
    for (program, args) in tried {
        match Command::new(program).args(args).status() {
            Ok(s) if s.success() => return Ok(()),
            Ok(s) => last = io::Error::other(format!("{program} exited with {s}")),
            Err(e) => last = e,
        }
    }
    Err(last)
}

#[cfg(target_os = "linux")]
pub fn session_in_front() -> bool {
    let session = std::env::var("XDG_SESSION_ID").unwrap_or_else(|_| "self".into());
    let out = Command::new("loginctl")
        .args(["show-session", &session, "-p", "Active", "-p", "LockedHint"])
        .output();
    match out {
        Ok(o) if o.status.success() => {
            let text = String::from_utf8_lossy(&o.stdout);
            text.contains("Active=yes") && !text.contains("LockedHint=yes")
        }
        // Without logind there is nothing to ask, so never get stuck away.
        _ => true,
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn go_to_login() -> io::Result<()> {
    Err(io::Error::other(
        "login handoff is not available on this system",
    ))
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn session_in_front() -> bool {
    true
}

/// Switches the whole computer off.
pub fn power_off() -> io::Result<()> {
    let (program, args): (&str, &[&str]) = if cfg!(windows) {
        ("shutdown", &["/s", "/t", "0"])
    } else if cfg!(target_os = "macos") {
        (
            "osascript",
            &["-e", "tell application \"System Events\" to shut down"],
        )
    } else {
        ("systemctl", &["poweroff"])
    };
    let status = Command::new(program).args(args).status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("{program} exited with {status}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_names() {
        assert_eq!(Mode::parse("Desktop"), Some(Mode::Desktop));
        assert_eq!(Mode::parse("login"), Some(Mode::Login));
        assert_eq!(Mode::parse("overlay"), None);
    }
}
