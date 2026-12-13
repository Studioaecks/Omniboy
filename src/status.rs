//! What a desktop's taskbar tells, and Omniboy has to tell by itself where
//! the game fills the screen: the time of day, and how full the battery is.

/// The battery of a computer that has one.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Battery {
    /// How full it is, from 0 to 100.
    pub percent: u8,
    /// The computer is on mains power.
    pub plugged: bool,
}

impl Battery {
    /// At this much and below, away from mains power, the battery is low.
    pub const LOW: u8 = 10;

    /// True when the player should look for the charger.
    pub fn is_low(&self) -> bool {
        !self.plugged && self.percent <= Battery::LOW
    }

    /// The battery in words for the menu, such as `Battery 62%`.
    pub fn words(&self) -> String {
        if self.plugged {
            format!("Plugged in {}%", self.percent)
        } else {
            format!("Battery {}%", self.percent)
        }
    }
}

/// The battery as Windows tells it: whether mains power is on (1), what
/// kind of state the battery is in (128 means there is none, 255 that it
/// is not known) and how full it is (255 when not known).
#[cfg(any(windows, test))]
fn from_windows(line: u8, flag: u8, percent: u8) -> Option<Battery> {
    if flag == 255 || flag & 128 != 0 || percent > 100 {
        return None;
    }
    Some(Battery {
        percent,
        plugged: line == 1,
    })
}

/// The computer's battery, if it has one.
#[cfg(windows)]
pub fn battery() -> Option<Battery> {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut status: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
    if unsafe { GetSystemPowerStatus(&mut status) } == 0 {
        return None;
    }
    from_windows(
        status.ACLineStatus,
        status.BatteryFlag,
        status.BatteryLifePercent,
    )
}

/// The computer's battery, if it has one.
#[cfg(target_os = "linux")]
pub fn battery() -> Option<Battery> {
    from_linux(std::path::Path::new("/sys/class/power_supply"))
}

/// The computer's battery. Not looked for on this system yet.
#[cfg(not(any(windows, target_os = "linux")))]
pub fn battery() -> Option<Battery> {
    None
}

/// The battery as the Linux kernel tells it, in a folder with one folder
/// for each power supply. Two batteries count as one of their average.
#[cfg(any(target_os = "linux", test))]
fn from_linux(folder: &std::path::Path) -> Option<Battery> {
    let said = |supply: &std::path::Path, what: &str| {
        std::fs::read_to_string(supply.join(what))
            .ok()
            .map(|text| text.trim().to_string())
    };
    let (mut count, mut sum) = (0u32, 0u32);
    let (mut charging, mut draining, mut mains) = (false, false, false);
    for entry in std::fs::read_dir(folder).ok()?.flatten() {
        let supply = entry.path();
        match said(&supply, "type").as_deref() {
            Some("Battery") => {
                // The battery of a mouse or a controller is not the
                // computer's.
                if said(&supply, "scope").as_deref() == Some("Device") {
                    continue;
                }
                let Some(percent) = said(&supply, "capacity").and_then(|t| t.parse::<u32>().ok())
                else {
                    continue;
                };
                count += 1;
                sum += percent.min(100);
                match said(&supply, "status").as_deref() {
                    Some("Charging" | "Full" | "Not charging") => charging = true,
                    Some("Discharging") => draining = true,
                    _ => {}
                }
            }
            Some("Mains") => mains |= said(&supply, "online").as_deref() == Some("1"),
            _ => {}
        }
    }
    if count == 0 {
        return None;
    }
    Some(Battery {
        percent: ((sum + count / 2) / count) as u8,
        // What the battery itself says counts first: a charger that is
        // plugged into the computer but not into the wall is "online"
        // on some machines.
        plugged: charging || (mains && !draining),
    })
}

/// The time of day in words: by the twelve hours with the locale's mark
/// for the half of the day, as in `2:05 PM`, or by the twenty-four, as in
/// `14:05`, when there is no mark the built-in letters can show.
fn written(hour: u32, minute: u32, mark: Option<&str>) -> String {
    match mark.map(str::trim) {
        Some(mark) if !mark.is_empty() && mark.is_ascii() => {
            let hour = match hour % 12 {
                0 => 12,
                hour => hour,
            };
            format!("{hour}:{minute:02} {mark}")
        }
        _ => format!("{hour:02}:{minute:02}"),
    }
}

