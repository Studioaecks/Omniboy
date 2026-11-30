//! Game profiles: how Omniboy recognises a game and spots the bedroom PC.

use crate::retro::pad;
use serde::Deserialize;

/// Profiles compiled into the binary. They are plain data, see `profiles/`.
const BUILT_IN: &[&str] = &[
    include_str!("../profiles/yellow.toml"),
    include_str!("../profiles/red.toml"),
    include_str!("../profiles/blue.toml"),
    include_str!("../profiles/gold.toml"),
    include_str!("../profiles/silver.toml"),
    include_str!("../profiles/crystal.toml"),
];

#[derive(Debug, Clone, Deserialize)]
pub struct Profile {
    pub id: String,
    pub label: String,
    pub platform: String,
    #[serde(default)]
    pub sha1: Vec<String>,
    #[serde(default)]
    pub header_title: Option<String>,
    pub pc_on: Trigger,
    #[serde(default)]
    pub on_return: Option<OnReturn>,
    #[serde(default)]
    pub typing: Option<Typing>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Trigger {
    pub all: Vec<Condition>,
}

/// One check against a byte of the game's memory, addressed as the game
/// itself sees it (for Game Boy: the 16-bit bus address).
#[derive(Debug, Clone, Deserialize)]
pub struct Condition {
    pub addr: u32,
    #[serde(default)]
    pub eq: Option<u8>,
    #[serde(default)]
    pub bit: Option<u8>,
    /// True when the byte is lower than this.
    #[serde(default)]
    pub lt: Option<u8>,
}

/// How the game's naming screen works, so names can be typed on the real
/// keyboard. See `typing.rs`.
#[derive(Debug, Clone, Deserialize)]
pub struct Typing {
    /// Conditions that all hold while the naming screen is open.
    pub active: Vec<Condition>,
    /// Address of the name being entered, for games that keep it in one
    /// fixed place.
    #[serde(default)]
    pub buffer: Option<u32>,
    /// Address of a two-byte pointer to the name being entered, for games
    /// that write the name straight to where it belongs and redraw it every
    /// frame. Exactly one of `buffer` and `pointer` is given.
    #[serde(default)]
    pub pointer: Option<u32>,
    /// With `pointer`: address of the game's own letter limit for this name.
    #[serde(default)]
    pub limit: Option<u32>,
    /// With `pointer`: the byte the game shows where the next letter goes.
    #[serde(default)]
    pub cursor: Option<u8>,
    /// Address of the game's own count of entered letters.
    pub length: u32,
    /// Byte that ends a name.
    pub terminator: u8,
    /// With `buffer`: button that makes the game redraw the name. With the
    /// count at zero it must do nothing else.
    #[serde(default)]
    pub redraw: Option<String>,
    /// Buttons that confirm the name, tapped one after another and
    /// separated by commas.
    pub submit: String,
    /// Most letters a name can have.
    pub max_len: u8,
    /// A shorter limit that applies while `short_when` holds.
    #[serde(default)]
    pub short_len: Option<u8>,
    #[serde(default)]
    pub short_when: Vec<Condition>,
    /// Game character code of "A" and of "a". The alphabet follows in order.
    pub upper: u8,
    pub lower: u8,
    /// Other characters and their codes.
    #[serde(default)]
    pub extra: std::collections::BTreeMap<String, u8>,
}

impl Typing {
    pub fn is_active(&self, read: &dyn Fn(u32) -> Option<u8>) -> bool {
        all_hold(&self.active, read)
    }

    /// The letter limit that applies right now.
    pub fn max_letters(&self, read: &dyn Fn(u32) -> Option<u8>) -> u8 {
        match self.short_len {
            Some(short) if !self.short_when.is_empty() && all_hold(&self.short_when, read) => short,
            _ => self.max_len,
        }
    }

    /// The game's code for a typed character, if it has one.
    pub fn code_for(&self, ch: char) -> Option<u8> {
        match ch {
            'A'..='Z' => Some(self.upper + (ch as u8 - b'A')),
            'a'..='z' => Some(self.lower + (ch as u8 - b'a')),
            _ => self.extra.get(ch.encode_utf8(&mut [0; 4]) as &str).copied(),
        }
    }
}

fn check_conditions(id: &str, conditions: &[Condition]) -> anyhow::Result<()> {
    for c in conditions {
        let given = [c.eq.is_some(), c.bit.is_some(), c.lt.is_some()]
            .iter()
            .filter(|&&x| x)
            .count();
        anyhow::ensure!(
            given == 1,
            "profile {}: condition at {:#06x} needs exactly one of `eq`, `bit` or `lt`",
            id,
            c.addr
        );
        if let Some(b) = c.bit {
            anyhow::ensure!(b < 8, "profile {}: bit {} is out of range", id, b);
        }
    }
    Ok(())
}

/// True when every condition holds. An address the core cannot read counts
/// as false.
pub fn all_hold(conditions: &[Condition], read: &dyn Fn(u32) -> Option<u8>) -> bool {
    conditions.iter().all(|c| match read(c.addr) {
        None => false,
        Some(v) => match (c.eq, c.bit, c.lt) {
            (Some(e), _, _) => v == e,
            (_, Some(b), _) => v & (1 << b) != 0,
            (_, _, Some(l)) => v < l,
            _ => false,
        },
    })
}

#[derive(Debug, Clone, Deserialize)]
pub struct OnReturn {
    pub hold: String,
    #[serde(default = "default_max_frames")]
    pub max_frames: u32,
}

fn default_max_frames() -> u32 {
    600
}

impl Profile {
    pub fn parse(text: &str) -> anyhow::Result<Profile> {
        let p: Profile = toml::from_str(text)?;
        anyhow::ensure!(
            !p.pc_on.all.is_empty(),
            "profile {} has an empty trigger",
            p.id
        );
        check_conditions(&p.id, &p.pc_on.all)?;
        if let Some(t) = &p.typing {
            anyhow::ensure!(
                !t.active.is_empty(),
                "profile {}: typing needs `active` conditions",
                p.id
            );
            check_conditions(&p.id, &t.active)?;
            check_conditions(&p.id, &t.short_when)?;
            anyhow::ensure!(
                t.buffer.is_some() != t.pointer.is_some(),
                "profile {}: typing needs exactly one of `buffer` and `pointer`",
                p.id
            );
            anyhow::ensure!(
                t.submit
                    .split(',')
                    .all(|b| pad::by_name(b.trim()).is_some()),
                "profile {}: typing has an unknown `submit` button",
                p.id
            );
        }
        Ok(p)
    }

