//! Recognising the game file the player brings.

use crate::profile::Profile;
use sha1::{Digest, Sha1};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Platform {
    GameBoy,
    GameBoyAdvance,
    /// The dual-screen handheld that followed the Game Boy Advance.
    DualScreen,
    /// The dual-screen handheld with the 3D upper screen.
    DualScreen3D,
    Unknown,
}

#[derive(Debug, Clone)]
pub struct RomInfo {
    pub sha1: String,
    pub platform: Platform,
    /// Title from the cartridge header, when the platform has one.
    pub title: Option<String>,
    pub size: usize,
    /// The game file is still scrambled the way the cartridge stores it.
    /// No core can run it like that.
    pub locked: bool,
}

/// How sure Omniboy is that a profile fits the game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Match {
    /// The file is byte-identical to a known clean dump.
    Exact,
    /// Only the header title matches: another revision, or a modified game.
    TitleOnly,
}

pub fn sha1_hex(data: &[u8]) -> String {
    let digest = Sha1::digest(data);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// How much of a large game file `read_game` keeps: enough for every header
/// Omniboy looks at.
const HEAD: u64 = 1 << 20;

/// File endings of games for the 3D dual-screen handheld.
pub const EXTENSIONS_3D: [&str; 7] = ["3ds", "cci", "cxi", "3dsx", "zcci", "zcxi", "z3dsx"];

fn has_3d_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS_3D.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// Reads a game file for `identify` and for the core. Games for the 3D
/// handheld run to gigabytes and their core reads the file itself, so of
/// those only the first part is read.
pub fn read_game(path: &Path) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut head = Vec::new();
    file.by_ref().take(0x200).read_to_end(&mut head)?;
    if has_3d_extension(path) || is_3d(&head) {
        file.by_ref().take(HEAD - 0x200).read_to_end(&mut head)?;
    } else {
        file.read_to_end(&mut head)?;
    }
    Ok(head)
}

/// A cartridge image ("NCSD"), a single program ("NCCH"), a homebrew
/// program ("3DSX"), or one of those packed smaller ("Z3DS"), of the 3D
/// handheld. A packed file's title cannot be read without unpacking it.
fn is_3d(data: &[u8]) -> bool {
    matches!(data.get(0x100..0x104), Some(b"NCSD") | Some(b"NCCH"))
        || data.starts_with(b"3DSX")
        || data.starts_with(b"Z3DS")
}

/// Where the program header ("NCCH") starts in a file of the 3D handheld.
fn program_header_3d(data: &[u8]) -> Option<usize> {
    match data.get(0x100..0x104)? {
        b"NCCH" => Some(0),
        b"NCSD" => {
            // A cartridge image lists its parts from 0x120 on, each as a
            // start and a length in 512-byte units. The game is the first.
            let raw = data.get(0x120..0x124)?;
            let start = u32::from_le_bytes(raw.try_into().ok()?) as usize * 0x200;
            (data.get(start + 0x100..start + 0x104)? == b"NCCH").then_some(start)
        }
        _ => None,
    }
}

/// The product code of a 3D handheld game, for example "CTR-P-EKJA". It
/// names one exact game and region.
fn title_3d(data: &[u8]) -> Option<String> {
    let at = program_header_3d(data)?;
    let raw = data.get(at + 0x150..at + 0x160)?;
    let text: String = raw
        .iter()
        .take_while(|&&b| b != 0 && b < 0x80)
        .map(|&b| b as char)
        .collect();
    let text = text.trim().to_string();
    (!text.is_empty()).then_some(text)
}

/// True when the game's contents are still scrambled. The program header
/// says so itself: bit 2 of its eighth flag byte means "not scrambled".
fn locked_3d(data: &[u8]) -> bool {
    program_header_3d(data)
        .and_then(|at| data.get(at + 0x18F))
        .is_some_and(|flags| flags & 0x04 == 0)
}

/// True when the file at `path` is a game for the 3D handheld that is
/// still encrypted. Only the start of the file is read, and a file that
/// cannot be read counts as not locked: starting it will say what is wrong.
pub fn is_locked(path: &Path) -> bool {
    use std::io::Read;
    if !has_3d_extension(path) {
        return false;
    }
    let mut head = Vec::new();
    match std::fs::File::open(path) {
        Ok(file) => {
            let _ = file.take(HEAD).read_to_end(&mut head);
            locked_3d(&head)
        }
        Err(_) => false,
    }
}

