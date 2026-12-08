//! Synergy / Barrier / Deskflow / Input Leap compatible modifier remaps.
//!
//! Per outgoing client, map modifier *families* with the same vocabulary those
//! software KVMs use: `shift`, `ctrl`, `alt`, `altgr`, `meta`, `super`, and
//! target `none` to suppress. Example TOML:
//!
//! ```toml
//! key_map = { ctrl = "meta", meta = "ctrl" }
//! ```
//!
//! On Mousehop's wire path, Command / Win / Super are the same Linux Meta +
//! Mod4 family, so `meta` and `super` are aliases for that family.

use std::collections::HashMap;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// Source modifier family in a Synergy-style `key_map` entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModifierKey {
    Shift,
    Ctrl,
    Alt,
    AltGr,
    Meta,
    Super,
}

impl ModifierKey {
    /// Families that share Mousehop's Meta/Mod4 scancodes on the wire.
    pub fn is_meta_family(self) -> bool {
        matches!(self, Self::Meta | Self::Super)
    }

    /// Canonical key used for physical Meta/Super scancodes.
    pub fn canonical(self) -> Self {
        if self.is_meta_family() {
            Self::Meta
        } else {
            self
        }
    }
}

impl fmt::Display for ModifierKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Shift => "shift",
            Self::Ctrl => "ctrl",
            Self::Alt => "alt",
            Self::AltGr => "altgr",
            Self::Meta => "meta",
            Self::Super => "super",
        })
    }
}

impl FromStr for ModifierKey {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "shift" => Ok(Self::Shift),
            "ctrl" | "control" => Ok(Self::Ctrl),
            "alt" => Ok(Self::Alt),
            "altgr" | "alt_gr" => Ok(Self::AltGr),
            "meta" => Ok(Self::Meta),
            "super" | "cmd" | "command" | "win" | "windows" => Ok(Self::Super),
            other => Err(format!("unknown modifier key `{other}`")),
        }
    }
}

/// Destination of a Synergy-style modifier remap (`none` drops the key).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModifierTarget {
    Shift,
    Ctrl,
    Alt,
    AltGr,
    Meta,
    Super,
    None,
}

impl ModifierTarget {
    pub fn as_key(self) -> Option<ModifierKey> {
        match self {
            Self::Shift => Some(ModifierKey::Shift),
            Self::Ctrl => Some(ModifierKey::Ctrl),
            Self::Alt => Some(ModifierKey::Alt),
            Self::AltGr => Some(ModifierKey::AltGr),
            Self::Meta => Some(ModifierKey::Meta),
            Self::Super => Some(ModifierKey::Super),
            Self::None => None,
        }
    }
}

impl fmt::Display for ModifierTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Shift => "shift",
            Self::Ctrl => "ctrl",
            Self::Alt => "alt",
            Self::AltGr => "altgr",
            Self::Meta => "meta",
            Self::Super => "super",
            Self::None => "none",
        })
    }
}

impl FromStr for ModifierTarget {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "none" => Ok(Self::None),
            other => ModifierKey::from_str(other).map(|k| match k {
                ModifierKey::Shift => Self::Shift,
                ModifierKey::Ctrl => Self::Ctrl,
                ModifierKey::Alt => Self::Alt,
                ModifierKey::AltGr => Self::AltGr,
                ModifierKey::Meta => Self::Meta,
                ModifierKey::Super => Self::Super,
            }),
        }
    }
}

impl From<ModifierKey> for ModifierTarget {
    fn from(key: ModifierKey) -> Self {
        match key {
            ModifierKey::Shift => Self::Shift,
            ModifierKey::Ctrl => Self::Ctrl,
            ModifierKey::Alt => Self::Alt,
            ModifierKey::AltGr => Self::AltGr,
            ModifierKey::Meta => Self::Meta,
            ModifierKey::Super => Self::Super,
        }
    }
}

/// Per-client Synergy-compatible modifier remap table.
///
/// Empty map = identity. `meta` and `super` refer to the same physical
/// Mod4/Meta family; conflicting targets for both are rejected by
/// [`Self::normalized`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ClientKeyMap {
    map: HashMap<ModifierKey, ModifierTarget>,
}

impl ClientKeyMap {
    pub fn new(map: HashMap<ModifierKey, ModifierTarget>) -> Self {
        Self { map }
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (ModifierKey, ModifierTarget)> + '_ {
        self.map.iter().map(|(&k, &v)| (k, v))
    }

    /// Legacy `command_as_ctrl = true` example: Meta/Super → Ctrl.
    pub fn command_as_ctrl_example() -> Self {
        let mut map = HashMap::new();
        map.insert(ModifierKey::Meta, ModifierTarget::Ctrl);
        map.insert(ModifierKey::Super, ModifierTarget::Ctrl);
        Self { map }
    }

    /// Whether this map matches the migrated Command-as-Control example
    /// (Meta/Super → Ctrl, nothing else remapped).
    pub fn is_command_as_ctrl_example(&self) -> bool {
        if self.map.is_empty() {
            return false;
        }
        let normalized = match self.clone().normalized() {
            Ok(m) => m,
            Err(_) => return false,
        };
        let expected = Self::command_as_ctrl_example()
            .normalized()
            .expect("example map is valid");
        normalized == expected
    }

