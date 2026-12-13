//! Saves from earlier days.
//!
//! A game's save is the one thing in Omniboy's folder that cannot be made
//! again. Omniboy writes it carefully, but a save can also go wrong in
//! ways no careful writing prevents: the player starts a new game over an
//! old one, a game fills its save with nonsense, a brother plays. So the
//! save as it stands is copied aside the first time a game is started on
//! a day, and the copies of the last few days the game was played are
//! kept in `saves/earlier`, each named after the game and that day.

use std::io;
use std::path::{Path, PathBuf};

/// How many earlier days of one game's save are kept.
pub const DAYS_KEPT: usize = 10;

/// The folder inside the saves folder that holds the earlier saves.
pub const FOLDER: &str = "earlier";

/// A day as year, month and day of the month.
pub type Day = (i32, u32, u32);

/// Today's date where the player is.
#[cfg(windows)]
pub fn today() -> Day {
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    let mut now = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut now) };
    (now.wYear as i32, now.wMonth as u32, now.wDay as u32)
}

/// Today's date where the player is.
#[cfg(unix)]
pub fn today() -> Day {
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut parts: libc::tm = std::mem::zeroed();
        // Without a time zone to go by, the day it is in Greenwich.
        if libc::localtime_r(&now, &mut parts).is_null() {
            libc::gmtime_r(&now, &mut parts);
        }
        (
            parts.tm_year + 1900,
            (parts.tm_mon + 1) as u32,
            parts.tm_mday as u32,
        )
    }
}

/// The name of a game's save as kept on a day: `Yellow 2026-12-12.sav`.
fn name_on(stem: &str, (year, month, day): Day, ending: &str) -> String {
    format!("{stem} {year:04}-{month:02}-{day:02}.{ending}")
}

/// True for the ten letters of a day as `name_on` writes it.
fn is_a_day(text: &str) -> bool {
    text.len() == 10
        && text.bytes().enumerate().all(|(at, b)| {
            if at == 4 || at == 7 {
                b == b'-'
            } else {
                b.is_ascii_digit()
            }
        })
}

/// The earlier saves of one game in `folder`, newest day first. Only
/// files named exactly as `name_on` names them count, so the saves of a
/// game called "Yellow 2" are not taken for those of "Yellow".
fn kept_of(folder: &Path, stem: &str, ending: &str) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut kept: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let day = name
                .strip_prefix(stem)?
                .strip_prefix(' ')?
                .strip_suffix(ending)?
                .strip_suffix('.')?
                .to_string();
            is_a_day(&day).then(|| (day, entry.path()))
        })
        .collect();
    kept.sort();
    kept.reverse();
    kept.into_iter().map(|(_, path)| path).collect()
}