/// Works out what a game file is. `data` is the file as `read_game` gives
/// it: for games of the 3D handheld only the first part, so their `sha1`
/// covers that part and `size` is not the file's.
pub fn identify(data: &[u8], path: Option<&Path>) -> RomInfo {
    let ext = path
        .and_then(|p| p.extension())
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    let (platform, title) = match ext.as_deref() {
        Some("gba") => (Platform::GameBoyAdvance, gba_title(data)),
        Some("gb") | Some("gbc") | Some("sgb") => (Platform::GameBoy, gb_title(data)),
        Some("nds") => (Platform::DualScreen, ds_title(data)),
        Some(e) if EXTENSIONS_3D.contains(&e) => (Platform::DualScreen3D, title_3d(data)),
        _ => {
            if is_3d(data) {
                (Platform::DualScreen3D, title_3d(data))
            } else if ds_looks_valid(data) {
                (Platform::DualScreen, ds_title(data))
            } else if gba_looks_valid(data) {
                (Platform::GameBoyAdvance, gba_title(data))
            } else if gb_header_checksum_ok(data) {
                (Platform::GameBoy, gb_title(data))
            } else {
                (Platform::Unknown, None)
            }
        }
    };
    RomInfo {
        sha1: sha1_hex(data),
        locked: platform == Platform::DualScreen3D && locked_3d(data),
        platform,
        title,
        size: data.len(),
    }
}

/// Game Boy header title: 0x134..0x144, padded with zeros. On Color
/// cartridges the last bytes hold a manufacturer code and a flag instead.
fn gb_title(data: &[u8]) -> Option<String> {
    let raw = data.get(0x134..0x144)?;
    let text: String = raw
        .iter()
        .take_while(|&&b| b != 0 && b < 0x80)
        .map(|&b| b as char)
        .collect();
    let text = text.trim().to_string();
    (!text.is_empty()).then_some(text)
}

fn gb_header_checksum_ok(data: &[u8]) -> bool {
    let Some(header) = data.get(0x134..0x14D) else {
        return false;
    };
    let sum = header
        .iter()
        .fold(0u8, |x, &b| x.wrapping_sub(b).wrapping_sub(1));
    data.get(0x14D) == Some(&sum)
}

/// Game Boy Advance header: a 12-character title at 0xA0 and a 4-character
/// game code right after it. The two are joined, so a profile can name one
/// exact game and language, for example "POKEMON EMERBPEE".
fn gba_title(data: &[u8]) -> Option<String> {
    let raw = data.get(0xA0..0xB0)?;
    let text: String = raw
        .iter()
        .filter(|&&b| b != 0 && b < 0x80)
        .map(|&b| b as char)
        .collect();
    (!text.is_empty()).then_some(text)
}

/// Dual-screen header: a 12-character title at 0x00 and a 4-character game
/// code right after it, joined like the Game Boy Advance ones, for example
/// "POKEMON PL" and "CPUE" as "POKEMON PLCPUE".
fn ds_title(data: &[u8]) -> Option<String> {
    let raw = data.get(0x00..0x10)?;
    let text: String = raw
        .iter()
        .filter(|&&b| b != 0 && b < 0x80)
        .map(|&b| b as char)
        .collect();
    (!text.is_empty()).then_some(text)
}

fn ds_looks_valid(data: &[u8]) -> bool {
    // Every dual-screen header carries the same logo, whose checksum
    // 0xCF56 is stored at 0x15C.
    data.len() >= 0x200 && data[0x15C] == 0x56 && data[0x15D] == 0xCF
}

fn gba_looks_valid(data: &[u8]) -> bool {
    // Fixed value 0x96 at 0xB2 in every Game Boy Advance header.
    data.len() >= 0xC0 && data[0xB2] == 0x96
}

