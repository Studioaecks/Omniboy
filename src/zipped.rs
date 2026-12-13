//! Games kept in zip files.
//!
//! Many players keep each game packed in a zip of its own. Omniboy plays
//! the game out of it: the zip is only ever read, and the game is unpacked
//! into memory. A core that insists on reading a game file by itself gets
//! an unpacked copy in Omniboy's own data folder, see `unpacked`.
//!
//! Games of the 3D handheld are not played out of a zip. They run to
//! gigabytes and their core reads them from the disk piece by piece, so the
//! player is asked to unpack those.

use std::fmt;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

use zip::ZipArchive;
use zip::result::ZipError;

use crate::library::EXTENSIONS_3D;

/// The largest game that is unpacked: no cartridge of the systems below
/// held more.
const LARGEST: u64 = 512 << 20;

/// What the files of games small enough to unpack end in.
const ENDINGS: [&str; 5] = ["gb", "gbc", "sgb", "gba", "nds"];

/// How many unpacked copies are kept for cores that read files themselves.
/// The ones not played for longest go first.
const KEPT: usize = 4;

/// The game file inside a zip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inside {
    /// Its name in the zip, without the folders it may sit in.
    pub name: String,
    /// Its length once unpacked, as the zip states it.
    pub size: u64,
    /// The checksum the zip keeps of it.
    pub crc: u32,
    /// Its place in the zip.
    index: usize,
}

/// Why a zip cannot be played. The words are for the player.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// The file cannot be read as a zip, or what it holds is damaged.
    Broken(String),
    /// A sound zip with no game in it.
    NoGame,
    /// More than one game: Omniboy will not guess which.
    Several(usize),
    /// A game of the 3D handheld.
    TooLargeFor3D,
    /// The game is locked with a password.
    Password,
    /// Packed with a method Omniboy does not unpack.
    Packing,
    /// Larger than any cartridge of the systems Omniboy unpacks.
    TooLarge,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Problem::Broken(why) => write!(f, "That zip file cannot be read: {why}."),
            Problem::NoGame => write!(f, "That zip holds no game Omniboy can play."),
            Problem::Several(n) => {
                write!(f, "That zip holds {n} games. Unpack it and pick one.")
            }
            Problem::TooLargeFor3D => write!(
                f,
                "Games for the 3D handheld are too large to play out of a zip. \
                 Unpack it first."
            ),
            Problem::Password => {
                write!(f, "That zip is locked with a password. Unpack it first.")
            }
            Problem::Packing => write!(
                f,
                "That zip is packed in a way Omniboy cannot unpack. Unpack it \
                 with the program that made it."
            ),
            Problem::TooLarge => write!(
                f,
                "The game in that zip is larger than any cartridge of its kind."
            ),
        }
    }
}

impl std::error::Error for Problem {}

fn problem(e: ZipError) -> Problem {
    match e {
        ZipError::UnsupportedArchive(why) if why == ZipError::PASSWORD_REQUIRED => {
            Problem::Password
        }
        ZipError::InvalidPassword => Problem::Password,
        ZipError::UnsupportedArchive(_) | ZipError::CompressionMethodNotSupported(_) => {
            Problem::Packing
        }
        other => Problem::Broken(other.to_string()),
    }
}

/// True when the file begins the way a zip does. A file that cannot be
/// read is no zip: opening it as a game will say what is wrong.
pub fn is_zip(path: &Path) -> bool {
    let mut start = [0u8; 4];
    File::open(path)
        .and_then(|mut file| file.read_exact(&mut start))
        .is_ok()
        && matches!(&start, b"PK\x03\x04" | b"PK\x05\x06")
}

fn open(path: &Path) -> Result<ZipArchive<BufReader<File>>, Problem> {
    let file = File::open(path).map_err(|e| Problem::Broken(e.to_string()))?;
    ZipArchive::new(BufReader::new(file)).map_err(problem)
}

