//! Saves from earlier days.
//!
//! A game's save is the one thing in Omniboy's folder that cannot be made
//! again. Omniboy writes it carefully, but a save can also go wrong in
//! ways no careful writing prevents: the player starts a new game over an
//! old one, a game fills its save with nonsense, a brother plays. So the
//! save as it stands is copied aside the first time a game is started on
//! a day, and the copies of the last few days the game was played are
//! kept in `saves/earlier`, each named after the game and that day.
//!
//! The player can start the game again from one of them. The save they
//! leave behind is then set aside too, as the one to come back to.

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

/// The day in a name written by `name_on`, for a file `kept_of` found.
fn day_of(file: &Path, ending: &str) -> Option<Day> {
    let name = file.file_name()?.to_str()?;
    let day = name.strip_suffix(ending)?.strip_suffix('.')?;
    let day = day.get(day.len().checked_sub(10)?..)?;
    Some((
        day[..4].parse().ok()?,
        day[5..7].parse().ok()?,
        day[8..].parse().ok()?,
    ))
}

/// True when the file holds exactly these bytes.
fn holds(file: &Path, bytes: &[u8]) -> bool {
    std::fs::metadata(file).is_ok_and(|about| about.len() == bytes.len() as u64)
        && std::fs::read(file).is_ok_and(|held| held == bytes)
}

/// Writes a file whole under another name first, so that one cut short
/// is never taken for a save.
fn write_whole(file: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut unfinished = file.as_os_str().to_owned();
    unfinished.push(".tmp");
    let unfinished = PathBuf::from(unfinished);
    std::fs::write(&unfinished, bytes)?;
    std::fs::rename(&unfinished, file)
}

/// Keeps a copy of the save file `save` as it stands, unless one was
/// already kept today or it is the same as one that is kept.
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
    // the last save that differed out of the folder, and neither must a
    // game that was started again from an earlier save.
    if kept.iter().any(|before| holds(before, &now)) {
        return Ok(None);
    }
    std::fs::create_dir_all(&folder)?;
    write_whole(&copy, &now)?;
    // The copy just made stays whatever its day: a computer whose clock
    // was set back would otherwise lose it at once.
    for old in kept.iter().skip(DAYS_KEPT - 1) {
        let _ = std::fs::remove_file(old);
    }
    Ok(Some(copy))
}

/// One save a game can be started from again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    /// The day it was kept on, before anything of that day touched it.
    /// None is the save that was set aside when the player last went back
    /// to an earlier one.
    pub day: Option<Day>,
    pub file: PathBuf,
}

/// The endings a game's save can have. The dual-screen core writes its
/// own kind, `.dsv`, and goes by it while it has one; it takes in a
/// `.sav` when it has none.
fn endings(dual: bool) -> &'static [&'static str] {
    if dual { &["dsv", "sav"] } else { &["sav"] }
}

/// The name of the save set aside when the player goes back.
fn name_before(stem: &str, ending: &str) -> String {
    format!("{stem} before going back.{ending}")
}

