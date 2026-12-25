use std::collections::HashMap;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use super::hex::ExitDestination;
use super::object::{ObjectInstance, ObjectRegistry};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    North,
    South,
    East,
    West,
    Up,
    Down,
    NorthEast,
    NorthWest,
    SouthEast,
    SouthWest,
}

impl Direction {
    pub fn opposite(self) -> Direction {
        match self {
            Direction::North     => Direction::South,
            Direction::South     => Direction::North,
            Direction::East      => Direction::West,
            Direction::West      => Direction::East,
            Direction::Up        => Direction::Down,
            Direction::Down      => Direction::Up,
            Direction::NorthEast => Direction::SouthWest,
            Direction::NorthWest => Direction::SouthEast,
            Direction::SouthEast => Direction::NorthWest,
            Direction::SouthWest => Direction::NorthEast,
        }
    }
}

impl fmt::Display for Direction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Direction::North     => "north",
            Direction::South     => "south",
            Direction::East      => "east",
            Direction::West      => "west",
            Direction::Up        => "up",
            Direction::Down      => "down",
            Direction::NorthEast => "northeast",
            Direction::NorthWest => "northwest",
            Direction::SouthEast => "southeast",
            Direction::SouthWest => "southwest",
        })
    }
}

// FromStr lets us write `"north".parse::<Direction>()`.
// The loader uses this to convert JSON string keys into Direction values.
// Err type is () because callers always substitute their own error context.
impl FromStr for Direction {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "north"     => Ok(Direction::North),
            "south"     => Ok(Direction::South),
            "east"      => Ok(Direction::East),
            "west"      => Ok(Direction::West),
            "up"        => Ok(Direction::Up),
            "down"      => Ok(Direction::Down),
            "northeast" => Ok(Direction::NorthEast),
            "northwest" => Ok(Direction::NorthWest),
            "southeast" => Ok(Direction::SouthEast),
            "southwest" => Ok(Direction::SouthWest),
            _           => Err(()),
        }
    }
}

/// Static NPC shop attached to a room or NPC (`design/economy.md`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Shop {
    #[serde(default = "default_buy_markup")]
    pub buy_markup: f32,
    #[serde(default = "default_sell_markdown")]
    pub sell_markdown: f32,
    #[serde(default)]
    pub inventory: Vec<String>,
    /// True for unattended automated kiosks (e.g. shipboard terminals).
    /// When false, a room shop requires an NPC present to make sales.
    #[serde(default)]
    pub automated: bool,
}

fn default_buy_markup() -> f32 { 1.5 }
fn default_sell_markdown() -> f32 { 0.4 }

impl Shop {
    /// Price a player pays to buy an item from this shop.
    pub fn buy_price(&self, base_value: u32) -> u64 {
        ((base_value.max(1) as f32) * self.buy_markup).ceil().max(1.0) as u64
    }

    /// Price this shop pays when a player sells an item to it.
    pub fn sell_price(&self, base_value: u32) -> u64 {
        ((base_value as f32) * self.sell_markdown).floor() as u64
    }
}

/// A globally registered indoor location: settlement rooms, buildings, dungeons.
/// Rooms are human-authored, identified by a server-assigned sequential ID.
/// Builder sets breadcrumb_zone and breadcrumb_building for location display.
#[derive(Debug)]
pub struct Room {
    pub id:                   u32,
    pub name:                 String,
    pub description:          String,
    pub breadcrumb_zone:      String,
    pub breadcrumb_building:  String,
    pub exits:                HashMap<Direction, ExitDestination>,
    pub objects:              Vec<ObjectInstance>,
    /// Template IDs to spawn when the server starts. Used once during GameState init.
    pub mob_spawns:           Vec<String>,
    /// Optional static NPC vendor shop in this room.
    pub shop:                 Option<Shop>,
    /// True if this room contains a banking terminal (`deposit`/`withdraw`).
    pub bank:                 bool,
}

