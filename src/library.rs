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
    Unknown,
}

#[derive(Debug, Clone)]
pub struct RomInfo {
    pub sha1: String,
    pub platform: Platform,
    /// Title from the cartridge header, when the platform has one.
    pub title: Option<String>,
    pub size: usize,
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

pub fn identify(data: &[u8], path: Option<&Path>) -> RomInfo {
    let ext = path
        .and_then(|p| p.extension())
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase());
    let (platform, title) = match ext.as_deref() {
        Some("gba") => (Platform::GameBoyAdvance, gba_title(data)),
        Some("gb") | Some("gbc") | Some("sgb") => (Platform::GameBoy, gb_title(data)),
        Some("nds") => (Platform::DualScreen, ds_title(data)),
        _ => {
            if ds_looks_valid(data) {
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