    /// Look up the target for a source family, treating `meta`/`super` as
    /// aliases. Missing entries are identity (returned as `Some(source)`);
    /// explicit `none` returns `None` (suppress).
    pub fn resolve(&self, source: ModifierKey) -> Option<ModifierKey> {
        let source = source.canonical();
        let target = self
            .map
            .get(&source)
            .copied()
            .or_else(|| {
                // Accept either meta or super as the configured source name.
                if source == ModifierKey::Meta {
                    self.map.get(&ModifierKey::Super).copied()
                } else {
                    None
                }
            })
            .unwrap_or_else(|| ModifierTarget::from(source));
        target.as_key().map(ModifierKey::canonical)
    }

    /// True when any non-identity remap is configured.
    pub fn is_active(&self) -> bool {
        !self.map.is_empty()
            && self.map.iter().any(|(&src, &dst)| match dst.as_key() {
                None => true,
                Some(dst) => src.canonical() != dst.canonical(),
            })
    }

    /// Drop identity entries and collapse meta/super onto a single source
    /// key. Returns `Err` when `meta` and `super` disagree.
    pub fn normalized(mut self) -> Result<Self, String> {
        let meta = self.map.get(&ModifierKey::Meta).copied();
        let super_ = self.map.get(&ModifierKey::Super).copied();
        match (meta, super_) {
            (Some(a), Some(b))
                if a.as_key().map(ModifierKey::canonical)
                    != b.as_key().map(ModifierKey::canonical) =>
            {
                return Err(format!(
                    "key_map maps meta → {a} and super → {b}, but meta and super are the same key family"
                ));
            }
            (Some(t), Some(_)) => {
                self.map.insert(ModifierKey::Meta, t);
                self.map.insert(ModifierKey::Super, t);
            }
            (Some(t), None) => {
                self.map.insert(ModifierKey::Super, t);
            }
            (None, Some(t)) => {
                self.map.insert(ModifierKey::Meta, t);
            }
            (None, None) => {}
        }

        self.map.retain(|&src, &mut dst| match dst.as_key() {
            None => true,
            Some(dst_key) => src.canonical() != dst_key.canonical(),
        });

        // Keep meta/super paired when either remains after retain.
        if let Some(t) = self
            .map
            .get(&ModifierKey::Meta)
            .copied()
            .or_else(|| self.map.get(&ModifierKey::Super).copied())
        {
            self.map.insert(ModifierKey::Meta, t);
            self.map.insert(ModifierKey::Super, t);
        }

        Ok(self)
    }

    /// Merge legacy `command_as_ctrl` into this map when Meta/Super are unset.
    pub fn with_command_as_ctrl_migration(mut self, command_as_ctrl: bool) -> Self {
        if !command_as_ctrl {
            return self;
        }
        let meta_set =
            self.map.contains_key(&ModifierKey::Meta) || self.map.contains_key(&ModifierKey::Super);
        if !meta_set {
            self.map.insert(ModifierKey::Meta, ModifierTarget::Ctrl);
            self.map.insert(ModifierKey::Super, ModifierTarget::Ctrl);
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swap_round_trips_json() {
        let map = ClientKeyMap::new(HashMap::from([
            (ModifierKey::Ctrl, ModifierTarget::Meta),
            (ModifierKey::Meta, ModifierTarget::Ctrl),
        ]));
        let json = serde_json::to_string(&map).unwrap();
        let decoded: ClientKeyMap = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded.resolve(ModifierKey::Ctrl), Some(ModifierKey::Meta));
        assert_eq!(decoded.resolve(ModifierKey::Meta), Some(ModifierKey::Ctrl));
        assert_eq!(decoded.resolve(ModifierKey::Super), Some(ModifierKey::Ctrl));
    }

    #[test]
    fn command_as_ctrl_migration_fills_meta_super() {
        let map = ClientKeyMap::default().with_command_as_ctrl_migration(true);
        assert!(map.is_command_as_ctrl_example());
        assert_eq!(map.resolve(ModifierKey::Meta), Some(ModifierKey::Ctrl));
        assert_eq!(map.resolve(ModifierKey::Ctrl), Some(ModifierKey::Ctrl));
    }

    #[test]
    fn meta_super_conflict_rejected() {
        let map = ClientKeyMap::new(HashMap::from([
            (ModifierKey::Meta, ModifierTarget::Ctrl),
            (ModifierKey::Super, ModifierTarget::Alt),
        ]));
        assert!(map.normalized().is_err());
    }

    #[test]
    fn none_suppresses() {
        let map = ClientKeyMap::new(HashMap::from([(ModifierKey::Super, ModifierTarget::None)]));
        assert_eq!(map.resolve(ModifierKey::Meta), None);
        assert_eq!(map.resolve(ModifierKey::Ctrl), Some(ModifierKey::Ctrl));
    }
}