/// A file's name without the folders before it, and its ending in small
/// letters. Zips made on Windows may use either slash.
fn name_and_ending(full: &str) -> (&str, String) {
    let name = full.rsplit(['/', '\\']).next().unwrap_or(full);
    let ending = match name.rsplit_once('.') {
        Some((_, e)) => e.to_ascii_lowercase(),
        None => String::new(),
    };
    (name, ending)
}

/// Looks through a zip for the one game in it. Nothing is unpacked.
pub fn game_inside(path: &Path) -> Result<Inside, Problem> {
    let archive = open(path)?;
    let mut games = Vec::new();
    let mut for_3d = false;
    for index in 0..archive.len() {
        let entry = archive.by_index_data(index).map_err(problem)?;
        if entry.is_dir() {
            continue;
        }
        let Ok(full) = entry.name() else {
            continue;
        };
        let (name, ending) = name_and_ending(&full);
        // Apple's zip program adds a small hidden file beside each real
        // one, with the same ending.
        if name.starts_with('.') || full.starts_with("__MACOSX") {
            continue;
        }
        if ENDINGS.contains(&ending.as_str()) {
            games.push(Inside {
                name: name.to_string(),
                size: entry.size(),
                crc: entry.crc32(),
                index,
            });
        } else if EXTENSIONS_3D.contains(&ending.as_str()) {
            for_3d = true;
        }
    }
    match games.len() {
        0 if for_3d => Err(Problem::TooLargeFor3D),
        0 => Err(Problem::NoGame),
        1 => Ok(games.remove(0)),
        n => Err(Problem::Several(n)),
    }
}

/// True for a zip worth showing among the games: one that holds a game
/// file, even one Omniboy will not play out of it. Choosing it says why.
pub fn holds_a_game(path: &Path) -> bool {
    is_zip(path) && !matches!(game_inside(path), Err(Problem::NoGame | Problem::Broken(_)))
}

/// What is known about the zips looked into before: whether each holds a
/// game. Looking into a zip means opening it, and for a library of some
/// thousand zips on a slow drive that takes the better part of a minute
/// each time the games are listed. A zip that is as long and as old as it
/// was the last time is not opened again.
#[derive(Default)]
pub struct Known {
    /// For each zip: its length, when it was last changed (seconds), and
    /// whether it holds a game.
    zips: std::collections::HashMap<PathBuf, (u64, u64, bool)>,
    /// The zips asked about since this was read: the others are of
    /// folders no longer listed, and are forgotten when it is written.
    asked: std::collections::HashSet<PathBuf>,
    changed: bool,
}

