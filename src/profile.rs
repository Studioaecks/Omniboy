//! Game profiles: how Omniboy recognises a game and spots the bedroom PC.

use serde::Deserialize;

/// Profiles compiled into the binary. They are plain data, see `profiles/`.
const BUILT_IN: &[&str] = &[include_str!("../profiles/yellow.toml")];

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
        for c in &p.pc_on.all {
            anyhow::ensure!(
                c.eq.is_some() != c.bit.is_some(),
                "profile {}: condition at {:#06x} needs exactly one of `eq` or `bit`",
                p.id,
                c.addr
            );
            if let Some(b) = c.bit {
                anyhow::ensure!(b < 8, "profile {}: bit {} is out of range", p.id, b);
            }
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
    /// True when every condition holds. An address the core cannot read
    /// counts as false.
    pub fn holds(&self, read: &dyn Fn(u32) -> Option<u8>) -> bool {
        self.all.iter().all(|c| match read(c.addr) {
            None => false,
            Some(v) => match (c.eq, c.bit) {
                (Some(e), _) => v == e,
                (_, Some(b)) => v & (1 << b) != 0,
                _ => false,
            },
        })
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
        assert!(all.iter().any(|p| p.id == "yellow"));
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
