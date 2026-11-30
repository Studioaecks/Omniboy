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
    include_str!("../profiles/ruby.toml"),
    include_str!("../profiles/sapphire.toml"),
    include_str!("../profiles/emerald.toml"),
    include_str!("../profiles/firered.toml"),
    include_str!("../profiles/leafgreen.toml"),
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
    /// Conditions that must all hold.
    #[serde(default)]
    pub all: Vec<Condition>,
    /// Groups of conditions. When given, at least one whole group must
    /// hold as well. For a game with more than one possible bedroom.
    #[serde(default)]
    pub any_of: Vec<Vec<Condition>>,
    /// Frames the conditions must hold without a break before they count.
    /// For a game whose PC flickers while it switches on.
    #[serde(default)]
    pub settle: u32,
    /// Button tapped once when the player picks the game's own storage, for
    /// a game that shows a message before its PC menu.
    #[serde(default)]
    pub storage_tap: Option<String>,
}

/// One check against a byte of the game's memory, addressed as the game
/// itself sees it (Game Boy: the 16-bit bus address, Game Boy Advance: the
/// 32-bit one).
#[derive(Debug, Clone, Deserialize)]
pub struct Condition {
    pub addr: u32,
    /// Address of a 32-bit pointer. When given, the byte checked is the one
    /// `addr` bytes past where that pointer points, and the condition is
    /// false while the pointer is empty. For memory a game sets aside only
    /// while one screen is open.
    #[serde(default)]
    pub via: Option<u32>,
    /// Bits of the byte that `eq` looks at. All of them when left out.
    #[serde(default)]
    pub mask: Option<u8>,
    #[serde(default)]
    pub eq: Option<u8>,
    #[serde(default)]
    pub bit: Option<u8>,
    /// True when the byte is lower than this.
    #[serde(default)]
    pub lt: Option<u8>,
    /// True when the byte is any of these.
    #[serde(default)]
    pub one_of: Option<Vec<u8>>,
}