/// The saves a game can be started from again: one for each day kept, the
/// newest day first, and after them the save that was set aside the last
/// time the player went back. `save` is where Omniboy keeps the game's
/// `.sav`, and `dual` says that the game is one of the dual-screen core.
pub fn kept(save: &Path, dual: bool) -> Vec<Kept> {
    let (Some(folder), Some(stem)) = (save.parent(), save.file_stem().and_then(|s| s.to_str()))
    else {
        return Vec::new();
    };
    let folder = folder.join(FOLDER);
    // A day can have a save of each kind: the game was first played from
    // a `.sav` that day, and the core has written its own since. The
    // `.sav` is the one from before that day.
    let mut days = std::collections::BTreeMap::new();
    for ending in endings(dual) {
        for file in kept_of(&folder, stem, ending) {
            if let Some(day) = day_of(&file, ending) {
                days.insert(day, file);
            }
        }
    }
    let mut kept: Vec<Kept> = days
        .into_iter()
        .rev()
        .map(|(day, file)| Kept {
            day: Some(day),
            file,
        })
        .collect();
    for ending in endings(dual) {
        let file = folder.join(name_before(stem, ending));
        if file.is_file() {
            kept.push(Kept { day: None, file });
        }
    }
    kept
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// What a kept save is called on the screen.
pub fn words(kept: &Kept, today: Day) -> String {
    match kept.day {
        None => "Before going back".into(),
        Some(day) if day == today => "Today, before playing".into(),
        Some((year, month, day)) => {
            let month = MONTHS[(month as usize).clamp(1, 12) - 1];
            format!("{day} {month} {year}")
        }
    }
}

/// Puts the earlier save `to` in the place of the game's save, so that
/// the game starts from it. The save as it stands is set aside first, as
/// the one to come back to, unless it is one of those kept anyway: going
/// back never costs a save.
///
/// Call it while the game is not running.
pub fn go_back(save: &Path, dual: bool, to: &Path) -> io::Result<()> {
    let (Some(folder), Some(stem), Some(to_ending)) = (
        save.parent(),
        save.file_stem().and_then(|s| s.to_str()),
        to.extension().and_then(|e| e.to_str()),
    ) else {
        return Err(io::Error::other("that is not a save Omniboy kept"));
    };
    if !endings(dual).contains(&to_ending) {
        return Err(io::Error::other("that is not a save of this game"));
    }
    let earlier = std::fs::read(to)?;
    if earlier.is_empty() {
        return Err(io::Error::other("that earlier save is empty"));
    }
    let folder = folder.join(FOLDER);
    // The save that counts now.
    let stands = endings(dual)
        .iter()
        .map(|ending| (*ending, save.with_extension(ending)))
        .find(|(_, file)| file.is_file());
    if let Some((ending, stands)) = &stands {
        let now = std::fs::read(stands)?;
        let is_kept = kept(save, dual).iter().any(|k| holds(&k.file, &now));
        if !now.is_empty() && !is_kept {
            std::fs::create_dir_all(&folder)?;
            write_whole(&folder.join(name_before(stem, ending)), &now)?;
            // One save to come back to, not one of each kind.
            for other in endings(dual).iter().filter(|other| other != &ending) {
                let _ = std::fs::remove_file(folder.join(name_before(stem, other)));
            }
        }
    }
    write_whole(&save.with_extension(to_ending), &earlier)?;
    // The dual-screen core would go on with its own kind of save.
    if dual && to_ending == "sav" {
        let own = save.with_extension("dsv");
        if own.exists() {
            std::fs::remove_file(own)?;
        }
    }
    Ok(())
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
    fn a_game_goes_back_to_an_earlier_save_and_comes_back() {
        let saves = scratch("going-back");
        let save = saves.join("Yellow.sav");
        assert_eq!(kept(&save, false), [], "nothing kept yet");
        std::fs::write(&save, b"one").unwrap();
        keep(&save, (2026, 3, 1)).unwrap();
        std::fs::write(&save, b"two").unwrap();
        keep(&save, (2026, 3, 2)).unwrap();
        std::fs::write(&save, b"three").unwrap();
        // Another game's saves and the player's own files are not offered.
        std::fs::write(saves.join(FOLDER).join("Yellow 2 2026-03-01.sav"), b"x").unwrap();
        std::fs::write(saves.join(FOLDER).join("Yellow my own.sav"), b"x").unwrap();

        let offered = kept(&save, false);
        assert_eq!(
            offered.iter().map(|k| k.day).collect::<Vec<_>>(),
            [Some((2026, 3, 2)), Some((2026, 3, 1))],
            "the newest day first"
        );
        assert_eq!(words(&offered[0], (2026, 3, 2)), "Today, before playing");
        assert_eq!(words(&offered[1], (2026, 3, 2)), "1 March 2026");

        // Back to the first day: the save of now is set aside.
        go_back(&save, false, &offered[1].file).unwrap();
        assert_eq!(std::fs::read(&save).unwrap(), b"one");
        let offered = kept(&save, false);
        assert_eq!(offered.len(), 3);
        assert_eq!(offered[2].day, None);
        assert_eq!(words(&offered[2], (2026, 3, 2)), "Before going back");
        assert_eq!(std::fs::read(&offered[2].file).unwrap(), b"three");
        // The copies of the days are as they were.
        assert_eq!(std::fs::read(&offered[0].file).unwrap(), b"two");
        assert_eq!(std::fs::read(&offered[1].file).unwrap(), b"one");

        // To another day at once: the save in place is one that is kept,
        // so the save to come back to stays the one it was.
        go_back(&save, false, &offered[0].file).unwrap();
        assert_eq!(std::fs::read(&save).unwrap(), b"two");
        assert_eq!(std::fs::read(&offered[2].file).unwrap(), b"three");
        // Started on a later day without playing on: no copy of a copy.
        assert_eq!(keep(&save, (2026, 3, 5)).unwrap(), None);

        // And back to where the player was.
        go_back(&save, false, &offered[2].file).unwrap();
        assert_eq!(std::fs::read(&save).unwrap(), b"three");

        // Played on from an earlier save, then back once more: what was
        // played since is the save to come back to now.
        go_back(&save, false, &offered[1].file).unwrap();
        std::fs::write(&save, b"one and a bit").unwrap();
        go_back(&save, false, &offered[0].file).unwrap();
        assert_eq!(std::fs::read(&save).unwrap(), b"two");
        assert_eq!(std::fs::read(&offered[2].file).unwrap(), b"one and a bit");
        assert_eq!(kept(&save, false).len(), 3);
        assert!(
            names(&saves).iter().all(|name| !name.ends_with(".tmp")),
            "{:?}",
            names(&saves)
        );
    }

    #[test]
    fn a_dual_screen_game_goes_back_to_either_kind_of_save() {
        let saves = scratch("going-back-dual");
        let save = saves.join("Pearl.sav");
        let own = saves.join("Pearl.dsv");
        // First played from a save brought along, then the core wrote
        // its own kind, twice on the first day and once on the next.
        std::fs::write(&save, b"brought along").unwrap();
        keep(&save, (2026, 4, 1)).unwrap();
        std::fs::write(&own, b"first evening").unwrap();
        keep(&own, (2026, 4, 1)).unwrap();
        keep(&own, (2026, 4, 2)).unwrap();
        std::fs::write(&own, b"second evening").unwrap();
        keep(&own, (2026, 4, 3)).unwrap();

        // One save a day: of the first day, the one from before it.
        let offered = kept(&save, true);
        let read = |k: &Kept| String::from_utf8(std::fs::read(&k.file).unwrap()).unwrap();
        assert_eq!(
            offered.iter().map(|k| (k.day, read(k))).collect::<Vec<_>>(),
            [
                (Some((2026, 4, 3)), "second evening".to_string()),
                (Some((2026, 4, 1)), "brought along".to_string()),
            ]
        );
        // For the small handhelds' core the same folder holds nothing of
        // the other kind.
        assert_eq!(kept(&save, false).len(), 1);

        // Back to the save brought along: the core must not find its own
        // kind, or it would go on with that.
        std::fs::write(&own, b"third evening").unwrap();
        go_back(&save, true, &offered[1].file).unwrap();
        assert!(!own.exists());
        assert_eq!(std::fs::read(&save).unwrap(), b"brought along");
        let offered = kept(&save, true);
        assert_eq!(offered.len(), 3);
        assert_eq!(read(&offered[2]), "third evening");
        assert!(offered[2].file.ends_with("Pearl before going back.dsv"));

        // And back to the third evening, in the core's own kind.
        go_back(&save, true, &offered[2].file).unwrap();
        assert_eq!(std::fs::read(&own).unwrap(), b"third evening");

        // To a day kept in the core's own kind.
        go_back(&save, true, &offered[0].file).unwrap();
        assert_eq!(std::fs::read(&own).unwrap(), b"second evening");
        assert_eq!(read(&kept(&save, true)[2]), "third evening");
    }

    #[test]
    fn going_back_to_nothing_changes_nothing() {
        let saves = scratch("going-back-nowhere");
        let save = saves.join("Gold.sav");
        std::fs::write(&save, b"the save").unwrap();
        std::fs::create_dir_all(saves.join(FOLDER)).unwrap();
        let empty = saves.join(FOLDER).join("Gold 2026-01-01.sav");
        std::fs::write(&empty, b"").unwrap();
        assert!(go_back(&save, false, &empty).is_err());
        assert!(
            go_back(
                &save,
                false,
                &saves.join(FOLDER).join("Gold 2026-01-02.sav")
            )
            .is_err()
        );
        let other = saves.join(FOLDER).join("Gold 2026-01-03.dsv");
        std::fs::write(&other, b"of another core").unwrap();
        assert!(go_back(&save, false, &other).is_err());
        assert_eq!(std::fs::read(&save).unwrap(), b"the save");
        assert_eq!(
            names(&saves.join(FOLDER)),
            ["Gold 2026-01-01.sav", "Gold 2026-01-03.dsv"]
        );
        // A game with no save yet can still be given one.
        let fresh = saves.join("Silver.sav");
        std::fs::write(saves.join(FOLDER).join("Silver 2026-01-01.sav"), b"old").unwrap();
        go_back(&fresh, false, &kept(&fresh, false)[0].file).unwrap();
        assert_eq!(std::fs::read(&fresh).unwrap(), b"old");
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
