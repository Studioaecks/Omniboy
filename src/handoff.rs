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
    // Each display manager has its own way to show the login screen while
    // this session stays alive. They are tried in turn: LightDM's tool, the
    // shared display manager interface (LightDM, SDDM), GDM's own call, and
    // last a plain session lock.
    let seat = std::env::var("XDG_SEAT_PATH")
        .unwrap_or_else(|_| "/org/freedesktop/DisplayManager/Seat0".into());
    let tried: [(&str, &[&str]); 4] = [
        ("dm-tool", &["switch-to-greeter"]),
        (
            "dbus-send",
            &[
                "--system",
                "--print-reply",
                "--dest=org.freedesktop.DisplayManager",
                &seat,
                "org.freedesktop.DisplayManager.Seat.SwitchToGreeter",
            ],
        ),
        (
            "gdbus",
            &[
                "call",
                "--system",
                "--dest",
                "org.gnome.DisplayManager",
                "--object-path",
                "/org/gnome/DisplayManager/LocalDisplayFactory",
                "--method",
                "org.gnome.DisplayManager.LocalDisplayFactory.CreateTransientDisplay",
            ],
        ),
        ("loginctl", &["lock-session"]),
    ];
    let mut last = io::Error::other("no way to reach the login screen was found");
    for (program, args) in tried {
        let ran = Command::new(program)
            .args(args)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        match ran {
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

/// Making Omniboy the "desktop" of the account it runs in.
///
/// Windows starts one program after sign-in to act as the desktop. Each
/// account can name its own, and an account may change its own setting
/// without administrator rights. Pointing that setting at Omniboy means the
/// account signs in straight to the game. Only the current account is
/// touched, and `restore` puts it back.
pub mod account {
    use std::io;

    pub const SUPPORTED: bool = cfg!(windows);

    #[cfg(windows)]
    const KEY: &str = r"HKCU\Software\Microsoft\Windows NT\CurrentVersion\Winlogon";

    #[cfg(windows)]
    fn reg(args: &[&str]) -> io::Result<std::process::Output> {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new("reg")
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
    }

    #[cfg(windows)]
    fn done(out: std::process::Output) -> io::Result<()> {
        if out.status.success() {
            Ok(())
        } else {
            Err(io::Error::other(
                String::from_utf8_lossy(&out.stderr).trim().to_string(),
            ))
        }
    }

    /// The command line Windows will run as this account's desktop.
    pub fn shell_command(exe: &std::path::Path) -> String {
        format!("\"{}\"", exe.display())
    }

    /// True when this account signs in to Omniboy instead of a desktop.
    #[cfg(windows)]
    pub fn is_desktop() -> bool {
        let Ok(exe) = std::env::current_exe() else {
            return false;
        };
        match reg(&["query", KEY, "/v", "Shell"]) {
            Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout)
                .to_lowercase()
                .contains(&exe.display().to_string().to_lowercase()),
            _ => false,
        }
    }

    #[cfg(windows)]
    pub fn become_desktop() -> io::Result<()> {
        let exe = std::env::current_exe()?;
        done(reg(&[
            "add",
            KEY,
            "/v",
            "Shell",
            "/t",
            "REG_SZ",
            "/d",
            &shell_command(&exe),
            "/f",
        ])?)
    }

    /// Gives the account its normal desktop back, from the next sign-in.
    #[cfg(windows)]
    pub fn restore() -> io::Result<()> {
        done(reg(&["delete", KEY, "/v", "Shell", "/f"])?)
    }

    /// Signs this account out.
    #[cfg(windows)]
    pub fn sign_out() -> io::Result<()> {
        use std::os::windows::process::CommandExt;
        let status = std::process::Command::new("shutdown")
            .args(["/l"])
            .creation_flags(0x0800_0000)
            .status()?;
        if status.success() {
            Ok(())
        } else {
            Err(io::Error::other(format!("shutdown exited with {status}")))
        }
    }

    #[cfg(not(windows))]
    pub fn is_desktop() -> bool {
        false
    }

    #[cfg(not(windows))]
    pub fn become_desktop() -> io::Result<()> {
        Err(io::Error::other("not available on this system yet"))
    }

    #[cfg(not(windows))]
    pub fn restore() -> io::Result<()> {
        Err(io::Error::other("not available on this system yet"))
    }

    /// On Linux the account's "desktop" is a login session that lasts as
    /// long as Omniboy runs, so signing out is simply Omniboy closing. The
    /// caller quits after this returns.
    #[cfg(target_os = "linux")]
    pub fn sign_out() -> io::Result<()> {
        Ok(())
    }

    #[cfg(not(any(windows, target_os = "linux")))]
    pub fn sign_out() -> io::Result<()> {
        Err(io::Error::other("not available on this system yet"))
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

    #[test]
    fn shell_command_quotes_paths_with_spaces() {
        let exe = std::path::Path::new("C:/Games/My Omniboy/omniboy.exe");
        assert_eq!(
            account::shell_command(exe),
            "\"C:/Games/My Omniboy/omniboy.exe\""
        );
    }
}