/// The time of day as this player's system writes it, without seconds.
#[cfg(windows)]
pub fn clock() -> String {
    use windows_sys::Win32::Globalization::{GetTimeFormatEx, TIME_NOSECONDS};
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    let mut now = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut now) };
    let mut text = [0u16; 80];
    // No locale named: the one of the person signed in.
    let length = unsafe {
        GetTimeFormatEx(
            std::ptr::null(),
            TIME_NOSECONDS,
            &now,
            std::ptr::null(),
            text.as_mut_ptr(),
            text.len() as i32,
        )
    };
    let theirs = String::from_utf16_lossy(&text[..(length.max(1) - 1) as usize]);
    in_our_letters(&theirs)
        .unwrap_or_else(|| written(u32::from(now.wHour), u32::from(now.wMinute), None))
}

/// The system's words for the time, if the built-in letters can show
/// them. The narrow and the unbreakable spaces some systems put before
/// the mark become plain ones.
#[cfg(any(windows, test))]
fn in_our_letters(theirs: &str) -> Option<String> {
    let plain: String = theirs
        .chars()
        .map(|ch| match ch {
            '\u{a0}' | '\u{202f}' | '\u{2009}' => ' ',
            ch => ch,
        })
        .collect();
    let plain = plain.trim();
    let fits = !plain.is_empty()
        && plain.len() <= 11
        && plain
            .chars()
            .all(|ch| ch.is_ascii() && !ch.is_ascii_control());
    fits.then(|| plain.to_string())
}