    pub fn built_in() -> Vec<Profile> {
        BUILT_IN
            .iter()
            .map(|t| Profile::parse(t).expect("built-in profile is valid"))
            .collect()
    }
}

impl Trigger {
    pub fn holds(&self, read: &dyn Fn(u32) -> Option<u8>) -> bool {
        all_hold(&self.all, read)
    }
}

/// Turns the level "trigger holds" into the event "trigger just became true".
#[derive(Debug, Default)]
pub struct Watcher {
    was: bool,
}

impl Watcher {
    /// Call once per emulated frame. Returns true on the rising edge only.
    pub fn update(&mut self, now: bool) -> bool {
        let fired = now && !self.was;
        self.was = now;
        fired
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn built_in_profiles_parse() {
        let all = Profile::built_in();
        let ids: Vec<&str> = all.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["yellow", "red", "blue", "gold", "silver", "crystal"]);
        // No two profiles may claim the same game.
        let mut hashes: Vec<&String> = all.iter().flat_map(|p| &p.sha1).collect();
        let mut titles: Vec<&String> = all.iter().filter_map(|p| p.header_title.as_ref()).collect();
        let (h, t) = (hashes.len(), titles.len());
        hashes.sort();
        hashes.dedup();
        titles.sort();
        titles.dedup();
        assert_eq!((hashes.len(), titles.len()), (h, t));
    }

    #[test]
    fn yellow_trigger_needs_both_conditions() {
        let p = Profile::built_in()
            .into_iter()
            .find(|p| p.id == "yellow")
            .unwrap();
        let mut mem: HashMap<u32, u8> = HashMap::new();
        let holds = |m: &HashMap<u32, u8>| p.pc_on.holds(&|a| m.get(&a).copied());
        assert!(!holds(&mem), "unreadable memory never triggers");
        mem.insert(0xD35D, 0x26);
        mem.insert(0xCD60, 0);
        assert!(!holds(&mem), "in the room, PC off");
        mem.insert(0xCD60, 0b0010_0000);
        assert!(holds(&mem), "in the room, PC on");
        mem.insert(0xD35D, 0x01);
        assert!(
            !holds(&mem),
            "a PC menu somewhere else is not the bedroom PC"
        );
    }

    #[test]
    fn crystal_trigger_needs_the_house_pc_menu_in_the_bedroom() {
        let p = Profile::built_in()
            .into_iter()
            .find(|p| p.id == "crystal")
            .unwrap();
        let mut mem: HashMap<u32, u8> = HashMap::from([
            (0xDCB5, 24),
            (0xDCB6, 7),
            (0xCF76, 1),
            (0xCF86, 0x3E),
            (0xCF87, 0x57),
        ]);
        let holds = |m: &HashMap<u32, u8>| p.pc_on.holds(&|a| m.get(&a).copied());
        assert!(holds(&mem));
        mem.insert(0xCF86, 0x00);
        assert!(!holds(&mem), "another menu is open");
        mem.insert(0xCF86, 0x3E);
        mem.insert(0xCF76, 0);
        assert!(!holds(&mem), "the same menu reached from a shop PC");
        mem.insert(0xCF76, 1);
        mem.insert(0xDCB6, 3);
        assert!(!holds(&mem), "another room");
    }

    #[test]
    fn watcher_fires_once_per_rising_edge() {
        let mut w = Watcher::default();
        let seen: Vec<bool> = [false, true, true, false, true]
            .iter()
            .map(|&b| w.update(b))
            .collect();
        assert_eq!(seen, [false, true, false, false, true]);
    }

    #[test]
    fn rejects_condition_with_both_or_neither() {
        let bad = r#"
            id = "x"
            label = "x"
            platform = "gb"
            [pc_on]
            all = [ { addr = 1 } ]
        "#;
        assert!(Profile::parse(bad).is_err());
    }
}