/// Reads a 32-bit pointer the game keeps at `at`. None while it is empty
/// or points below the console's working memory.
pub fn follow(at: u32, read: &dyn Fn(u32) -> Option<u8>) -> Option<u32> {
    let bytes = [read(at)?, read(at + 1)?, read(at + 2)?, read(at + 3)?];
    Some(u32::from_le_bytes(bytes)).filter(|&p| p >= 0x0200_0000)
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
    /// For games that keep the name inside a block of memory belonging to
    /// the naming screen: `text` is where the name sits in that block,
    /// `template` where the block points at the screen's fixed settings
    /// (whose second byte is the letter limit), and `scratch` a few bytes in
    /// the block that the game no longer uses once the screen is up. The
    /// block is at `screen`, or wherever the pointer at `screen_ptr` says.
    #[serde(default)]
    pub text: Option<u32>,
    #[serde(default)]
    pub template: Option<u32>,
    #[serde(default)]
    pub scratch: Option<u32>,
    #[serde(default)]
    pub screen: Option<u32>,
    #[serde(default)]
    pub screen_ptr: Option<u32>,
    /// With `pointer`: address of the game's own letter limit for this name.
    #[serde(default)]
    pub limit: Option<u32>,
    /// With `pointer`: the byte the game shows where the next letter goes.
    #[serde(default)]
    pub cursor: Option<u8>,
    /// Address of the game's own count of entered letters. Not used with
    /// `text`.
    #[serde(default)]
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
        let given = [
            c.eq.is_some(),
            c.bit.is_some(),
            c.lt.is_some(),
            c.one_of.is_some(),
        ]
        .iter()
        .filter(|&&x| x)
        .count();
        anyhow::ensure!(
            given == 1,
            "profile {}: condition at {:#06x} needs exactly one of `eq`, `bit`, `lt` or `one_of`",
            id,
            c.addr
        );
        anyhow::ensure!(
            c.mask.is_none() || c.eq.is_some(),
            "profile {}: `mask` at {:#06x} only goes with `eq`",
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
    conditions.iter().all(|c| {
        let addr = match c.via {
            Some(at) => follow(at, read).map(|p| p.wrapping_add(c.addr)),
            None => Some(c.addr),
        };
        match addr.and_then(read) {
            None => false,
            Some(v) => match (c.eq, c.bit, c.lt, &c.one_of) {
                (Some(e), _, _, _) => v & c.mask.unwrap_or(0xFF) == e,
                (_, Some(b), _, _) => v & (1 << b) != 0,
                (_, _, Some(l), _) => v < l,
                (_, _, _, Some(set)) => set.contains(&v),
                _ => false,
            },
        }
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
            !p.pc_on.all.is_empty() || !p.pc_on.any_of.is_empty(),
            "profile {} has an empty trigger",
            p.id
        );
        check_conditions(&p.id, &p.pc_on.all)?;
        if let Some(b) = &p.pc_on.storage_tap {
            anyhow::ensure!(
                pad::by_name(b).is_some(),
                "profile {}: unknown `storage_tap` button",
                p.id
            );
        }
        for group in &p.pc_on.any_of {
            anyhow::ensure!(!group.is_empty(), "profile {} has an empty group", p.id);
            check_conditions(&p.id, group)?;
        }
        if let Some(t) = &p.typing {
            anyhow::ensure!(
                !t.active.is_empty(),
                "profile {}: typing needs `active` conditions",
                p.id
            );
            check_conditions(&p.id, &t.active)?;
            check_conditions(&p.id, &t.short_when)?;
            let styles = [t.buffer.is_some(), t.pointer.is_some(), t.text.is_some()];
            anyhow::ensure!(
                styles.iter().filter(|&&x| x).count() == 1,
                "profile {}: typing needs exactly one of `buffer`, `pointer` and `text`",
                p.id
            );
            anyhow::ensure!(
                t.text.is_none()
                    || (t.template.is_some()
                        && t.scratch.is_some()
                        && t.redraw.is_some()
                        && t.screen.is_some() != t.screen_ptr.is_some()),
                "profile {}: typing with `text` also needs `template`, `scratch`, `redraw` \
                 and one of `screen` and `screen_ptr`",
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
            && (self.any_of.is_empty() || self.any_of.iter().any(|group| all_hold(group, read)))
    }
}

/// Turns the level "trigger holds" into the event "trigger just became true".
#[derive(Debug, Default)]
pub struct Watcher {
    /// Frames the trigger must hold before it counts as on.
    settle: u32,
    held: u32,
    was: bool,
}

impl Watcher {
    pub fn new(settle: u32) -> Watcher {
        Watcher {
            settle,
            ..Watcher::default()
        }
    }

    /// Call once per emulated frame. Returns true on the rising edge only.
    pub fn update(&mut self, now: bool) -> bool {
        self.held = if now { self.held.saturating_add(1) } else { 0 };
        let on = self.held > self.settle;
        let fired = on && !self.was;
        self.was = on;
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
        assert_eq!(
            ids,
            [
                "yellow",
                "red",
                "blue",
                "gold",
                "silver",
                "crystal",
                "ruby",
                "sapphire",
                "emerald",
                "firered",
                "leafgreen"
            ]
        );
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

    #[test]
    fn a_flickering_pc_counts_only_once_it_stays_on() {
        let mut watcher = Watcher::new(20);
        let mut fired = Vec::new();
        // On for six frames, off for six, three times over, then on for good.
        let flicker = (0..36)
            .map(|f| (f / 6) % 2 == 0)
            .chain((36..120).map(|_| true));
        for (frame, on) in flicker.enumerate() {
            if watcher.update(on) {
                fired.push(frame);
            }
        }
        assert_eq!(fired, [56], "once, twenty frames after it stayed on");
    }

    #[test]
    fn either_bedroom_of_the_third_generation_can_hold_the_pc() {
        let p = Profile::built_in()
            .into_iter()
            .find(|p| p.id == "emerald")
            .unwrap();
        let holds = |m: &HashMap<u32, u8>| p.pc_on.holds(&|a| m.get(&a).copied());
        // Brendan's room with the PC off: picture 0x25A, solid.
        let mut mem = HashMap::from([
            (0x0203732A, 55),
            (0x020324A6, 0x5A),
            (0x020324A7, 0x06),
            (0x020324B6, 0x15),
            (0x020324B7, 0x06),
        ]);
        assert!(!holds(&mem));
        // Switched on: picture 0x27F, solid.
        mem.insert(0x020324A6, 0x7F);
        mem.insert(0x020324A7, 0x0E);
        assert!(holds(&mem));
        // The same square in another room means nothing.
        mem.insert(0x0203732A, 56);
        assert!(!holds(&mem));
        // May's room has its PC on the other side.
        mem.insert(0x0203732A, 57);
        assert!(!holds(&mem));
        mem.insert(0x020324B6, 0x7E);
        mem.insert(0x020324B7, 0x3E);
        assert!(holds(&mem), "height bits of the square do not matter");
    }

    #[test]
    fn leftovers_of_a_naming_screen_do_not_count_as_one() {
        for id in ["red", "blue", "yellow"] {
            let p = Profile::built_in()
                .into_iter()
                .find(|p| p.id == id)
                .unwrap();
            let typing = p.typing.unwrap();
            let flags = if id == "yellow" { 0xD72F } else { 0xD730 };
            // What a real game was seen to hold while "turned on the PC!"
            // prints: menu values left by the naming screen, and the
            // no-delay flag that any printing text sets.
            let mut mem: HashMap<u32, u8> =
                HashMap::from([(0xCC28, 7), (0xCC29, 0xFF), (0xCC24, 3), (flags, 0x40)]);
            assert!(!typing.is_active(&|a| mem.get(&a).copied()), "{id}");
            // With the letter grid on screen it is the naming screen.
            mem.extend([(0xC480, 0x9A), (0xC482, 0x9B), (0xC4B6, 0xF0)]);
            assert!(typing.is_active(&|a| mem.get(&a).copied()), "{id}");
        }
    }
}
