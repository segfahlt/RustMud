use serde::{Deserialize, Serialize};

/// Player-facing faction standing. Distinct from `MonsterTemplate.faction`
/// (a free-form aggro grouping for mobs) — this is the Corporate/Colonist
/// political axis from the world lore. See memory/lore_world.md.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Faction {
    #[default]
    Colonist,
    Corporate,
}

impl Faction {
    pub fn label(&self) -> &'static str {
        match self {
            Faction::Colonist  => "Colonist",
            Faction::Corporate => "Corporate",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_colonist() {
        assert_eq!(Faction::default(), Faction::Colonist);
    }

    #[test]
    fn label_colonist() {
        assert_eq!(Faction::Colonist.label(), "Colonist");
    }

    #[test]
    fn label_corporate() {
        assert_eq!(Faction::Corporate.label(), "Corporate");
    }
}