/// Keeps a copy of the save file `save` as it stands, unless one was
/// already kept today or nothing has changed since the last one kept.
/// Returns where the copy went, or None when none was made. Older copies
/// beyond `DAYS_KEPT` are taken away, the oldest first.
///
/// Call it before the game is started: what is kept is the save from
/// before anything of today touched it.
pub fn keep(save: &Path, today: Day) -> io::Result<Option<PathBuf>> {
    let (Some(folder), Some(stem), Some(ending)) = (
        save.parent(),
        save.file_stem().and_then(|s| s.to_str()),
        save.extension().and_then(|e| e.to_str()),
    ) else {
        return Ok(None);
    };
    if !save.is_file() {
        return Ok(None);
    }
    let folder = folder.join(FOLDER);
    let copy = folder.join(name_on(stem, today, ending));
    if copy.exists() {
        return Ok(None);
    }
    let now = std::fs::read(save)?;
    if now.is_empty() {
        return Ok(None);
    }
    let kept = kept_of(&folder, stem, ending);
    // Starting a game day after day without saving in it must not push
    // the last save that differed out of the folder.
    if let Some(newest) = kept.first()
        && std::fs::read(newest).is_ok_and(|before| before == now)
    {
        return Ok(None);
    }
    std::fs::create_dir_all(&folder)?;
    // Written whole under another name first, so that a copy cut short is
    // never taken for a save.
    let unfinished = copy.with_extension(format!("{ending}.tmp"));
    std::fs::write(&unfinished, &now)?;
    std::fs::rename(&unfinished, &copy)?;
    // The copy just made stays whatever its day: a computer whose clock
    // was set back would otherwise lose it at once.
    for old in kept.iter().skip(DAYS_KEPT - 1) {
        let _ = std::fs::remove_file(old);
    }
    Ok(Some(copy))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join("omniboy-earlier").join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn names(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(folder)
            .map(|entries| {
                entries
                    .flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }

    #[test]
    fn the_save_is_kept_once_a_day_as_it_was_before_the_game() {
        let saves = scratch("once-a-day");
        let save = saves.join("Yellow.sav");
        // No save yet: nothing to keep, and no folder made for nothing.
        assert_eq!(keep(&save, (2026, 12, 12)).unwrap(), None);
        assert!(!saves.join(FOLDER).exists());
        std::fs::write(&save, b"").unwrap();
        assert_eq!(keep(&save, (2026, 12, 12)).unwrap(), None, "an empty save");

        std::fs::write(&save, b"saved on the 11th").unwrap();
        let copy = keep(&save, (2026, 12, 12)).unwrap().expect("kept");
        assert_eq!(copy, saves.join(FOLDER).join("Yellow 2026-12-12.sav"));
        assert_eq!(std::fs::read(&copy).unwrap(), b"saved on the 11th");

        // Played and saved, then started again the same day: the copy
        // still holds what the day began with.
        std::fs::write(&save, b"saved on the 12th").unwrap();
        assert_eq!(keep(&save, (2026, 12, 12)).unwrap(), None);
        assert_eq!(std::fs::read(&copy).unwrap(), b"saved on the 11th");

        // The next day the save of the 12th is kept beside it.
        let next = keep(&save, (2026, 12, 13)).unwrap().expect("kept");
        assert_eq!(std::fs::read(&next).unwrap(), b"saved on the 12th");
        assert_eq!(
            names(&saves.join(FOLDER)),
            ["Yellow 2026-12-12.sav", "Yellow 2026-12-13.sav"]
        );
        // The save itself is never touched.
        assert_eq!(std::fs::read(&save).unwrap(), b"saved on the 12th");
    }

    #[test]
    fn days_without_a_change_do_not_push_older_saves_out() {
        let saves = scratch("no-change");
        let save = saves.join("Crystal.sav");
        std::fs::write(&save, b"the one good save").unwrap();
        assert!(keep(&save, (2026, 1, 1)).unwrap().is_some());
        // Started every day for a month and never saved.
        for day in 2..=31 {
            assert_eq!(keep(&save, (2026, 1, day)).unwrap(), None);
        }
        assert_eq!(names(&saves.join(FOLDER)), ["Crystal 2026-01-01.sav"]);
    }

    #[test]
    fn only_the_last_days_of_one_game_are_kept() {
        let saves = scratch("last-days");
        let save = saves.join("Yellow.sav");
        let other = saves.join("Yellow 2.sav");
        let dual = saves.join("Yellow.dsv");
        std::fs::write(&other, b"another game").unwrap();
        std::fs::write(&dual, b"another kind of save").unwrap();
        assert!(keep(&other, (2025, 6, 1)).unwrap().is_some());
        assert!(keep(&dual, (2025, 6, 1)).unwrap().is_some());
        // Something of the player's own in the folder.
        let own = saves.join(FOLDER).join("Yellow before the league.sav");
        std::fs::write(&own, b"mine").unwrap();
        for day in 1..=14 {
            std::fs::write(&save, format!("day {day}")).unwrap();
            assert!(keep(&save, (2026, 3, day)).unwrap().is_some());
        }
        let kept = names(&saves.join(FOLDER));
        let of_yellow: Vec<&String> = kept
            .iter()
            .filter(|name| name.starts_with("Yellow 2026-"))
            .collect();
        assert_eq!(of_yellow.len(), DAYS_KEPT);
        assert_eq!(of_yellow[0], "Yellow 2026-03-05.sav", "the oldest went");
        assert_eq!(of_yellow[DAYS_KEPT - 1], "Yellow 2026-03-14.sav");
        // Nothing else in the folder was counted or taken away.
        assert!(kept.contains(&"Yellow 2 2025-06-01.sav".to_string()));
        assert!(kept.contains(&"Yellow 2025-06-01.dsv".to_string()));
        assert!(kept.contains(&"Yellow before the league.sav".to_string()));
        assert_eq!(kept.len(), DAYS_KEPT + 3);
    }

    #[test]
    fn a_clock_set_back_does_not_cost_the_copy_just_made() {
        let saves = scratch("clock-back");
        let save = saves.join("Gold.sav");
        for day in 1..=DAYS_KEPT as u32 {
            std::fs::write(&save, format!("day {day}")).unwrap();
            assert!(keep(&save, (2026, 5, day)).unwrap().is_some());
        }
        // The computer now believes it is years earlier.
        std::fs::write(&save, b"today's").unwrap();
        let copy = keep(&save, (2019, 1, 1)).unwrap().expect("kept");
        assert_eq!(std::fs::read(&copy).unwrap(), b"today's");
        let kept = names(&saves.join(FOLDER));
        assert_eq!(kept.len(), DAYS_KEPT);
        assert_eq!(kept[0], "Gold 2019-01-01.sav");
        assert!(!kept.contains(&"Gold 2026-05-01.sav".to_string()));
    }

    #[test]
    fn today_is_a_day_of_the_calendar() {
        let (year, month, day) = today();
        assert!(year >= 2025, "{year}");
        assert!((1..=12).contains(&month), "{month}");
        assert!((1..=31).contains(&day), "{day}");
        assert!(is_a_day(&name_on("x", (year, month, day), "sav")[2..12]));
        assert!(!is_a_day("2 2026-12-1"));
        assert!(!is_a_day("2026/12/12"));
    }
}