impl Known {
    /// Reads what an earlier run wrote down. A file that is missing or
    /// makes no sense only means looking into the zips again.
    pub fn read(file: &Path) -> Known {
        let mut known = Known::default();
        for line in std::fs::read_to_string(file).unwrap_or_default().lines() {
            let mut parts = line.splitn(4, '\t');
            let (Some(holds), Some(size), Some(changed), Some(path)) =
                (parts.next(), parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            if let (Ok(size), Ok(changed)) = (size.parse(), changed.parse()) {
                known
                    .zips
                    .insert(PathBuf::from(path), (size, changed, holds == "game"));
            }
        }
        known
    }

    /// True for a zip worth showing among the games, see `holds_a_game`.
    /// `about` is what the folder says about the file.
    pub fn holds_a_game(&mut self, path: &Path, about: Option<&std::fs::Metadata>) -> bool {
        let stamp = about.and_then(|about| {
            let changed = about.modified().ok()?;
            let changed = changed.duration_since(std::time::UNIX_EPOCH).ok()?;
            Some((about.len(), changed.as_secs()))
        });
        let Some((size, changed)) = stamp else {
            return holds_a_game(path);
        };
        self.asked.insert(path.to_path_buf());
        if let Some(&(known_size, known_changed, holds)) = self.zips.get(path)
            && (known_size, known_changed) == (size, changed)
        {
            return holds;
        }
        let holds = holds_a_game(path);
        self.zips.insert(path.to_path_buf(), (size, changed, holds));
        self.changed = true;
        holds
    }

    /// Writes down what was found out, when there is something new.
    /// Failing to is no trouble: the zips are looked into again.
    pub fn write(&mut self, file: &Path) {
        let before = self.zips.len();
        self.zips.retain(|path, _| self.asked.contains(path));
        if !self.changed && self.zips.len() == before {
            return;
        }
        self.changed = false;
        let mut lines: Vec<String> = self
            .zips
            .iter()
            .filter_map(|(path, (size, changed, holds))| {
                // A line for each, so a name that cannot be a line of
                // text is left out and looked into each time.
                let path = path.to_str()?;
                if path.contains(['\n', '\r']) {
                    return None;
                }
                let holds = if *holds { "game" } else { "none" };
                Some(format!("{holds}\t{size}\t{changed}\t{path}\n"))
            })
            .collect();
        lines.sort();
        let unfinished = file.with_extension("tmp");
        if std::fs::write(&unfinished, lines.concat()).is_ok() {
            let _ = std::fs::rename(&unfinished, file);
        }
    }
}

/// Unpacks the game into memory. The zip's own checksum is checked.
pub fn read(path: &Path, inside: &Inside) -> Result<Vec<u8>, Problem> {
    if inside.size > LARGEST {
        return Err(Problem::TooLarge);
    }
    let mut archive = open(path)?;
    let entry = archive.by_index(inside.index).map_err(problem)?;
    let mut game = Vec::with_capacity(inside.size as usize);
    // A zip can state one length and unpack to another, far larger one.
    entry
        .take(LARGEST + 1)
        .read_to_end(&mut game)
        .map_err(|e| match e.kind() {
            // How a game is packed is only looked at when it is unpacked.
            std::io::ErrorKind::Unsupported => Problem::Packing,
            _ => Problem::Broken(e.to_string()),
        })?;
    if game.len() as u64 != inside.size {
        return Err(Problem::Broken(
            "the game in it is not as long as the zip says".into(),
        ));
    }
    Ok(game)
}

/// The unpacked copy of a zipped game for a core that reads the game file
/// by itself: written under `folder` unless it is there from an earlier
/// time.
///
/// The copy is called what the zip is called, because such a core names
/// the save it keeps after the game file: the save then stays the same
/// when the zip is replaced by a newer one, or unpacked by hand under its
/// own name. Each copy sits in a folder named by the game's checksum, so
/// two zips of one name never share a copy. Only the few copies played
/// last are kept; the folder can be emptied at any time.
pub fn unpacked(
    game: &[u8],
    inside: &Inside,
    zip: &Path,
    folder: &Path,
) -> std::io::Result<PathBuf> {
    let stem = zip.file_stem().unwrap_or_default().to_string_lossy();
    let (_, ending) = name_and_ending(&inside.name);
    let home = folder.join(format!("{:08x}", inside.crc));
    let copy = home.join(format!("{stem}.{ending}"));
    let there = std::fs::metadata(&copy).is_ok_and(|m| m.is_file() && m.len() == game.len() as u64);
    if there {
        // Played now: it moves to the front of the queue.
        if let Ok(file) = File::options().write(true).open(&copy) {
            let _ = file.set_modified(std::time::SystemTime::now());
        }
    } else {
        std::fs::create_dir_all(&home)?;
        // Written whole before it gets its name, so a copy cut short by a
        // crash is never taken for the game.
        let part = home.join(format!("{stem}.{ending}.part"));
        std::fs::write(&part, game)?;
        std::fs::rename(&part, &copy)?;
    }
    tidy(folder, &copy);
    Ok(copy)
}

/// True for the name of a folder `unpacked` makes: a checksum in hex.
fn is_checksum(name: &str) -> bool {
    name.len() == 8 && name.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Removes all but the copies played last. `keep` always stays, and so
/// does everything that `unpacked` did not put there.
fn tidy(folder: &Path, keep: &Path) {
    let inside = |folder: &Path| -> Vec<PathBuf> {
        std::fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .collect()
    };
    let name = |path: &Path| {
        path.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    };
    let mut copies = Vec::new();
    for home in inside(folder) {
        if !home.is_dir() || !is_checksum(&name(&home)) {
            continue;
        }
        for path in inside(&home) {
            let (_, ending) = name_and_ending(&name(&path));
            let ours = ENDINGS.contains(&ending.as_str()) || ending == "part";
            let Ok(meta) = std::fs::metadata(&path) else {
                continue;
            };
            if ours && meta.is_file() && path != keep {
                copies.push((meta.modified().unwrap_or(std::time::UNIX_EPOCH), path));
            }
        }
    }
    copies.sort();
    copies.reverse();
    for (_, old) in copies.into_iter().skip(KEPT - 1) {
        let _ = std::fs::remove_file(&old);
        // The folder goes with its last copy. A folder that still holds
        // something stays.
        if let Some(home) = old.parent() {
            let _ = std::fs::remove_dir(home);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::CompressionMethod;
    use zip::write::SimpleFileOptions;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join("omniboy-zipped").join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Writes a zip of these files, packed unless `plain`.
    fn zip_of(path: &Path, files: &[(&str, &[u8])], plain: bool) {
        let mut zip = zip::ZipWriter::new(File::create(path).unwrap());
        let how = SimpleFileOptions::default().compression_method(if plain {
            CompressionMethod::Stored
        } else {
            CompressionMethod::Deflated
        });
        for (name, data) in files {
            zip.start_file(*name, how).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();
    }

    fn game() -> Vec<u8> {
        (0..40_000u32).map(|n| ((n * n) >> 7) as u8).collect()
    }

    #[test]
    fn a_zip_is_looked_into_once_while_it_stays_as_it_is() {
        let dir = folder("known");
        let (with, without) = (dir.join("with.zip"), dir.join("without.zip"));
        zip_of(&with, &[("Yellow.gb", &game())], false);
        zip_of(&without, &[("letter.txt", b"not a game")], false);
        let about = |path: &Path| std::fs::metadata(path).ok();
        let notes = dir.join("zips.txt");

        let mut known = Known::default();
        assert!(known.holds_a_game(&with, about(&with).as_ref()));
        assert!(!known.holds_a_game(&without, about(&without).as_ref()));
        known.write(&notes);
        let written = std::fs::read_to_string(&notes).unwrap();
        assert_eq!(written.lines().count(), 2, "{written}");

        // Something else of the same length and age is put in each one's
        // place. Had the zips been opened again, the answers would turn
        // around: they are the answers written down.
        let swap = |path: &Path, other: &Path| {
            let was = about(path).unwrap();
            let mut bytes = std::fs::read(other).unwrap();
            bytes.resize(was.len() as usize, 0);
            std::fs::write(path, bytes).unwrap();
            let file = File::options().write(true).open(path).unwrap();
            file.set_modified(was.modified().unwrap()).unwrap();
        };
        let kept = std::fs::read(&with).unwrap();
        swap(&with, &without);
        let mut known = Known::read(&notes);
        assert!(known.holds_a_game(&with, about(&with).as_ref()));
        assert!(!known.holds_a_game(&without, about(&without).as_ref()));

        // A zip that has changed since is looked into again.
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        let file = File::options().write(true).open(&with).unwrap();
        file.set_modified(later).unwrap();
        drop(file);
        assert!(!known.holds_a_game(&with, about(&with).as_ref()));
        std::fs::write(&with, kept).unwrap();
        let file = File::options().write(true).open(&with).unwrap();
        file.set_modified(later + std::time::Duration::from_secs(5))
            .unwrap();
        drop(file);
        assert!(known.holds_a_game(&with, about(&with).as_ref()));

        // Without the folder's word on a file, the zip is simply opened.
        assert!(known.holds_a_game(&with, None));

        // What is written is what was asked about in this run: a zip of
        // a folder that is no longer listed is forgotten.
        let mut known = Known::read(&notes);
        assert!(!known.holds_a_game(&without, about(&without).as_ref()));
        known.write(&notes);
        let written = std::fs::read_to_string(&notes).unwrap();
        assert_eq!(written.lines().count(), 1, "{written}");
        assert!(written.starts_with("none\t"), "{written}");
        assert!(written.trim_end().ends_with("without.zip"), "{written}");

        // Notes that make no sense are not believed.
        std::fs::write(&notes, "game\tmany\tlong ago\tx.zip\nnonsense\n").unwrap();
        let mut known = Known::read(&notes);
        assert!(!known.holds_a_game(&without, about(&without).as_ref()));
    }

    #[test]
    fn the_one_game_in_a_zip_is_found_and_unpacked() {
        let dir = folder("one");
        for plain in [false, true] {
            let zip = dir.join(format!("My Game {plain}.zip"));
            zip_of(
                &zip,
                &[
                    ("read me.txt", b"hello"),
                    ("Folder/MY GAME.GBC", &game()),
                    ("__MACOSX/Folder/._MY GAME.GBC", b"junk"),
                    ("Folder/.hidden.gb", b"junk"),
                ],
                plain,
            );
            assert!(is_zip(&zip));
            assert!(holds_a_game(&zip));
            let inside = game_inside(&zip).unwrap();
            assert_eq!(inside.name, "MY GAME.GBC");
            assert_eq!(inside.size, 40_000);
            assert_eq!(read(&zip, &inside).unwrap(), game());
        }
    }

    #[test]
    fn a_zip_that_cannot_be_played_says_why() {
        let dir = folder("why");
        let zip = dir.join("x.zip");

        zip_of(&zip, &[("notes.txt", b"hello")], false);
        assert_eq!(game_inside(&zip), Err(Problem::NoGame));
        assert!(!holds_a_game(&zip));

        zip_of(&zip, &[("a.gba", b"one"), ("b.nds", b"two")], false);
        assert_eq!(game_inside(&zip), Err(Problem::Several(2)));
        assert!(holds_a_game(&zip), "listed, so that choosing it explains");

        zip_of(&zip, &[("big game.cci", b"three")], false);
        assert_eq!(game_inside(&zip), Err(Problem::TooLargeFor3D));

        // No zip at all, a zip cut short, and a missing file.
        std::fs::write(&zip, b"NINTENDO and so on").unwrap();
        assert!(!is_zip(&zip));
        zip_of(&zip, &[("a.gb", &game())], false);
        let whole = std::fs::read(&zip).unwrap();
        std::fs::write(&zip, &whole[..whole.len() / 2]).unwrap();
        assert!(is_zip(&zip));
        assert!(matches!(game_inside(&zip), Err(Problem::Broken(_))));
        assert!(!holds_a_game(&zip));
        assert!(!is_zip(&dir.join("missing.zip")));

        // Every problem has words for the player, with no code names.
        for p in [
            Problem::Broken("why".into()),
            Problem::NoGame,
            Problem::Several(3),
            Problem::TooLargeFor3D,
            Problem::Password,
            Problem::Packing,
            Problem::TooLarge,
        ] {
            let words = p.to_string();
            assert!(
                words.ends_with('.') && !words.contains("Problem"),
                "{words}"
            );
        }
    }

    #[test]
    fn a_damaged_game_in_a_zip_is_not_played() {
        let dir = folder("damaged");
        let zip = dir.join("x.zip");
        zip_of(&zip, &[("a.gb", &game())], true);
        let inside = game_inside(&zip).unwrap();
        // One byte of the game changes: the zip's checksum no longer fits.
        let mut bytes = std::fs::read(&zip).unwrap();
        let at = bytes.len() / 2;
        bytes[at] ^= 0x55;
        std::fs::write(&zip, &bytes).unwrap();
        assert!(matches!(read(&zip, &inside), Err(Problem::Broken(_))));
    }

    #[test]
    fn a_game_packed_in_an_unknown_way_is_not_called_damaged() {
        let dir = folder("packing");
        let zip = dir.join("x.zip");
        zip_of(&zip, &[("a.gb", &game())], true);
        // The zip names how each file is packed in two places: 8 bytes
        // into the file's own header and 10 bytes into its line of the
        // list at the end. 12 is a way of packing Omniboy does not read.
        let mut bytes = std::fs::read(&zip).unwrap();
        let list = bytes
            .windows(4)
            .position(|w| w == b"PK\x01\x02")
            .expect("the list of files");
        assert_eq!(&bytes[..4], b"PK\x03\x04");
        bytes[8] = 12;
        bytes[list + 10] = 12;
        std::fs::write(&zip, &bytes).unwrap();
        let inside = game_inside(&zip).expect("still listed");
        assert_eq!(read(&zip, &inside), Err(Problem::Packing));
    }

    #[test]
    fn an_unpacked_copy_is_made_once_and_old_ones_go() {
        let dir = folder("copies");
        let store = dir.join("unpacked");
        let zip = dir.join("Game.zip");
        zip_of(&zip, &[("inner name.nds", &game())], false);
        let inside = game_inside(&zip).unwrap();
        let data = read(&zip, &inside).unwrap();

        let copy = unpacked(&data, &inside, &zip, &store).unwrap();
        // Called what the zip is called, in a folder of its own.
        assert_eq!(
            copy,
            store.join(format!("{:08x}", inside.crc)).join("Game.nds")
        );
        assert_eq!(std::fs::read(&copy).unwrap(), data);
        // The same game again: the copy is used as it is.
        std::fs::write(&copy, vec![7u8; data.len()]).unwrap();
        assert_eq!(unpacked(&data, &inside, &zip, &store).unwrap(), copy);
        assert_eq!(std::fs::read(&copy).unwrap(), vec![7u8; data.len()]);
        // A copy cut short is written again.
        std::fs::write(&copy, b"short").unwrap();
        unpacked(&data, &inside, &zip, &store).unwrap();
        assert_eq!(std::fs::read(&copy).unwrap(), data);

        // Other games come and go. What is not a copy is left alone.
        std::fs::write(store.join("notes.txt"), b"mine").unwrap();
        std::fs::create_dir_all(store.join("my folder")).unwrap();
        std::fs::write(store.join("my folder/mine.nds"), b"mine").unwrap();
        std::fs::write(copy.with_file_name("notes.txt"), b"mine").unwrap();
        let mut made = vec![copy];
        for n in 0..KEPT as u32 + 2 {
            let other = Inside {
                crc: n,
                ..inside.clone()
            };
            let path = unpacked(&data, &other, &zip, &store).unwrap();
            // Later copies must count as later on every file system.
            let later =
                std::time::SystemTime::now() + std::time::Duration::from_secs(10 * (n as u64 + 1));
            File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(later)
                .unwrap();
            made.push(path);
        }
        let left: Vec<bool> = made.iter().map(|p| p.exists()).collect();
        let kept = left.iter().filter(|there| **there).count();
        assert_eq!(kept, KEPT, "{left:?}");
        assert!(made.last().unwrap().exists(), "the newest stays");
        assert!(!made[0].exists(), "the oldest went");
        assert!(!made[1].exists() && !made[1].parent().unwrap().exists());
        assert!(store.join("notes.txt").exists());
        assert!(store.join("my folder/mine.nds").exists());
        assert!(made[0].with_file_name("notes.txt").exists());
    }
}