impl Room {
    /// `unseen` holds ids of hidden objects the viewer has not found.
    pub fn render(&self, registry: &ObjectRegistry, is_admin: bool, mob_lines: &[String],
                  unseen: &std::collections::HashSet<String>) -> String {
        let exits = if self.exits.is_empty() {
            "none".to_string()
        } else {
            let mut dirs: Vec<String> = self.exits.keys().map(|d| d.to_string()).collect();
            dirs.sort();
            dirs.join(", ")
        };

        let crumb = if self.breadcrumb_building.is_empty() {
            format!("{{Y}}[ {} > {} ]{{/}}", self.breadcrumb_zone, self.name)
        } else {
            format!("{{Y}}[ {} > {} > {} ]{{/}}", self.breadcrumb_zone, self.breadcrumb_building, self.name)
        };
        let header = if is_admin {
            format!("{} {{K}}#{}{{/}}", crumb, self.id)
        } else {
            crumb
        };

        let mut out = format!("{}\n{}", header, self.description);

        let mut extras: Vec<&str> = Vec::new();
        for obj in self.objects.iter().filter(|o| !unseen.contains(&o.id)) {
            let line = obj.visible_line(registry);
            if !line.is_empty() {
                extras.push(line);
            }
        }
        let mob_refs: Vec<&str> = mob_lines.iter().map(|s| s.as_str()).collect();
        let all_extras: Vec<&str> = extras.into_iter().chain(mob_refs).collect();
        if !all_extras.is_empty() {
            out.push('\n');
            for line in all_extras {
                out.push('\n');
                out.push_str(line);
            }
        }

        out.push_str(&format!("\n{{c}}Exits:{{/}} {}\n", exits));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direction_from_str_valid() {
        assert_eq!("north".parse::<Direction>().unwrap(),     Direction::North);
        assert_eq!("south".parse::<Direction>().unwrap(),     Direction::South);
        assert_eq!("east".parse::<Direction>().unwrap(),      Direction::East);
        assert_eq!("west".parse::<Direction>().unwrap(),      Direction::West);
        assert_eq!("up".parse::<Direction>().unwrap(),        Direction::Up);
        assert_eq!("down".parse::<Direction>().unwrap(),      Direction::Down);
        assert_eq!("northeast".parse::<Direction>().unwrap(), Direction::NorthEast);
        assert_eq!("northwest".parse::<Direction>().unwrap(), Direction::NorthWest);
        assert_eq!("southeast".parse::<Direction>().unwrap(), Direction::SouthEast);
        assert_eq!("southwest".parse::<Direction>().unwrap(), Direction::SouthWest);
    }

    #[test]
    fn direction_from_str_invalid() {
        assert!("sideways".parse::<Direction>().is_err());
        assert!("North".parse::<Direction>().is_err()); // case-sensitive at this level
        assert!("".parse::<Direction>().is_err());
    }

    fn make_room(id: u32) -> Room {
        Room {
            id,
            name:                "Test Room".to_string(),
            description:         "A plain room.".to_string(),
            breadcrumb_zone:     "Zone".to_string(),
            breadcrumb_building: "Building".to_string(),
            exits:               HashMap::new(),
            objects:             vec![],
            mob_spawns:          vec![],
            shop:                None,
            bank:                false,
        }
    }

    #[test]
    fn render_non_admin_no_id() {
        let room = make_room(7);
        let out = room.render(&HashMap::new(), false, &[], &Default::default());
        assert!(out.contains("Test Room"));
        assert!(!out.contains("#7"));
    }

    #[test]
    fn render_admin_shows_id() {
        let room = make_room(7);
        let out = room.render(&HashMap::new(), true, &[], &Default::default());
        assert!(out.contains("#7"));
    }

    #[test]
    fn render_includes_exits_label() {
        let room = make_room(1);
        let out = room.render(&HashMap::new(), false, &[], &Default::default());
        assert!(out.contains("Exits:"));
    }

    #[test]
    fn direction_display_diagonals() {
        assert_eq!(Direction::NorthEast.to_string(), "northeast");
        assert_eq!(Direction::NorthWest.to_string(), "northwest");
        assert_eq!(Direction::SouthEast.to_string(), "southeast");
        assert_eq!(Direction::SouthWest.to_string(), "southwest");
    }
}