/// The time of day as this player's system writes it, without seconds.
#[cfg(unix)]
pub fn clock() -> String {
    use std::sync::OnceLock;
    // The player's own way of writing the time, from the environment.
    // Asked for as a locale of its own: changing the program's would
    // reach into the emulator cores, which read and write numbers.
    static THEIRS: OnceLock<usize> = OnceLock::new();
    let theirs = *THEIRS.get_or_init(|| unsafe {
        libc::newlocale(libc::LC_TIME_MASK, c"".as_ptr(), std::ptr::null_mut()) as usize
    }) as libc::locale_t;
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut parts: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&now, &mut parts).is_null() {
            libc::gmtime_r(&now, &mut parts);
        }
        // The mark for this half of the day. A locale that tells the
        // time by the twenty-four hours has none.
        let mut mark = [0u8; 32];
        let length = if theirs.is_null() {
            0
        } else {
            libc::strftime_l(
                mark.as_mut_ptr().cast(),
                mark.len(),
                c"%p".as_ptr(),
                &parts,
                theirs,
            )
        };
        let mark = std::str::from_utf8(&mark[..length]).ok();
        written(parts.tm_hour as u32, parts.tm_min as u32, mark)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_is_written_by_twelve_or_by_twenty_four_hours() {
        assert_eq!(written(14, 5, Some("PM")), "2:05 PM");
        assert_eq!(written(0, 30, Some("AM")), "12:30 AM");
        assert_eq!(written(12, 0, Some("PM")), "12:00 PM");
        assert_eq!(written(9, 7, Some(" am ")), "9:07 am");
        // No mark, or one in letters the font has not got: by the
        // twenty-four hours.
        assert_eq!(written(14, 5, None), "14:05");
        assert_eq!(written(9, 7, Some("")), "09:07");
        assert_eq!(written(15, 0, Some("\u{5348}\u{5f8c}")), "15:00");

        // What Windows hands over is taken when it can be shown.
        assert_eq!(in_our_letters("2:05 PM").as_deref(), Some("2:05 PM"));
        assert_eq!(in_our_letters("2:05\u{202f}PM").as_deref(), Some("2:05 PM"));
        assert_eq!(in_our_letters("14:05").as_deref(), Some("14:05"));
        assert_eq!(in_our_letters("\u{5348}\u{5f8c} 2:05"), None);
        assert_eq!(in_our_letters(""), None);

        // The real clock gives a time of day that fits beside the
        // battery on the menu's line.
        // (Some systems write the time with a dot, so only its digits
        // are asked for.)
        let now = clock();
        assert!(now.chars().any(|ch| ch.is_ascii_digit()), "{now}");
        assert!(now.is_ascii() && now.len() <= 11, "{now}");
        eprintln!("the time of day here: {now}");
    }

    #[test]
    fn a_battery_is_low_away_from_the_charger_only() {
        let on = |percent| Battery {
            percent,
            plugged: false,
        };
        assert!(!on(11).is_low() && on(10).is_low() && on(0).is_low());
        let charging = Battery {
            percent: 3,
            plugged: true,
        };
        assert!(!charging.is_low());
        assert_eq!(on(62).words(), "Battery 62%");
        assert_eq!(charging.words(), "Plugged in 3%");
        // The longest it gets still fits the menu's line with the time.
        let full = Battery {
            percent: 100,
            plugged: true,
        };
        assert!("12:00 PM".len() + 3 + full.words().len() <= 29);
    }

    #[test]
    fn windows_is_understood_about_the_battery() {
        assert_eq!(
            from_windows(0, 0, 62),
            Some(Battery {
                percent: 62,
                plugged: false
            })
        );
        assert_eq!(
            from_windows(1, 8, 100),
            Some(Battery {
                percent: 100,
                plugged: true
            })
        );
        // A desktop computer: no battery. A state not known: none shown.
        assert_eq!(from_windows(1, 128, 255), None);
        assert_eq!(from_windows(1, 255, 255), None);
        assert_eq!(from_windows(0, 0, 255), None);
        // Mains power not known counts as away from it.
        assert!(!from_windows(255, 0, 40).unwrap().plugged);
    }

    #[test]
    fn linux_is_understood_about_the_battery() {
        let dir = std::env::temp_dir().join(format!("omniboy-power-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let supply = |name: &str, says: &[(&str, &str)]| {
            let folder = dir.join(name);
            std::fs::create_dir_all(&folder).unwrap();
            for (what, text) in says {
                std::fs::write(folder.join(what), format!("{text}\n")).unwrap();
            }
        };
        // No folder at all, and a desktop computer with mains only.
        assert_eq!(from_linux(&dir), None);
        supply("AC", &[("type", "Mains"), ("online", "1")]);
        assert_eq!(from_linux(&dir), None);

        // A laptop on its battery.
        supply("AC", &[("type", "Mains"), ("online", "0")]);
        supply(
            "BAT0",
            &[
                ("type", "Battery"),
                ("capacity", "62"),
                ("status", "Discharging"),
            ],
        );
        assert_eq!(
            from_linux(&dir),
            Some(Battery {
                percent: 62,
                plugged: false
            })
        );
        // A wireless mouse's battery is not the computer's.
        supply(
            "hidpp_battery_0",
            &[
                ("type", "Battery"),
                ("scope", "Device"),
                ("capacity", "5"),
                ("status", "Discharging"),
            ],
        );
        assert_eq!(from_linux(&dir).unwrap().percent, 62);

        // Plugged in: charging, or held at a level the maker chose.
        supply("AC", &[("type", "Mains"), ("online", "1")]);
        for status in ["Charging", "Not charging", "Full", "Unknown"] {
            supply(
                "BAT0",
                &[("type", "Battery"), ("capacity", "80"), ("status", status)],
            );
            assert_eq!(
                from_linux(&dir),
                Some(Battery {
                    percent: 80,
                    plugged: true
                }),
                "{status}"
            );
        }
        // The battery says it is draining although a charger shows:
        // the battery is believed.
        supply(
            "BAT0",
            &[
                ("type", "Battery"),
                ("capacity", "9"),
                ("status", "Discharging"),
            ],
        );
        assert!(from_linux(&dir).unwrap().is_low());

        // Two batteries count as one, and a battery that says nothing
        // about how full it is counts for nothing.
        supply(
            "BAT1",
            &[
                ("type", "Battery"),
                ("capacity", "100"),
                ("status", "Discharging"),
            ],
        );
        supply("BAT2", &[("type", "Battery"), ("status", "Discharging")]);
        assert_eq!(from_linux(&dir).unwrap().percent, 55);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