/// Finds the profile for a game. An exact hash match wins over a title match.
pub fn find_profile<'a>(info: &RomInfo, profiles: &'a [Profile]) -> Option<(&'a Profile, Match)> {
    if let Some(p) = profiles
        .iter()
        .find(|p| p.sha1.iter().any(|h| h.eq_ignore_ascii_case(&info.sha1)))
    {
        return Some((p, Match::Exact));
    }
    let title = info.title.as_deref()?;
    profiles
        .iter()
        .find(|p| {
            // Newer cartridges put a four-letter maker code right after
            // the title, so the profile's title only has to be the start.
            p.header_title
                .as_deref()
                .is_some_and(|t| title.starts_with(t))
        })
        .map(|p| (p, Match::TitleOnly))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_gb(title: &str) -> Vec<u8> {
        let mut rom = vec![0u8; 0x8000];
        rom[0x134..0x134 + title.len()].copy_from_slice(title.as_bytes());
        let sum = rom[0x134..0x14D]
            .iter()
            .fold(0u8, |x, &b| x.wrapping_sub(b).wrapping_sub(1));
        rom[0x14D] = sum;
        rom
    }

    /// A made-up cartridge image of the 3D handheld: only the headers.
    fn fake_3d(open: bool) -> Vec<u8> {
        let mut rom = vec![0u8; 0x4200];
        rom[0x100..0x104].copy_from_slice(b"NCSD");
        rom[0x120..0x124].copy_from_slice(&0x20u32.to_le_bytes());
        rom[0x4100..0x4104].copy_from_slice(b"NCCH");
        rom[0x4150..0x415A].copy_from_slice(b"CTR-P-TEST");
        rom[0x418F] = if open { 0x04 } else { 0x00 };
        rom
    }

    #[test]
    fn games_of_the_3d_handheld_are_recognised() {
        let info = identify(&fake_3d(true), None);
        assert_eq!(info.platform, Platform::DualScreen3D);
        assert_eq!(info.title.as_deref(), Some("CTR-P-TEST"));
        assert!(!info.locked);
        assert!(identify(&fake_3d(false), Some(Path::new("x.cci"))).locked);
        let homebrew = identify(b"3DSX and so on", Some(Path::new("x.3dsx")));
        assert_eq!(homebrew.platform, Platform::DualScreen3D);
        assert!(!homebrew.locked);
    }

    #[test]
    fn an_encrypted_copy_is_spotted_from_its_file() {
        let dir = std::env::temp_dir().join(format!("omniboy-locked-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let write = |name: &str, data: &[u8]| {
            let file = dir.join(name);
            std::fs::write(&file, data).unwrap();
            file
        };
        assert!(is_locked(&write("locked.cci", &fake_3d(false))));
        assert!(!is_locked(&write("open.cci", &fake_3d(true))));
        // Only games of the 3D handheld are looked at.
        assert!(!is_locked(&write("locked.gba", &fake_3d(false))));
        assert!(!is_locked(&dir.join("missing.cci")));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn only_the_start_of_a_large_3d_game_is_read() {
        let dir = std::env::temp_dir().join(format!("omniboy-lib-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("big.cci");
        let mut rom = fake_3d(true);
        rom.resize(3 << 20, 0);
        std::fs::write(&file, &rom).unwrap();
        assert_eq!(read_game(&file).unwrap().len(), 1 << 20);
        let small = dir.join("small.gb");
        std::fs::write(&small, [1u8; 300]).unwrap();
        assert_eq!(read_game(&small).unwrap().len(), 300);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn sha1_of_known_input() {
        assert_eq!(sha1_hex(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
    }

    #[test]
    fn reads_game_boy_title_without_extension() {
        let info = identify(&fake_gb("HOMEBREW"), None);
        assert_eq!(info.platform, Platform::GameBoy);
        assert_eq!(info.title.as_deref(), Some("HOMEBREW"));
    }

    #[test]
    fn unknown_hash_falls_back_to_title() {
        let profiles = Profile::built_in();
        let info = identify(&fake_gb("POKEMON YELLOW"), Some(Path::new("x.gbc")));
        let (p, m) = find_profile(&info, &profiles).unwrap();
        assert_eq!((p.id.as_str(), m), ("yellow", Match::TitleOnly));
    }

    #[test]
    fn title_followed_by_a_maker_code_still_matches() {
        let profiles = Profile::built_in();
        let info = identify(&fake_gb("POKEMON_GLDAAUE"), Some(Path::new("x.gbc")));
        let (p, m) = find_profile(&info, &profiles).unwrap();
        assert_eq!((p.id.as_str(), m), ("gold", Match::TitleOnly));
    }

    #[test]
    fn unrelated_game_has_no_profile() {
        let profiles = Profile::built_in();
        let info = identify(&fake_gb("HOMEBREW"), Some(Path::new("x.gb")));
        assert!(find_profile(&info, &profiles).is_none());
    }

    #[test]
    fn advance_games_are_matched_by_title_and_game_code() {
        let mut rom = vec![0u8; 0x200];
        rom[3] = 0xEA;
        rom[0xA0..0xB0].copy_from_slice(b"POKEMON EMERBPEE");
        rom[0xB2] = 0x96;
        let profiles = Profile::built_in();
        let info = identify(&rom, None);
        assert_eq!(info.platform, Platform::GameBoyAdvance);
        let (p, how) = find_profile(&info, &profiles).unwrap();
        assert_eq!((p.id.as_str(), how), ("emerald", Match::TitleOnly));
        // The German game keeps its memory elsewhere, so it gets no profile.
        rom[0xA0..0xB0].copy_from_slice(b"POKEMON EMERBPED");
        assert!(find_profile(&identify(&rom, None), &profiles).is_none());
    }
}
