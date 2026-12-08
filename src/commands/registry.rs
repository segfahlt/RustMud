use crate::world::{Direction, HexCoord, PlayerLocation};
use super::{Command, DescribeArg, OHelpQuery, ParseError, MAX_FACTS_CHARS};

// --- Category ---

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Category {
    Movement,
    Items,
    Info,
    Communication,
    Admin,
}

impl Category {
    pub fn label(&self) -> &'static str {
        match self {
            Category::Movement      => "Movement",
            Category::Items         => "Items",
            Category::Info          => "Info",
            Category::Communication => "Communication",
            Category::Admin         => "Admin",
        }
    }
}

// --- CommandDef ---

pub struct CommandDef {
    pub name:           &'static str,
    // Lower number = higher priority. Resolves which command wins when
    // multiple command names share a prefix (e.g. "l" with Look=1, Learn=2 → Look wins).
    pub priority:       u32,
    // Aliases are for shortcuts that cannot be expressed as name prefixes:
    // special characters ("?"), or full alternative words ("exit", "move").
    // Do NOT use aliases as abbreviations — prefix matching + priority handles that.
    pub aliases:        &'static [&'static str],
    // Disruptive commands (shutdown, reboot) are never reached by abbreviation:
    // a stray abbreviation must not take the server down.
    pub full_word_only: bool,
    pub category:       Category,
    pub usage:          &'static str,
    pub description:    &'static str,
    pub parse:          fn(&str) -> Result<Command, ParseError>,
}

fn parse_pref(rest: &str) -> Result<Command, ParseError> {
    let mut words = rest.split_whitespace().map(str::to_string);
    let (name, value) = (words.next(), words.next());
    if words.next().is_some() {
        return Err(ParseError::MissingTarget("Usage: pref [<name> [<value>]]".to_string()));
    }
    Ok(Command::Pref { name, value })
}

fn parse_eventlog(rest: &str) -> Result<Command, ParseError> {
    if rest.is_empty() {
        return Ok(Command::EventLog(20));
    }
    match rest.parse::<usize>() {
        Ok(n) if (1..=crate::events::LOG_SIZE).contains(&n) => Ok(Command::EventLog(n)),
        _ => Err(ParseError::MissingTarget(format!(
            "Give a count from 1 to {}, or nothing for the last 20.", crate::events::LOG_SIZE))),
    }
}

fn parse_describe(rest: &str) -> Result<Command, ParseError> {
    let arg = match rest.to_lowercase().as_str() {
        ""       => DescribeArg::Show,
        "edit"   => DescribeArg::Edit,
        "redo"   => DescribeArg::Redo,
        "retry"  => DescribeArg::Retry,
        "accept" => DescribeArg::Accept,
        "cancel" => DescribeArg::Cancel,
        _ if rest.chars().count() > MAX_FACTS_CHARS => {
            return Err(ParseError::MissingTarget(format!(
                "Keep it to a short list of facts, at most {MAX_FACTS_CHARS} characters.")));
        }
        _        => DescribeArg::Facts(rest.to_string()),
    };
    Ok(Command::Describe(arg))
}

fn target(rest: &str, missing: &str, cmd: fn(String) -> Command) -> Result<Command, ParseError> {
    if rest.is_empty() {
        Err(ParseError::MissingTarget(missing.to_string()))
    } else {
        Ok(cmd(rest.to_string()))
    }
}

fn no_args(rest: &str, name: &str, cmd: Command) -> Result<Command, ParseError> {
    if rest.is_empty() {
        Ok(cmd)
    } else {
        Err(ParseError::MissingTarget(format!("{name} takes no arguments.")))
    }
}

// --- Registry ---

pub struct Registry(Vec<CommandDef>);

impl Registry {
    pub fn build() -> Self {
        Registry(vec![
            CommandDef {
                name: "look", priority: 10, aliases: &[], full_word_only: false,
                category: Category::Info,
                usage: "look [direction | at <thing>]",
                description: "Look around, peek in a direction, or glance at something.",
                parse: parse_look,
            },
            CommandDef {
                name: "examine", priority: 10, aliases: &[], full_word_only: false,
                category: Category::Items,
                usage: "examine <thing>",
                description: "Look closely: what it's made of, condition, contents.",
                parse: parse_examine,
            },
            CommandDef {
                name: "get", priority: 15, aliases: &["take"], full_word_only: false,
                category: Category::Items,
                usage: "get <thing>                        pick up something here\n          \
                        get <thing|all|number> [from] <container>\n          \
                        get <container>.<all|*|number|word>\n  \
                        A number is the one 'look in' shows. With the dot, a word takes every item\n  \
                        whose name contains it.\n  \
                        Examples: get knife, get all from locker, get rifle locker, get locker.3,\n            \
                        get locker.personal",
                description: "Pick up an object, or take things out of a container.",
                parse: parse_get,
            },
            CommandDef {
                name: "drop", priority: 15, aliases: &[], full_word_only: false,
                category: Category::Items,
                usage: "drop <thing>",
                description: "Drop something from your inventory.",
                parse: parse_drop,
            },
            CommandDef {
                name: "read", priority: 15, aliases: &[], full_word_only: false,
                category: Category::Items,
                usage: "read <thing>",
                description: "Read a note, book, or data item.",
                parse: parse_read,
            },
            CommandDef {
                name: "eat", priority: 15, aliases: &[], full_word_only: false,
                category: Category::Items,
                usage: "eat <food>",
                description: "Eat a food item.",
                parse: parse_eat,
            },
            CommandDef {
                name: "drink", priority: 20, aliases: &[], full_word_only: false,
                category: Category::Items,
                usage: "drink <liquid>",
                description: "Drink something.",
                parse: parse_drink,
            },
            CommandDef {
                name: "use", priority: 15, aliases: &[], full_word_only: false,
                category: Category::Items,
                usage: "use <item>",
                description: "Use a consumable item.",
                parse: parse_use_item,
            },
            CommandDef {
                name: "put", priority: 15, aliases: &[], full_word_only: false,
                category: Category::Items,
                usage: "put <item> in <container>",
                description: "Put an item into a container.",
                parse: parse_put_in,
            },
            CommandDef {
                name: "open", priority: 20, aliases: &[], full_word_only: false,
                category: Category::Items,
                usage: "open <container>",
                description: "Open a container, such as your locker.",
                parse: |rest| target(rest, "Open what?", Command::Open),
            },
            CommandDef {
                name: "close", priority: 20, aliases: &[], full_word_only: false,
                category: Category::Items,
                usage: "close <container>",
                description: "Close a container that has a lid.",
                parse: |rest| target(rest, "Close what?", Command::Close),
            },
            CommandDef {
                name: "getfrom", priority: 99, aliases: &[], full_word_only: false,
                category: Category::Items,
                usage: "get <item> from <container>",
                description: "Take an item from a container.",
                parse: parse_get_from,
            },
            CommandDef {
                name: "wield", priority: 15, aliases: &[], full_word_only: false,
                category: Category::Items,
                usage: "wield <weapon>",
                description: "Wield a weapon in your main hand.",
                parse: parse_wield,
            },
            CommandDef {
                name: "wear", priority: 15, aliases: &[], full_word_only: false,
                category: Category::Items,
                usage: "wear <armor>",
                description: "Put on a piece of armor.",
                parse: parse_wear,
            },
            CommandDef {
                name: "remove", priority: 16, aliases: &["unwield", "unequip"], full_word_only: false,
                category: Category::Items,
                usage: "remove <item>",
                description: "Remove a worn or wielded item.",
                parse: parse_remove,
            },
            CommandDef {
                name: "equipment", priority: 10, aliases: &["eq"], full_word_only: false,
                category: Category::Items,
                usage: "equipment",
                description: "Show what you have equipped.",
                parse: |_| Ok(Command::Equipment),
            },
            CommandDef {
                name: "inventory", priority: 10, aliases: &["i", "inv"], full_word_only: false,
                category: Category::Items,
                usage: "inventory",
                description: "List what you are carrying.",
                parse: |_| Ok(Command::Inventory),
            },
            CommandDef {
                name: "wmap", priority: 10, aliases: &["worldmap"], full_word_only: false,
                category: Category::Info,
                usage: "wmap",
                description: "Display the world geological survey map.",
                parse: |_| Ok(Command::WorldMap),
            },
            CommandDef {
                name: "say", priority: 15, aliases: &[], full_word_only: false,
                category: Category::Communication,
                usage: "say <message>",
                description: "Say something to everyone in your location.",
                parse: parse_say,
            },
            CommandDef {
                name: "yell", priority: 15, aliases: &["shout"], full_word_only: false,
                category: Category::Communication,
                usage: "yell <message>",
                description: "Yell something — carries to adjacent areas as well.",
                parse: parse_yell,
            },
            CommandDef {
                name: "whisper", priority: 15, aliases: &[], full_word_only: false,
                category: Category::Communication,
                usage: "whisper <player> <message>",
                description: "Privately say something to a player in your location.",
                parse: parse_whisper,
            },
            CommandDef {
                name: "tell", priority: 15, aliases: &[], full_word_only: false,
                category: Category::Communication,
                usage: "tell <player> <message>",
                description: "Privately message a player anywhere (comm implant).",
                parse: parse_tell,
            },
            CommandDef {
                name: "gossip", priority: 15, aliases: &[], full_word_only: false,
                category: Category::Communication,
                usage: "gossip <message>",
                description: "Chat with every player online, regardless of location.",
                parse: parse_gossip,
            },
            CommandDef {
                name: "ooc", priority: 9, aliases: &[], full_word_only: false,
                category: Category::Communication,
                usage: "ooc <message>",
                description: "Out-of-character chat with every player online.",
                parse: parse_ooc,
            },
            CommandDef {
                name: "faction", priority: 15, aliases: &[], full_word_only: false,
                category: Category::Communication,
                usage: "faction <message>",
                description: "Chat with every online player who shares your faction.",
                parse: parse_faction_chat,
            },
            CommandDef {
                name: "go", priority: 10, aliases: &["move"], full_word_only: false,
                category: Category::Movement,
                usage: "go <direction>",
                description: "Move in a direction.",
                parse: parse_go,
            },
            CommandDef {
                name: "enter", priority: 10, aliases: &[], full_word_only: false,
                category: Category::Movement,
                usage: "enter <direction>",
                description: "Enter a building fixture when a regular exit also exists.",
                parse: parse_enter,
            },
            CommandDef {
                name: "north", priority: 5, aliases: &[], full_word_only: false,
                category: Category::Movement,
                usage: "north",
                description: "Move north.",
                parse: |_| Ok(Command::Go(Direction::North)),
            },
            CommandDef {
                name: "south", priority: 5, aliases: &[], full_word_only: false,
                category: Category::Movement,
                usage: "south",
                description: "Move south.",
                parse: |_| Ok(Command::Go(Direction::South)),
            },
            CommandDef {
                name: "east", priority: 5, aliases: &[], full_word_only: false,
                category: Category::Movement,
                usage: "east",
                description: "Move east.",
                parse: |_| Ok(Command::Go(Direction::East)),
            },
            CommandDef {
                name: "west", priority: 5, aliases: &[], full_word_only: false,
                category: Category::Movement,
                usage: "west",
                description: "Move west.",
                parse: |_| Ok(Command::Go(Direction::West)),
            },
            CommandDef {
                name: "up", priority: 5, aliases: &[], full_word_only: false,
                category: Category::Movement,
                usage: "up",
                description: "Move up.",
                parse: |_| Ok(Command::Go(Direction::Up)),
            },
            CommandDef {
                name: "down", priority: 5, aliases: &[], full_word_only: false,
                category: Category::Movement,
                usage: "down",
                description: "Move down.",
                parse: |_| Ok(Command::Go(Direction::Down)),
            },
            CommandDef {
                name: "northeast", priority: 6, aliases: &["ne"], full_word_only: false,
                category: Category::Movement,
                usage: "northeast",
                description: "Move northeast.",
                parse: |_| Ok(Command::Go(Direction::NorthEast)),
            },
            CommandDef {
                name: "northwest", priority: 6, aliases: &["nw"], full_word_only: false,
                category: Category::Movement,
                usage: "northwest",
                description: "Move northwest.",
                parse: |_| Ok(Command::Go(Direction::NorthWest)),
            },
            CommandDef {
                name: "southeast", priority: 6, aliases: &["se"], full_word_only: false,
                category: Category::Movement,
                usage: "southeast",
                description: "Move southeast.",
                parse: |_| Ok(Command::Go(Direction::SouthEast)),
            },
            CommandDef {
                name: "southwest", priority: 6, aliases: &["sw"], full_word_only: false,
                category: Category::Movement,
                usage: "southwest",
                description: "Move southwest.",
                parse: |_| Ok(Command::Go(Direction::SouthWest)),
            },
            CommandDef {
                name: "help", priority: 10, aliases: &["?"], full_word_only: false,
                category: Category::Info,
                usage: "help [command]",
                description: "Show available commands, or help for a specific command.",
                parse: parse_help,
            },
            CommandDef {
                name: "ohelp", priority: 10, aliases: &[], full_word_only: false,
                category: Category::Info,
                usage: "ohelp | ohelp -list | ohelp <name> | ohelp -desc <text>",
                description: "Object reference: browse and search the object registry.",
                parse: parse_ohelp,
            },
            CommandDef {
                name: "ofind", priority: 10, aliases: &[], full_word_only: false,
                category: Category::Admin,
                usage: "ofind <template_id>",
                description: "Find every instance of a template ID. [Admin|Builder]",
                parse: |rest| {
                    if rest.is_empty() {
                        return Err(ParseError::MissingTarget("ofind requires a template ID.".to_string()));
                    }
                    Ok(Command::OFind(rest.to_string()))
                },
            },
            CommandDef {
                name: "mobgen", priority: 10, aliases: &[], full_word_only: false,
                category: Category::Admin,
                usage: "mobgen | mobgen <q> <r> <area_id>",
                description: "Dry-run mob generation here or at an area. [Admin|Builder]",
                parse: |rest| {
                    if rest.is_empty() {
                        return Ok(Command::MobGen(None));
                    }
                    let parts: Vec<&str> = rest.split_whitespace().collect();
                    if parts.len() != 3 {
                        return Err(ParseError::MissingTarget(
                            "mobgen requires 0 or 3 args: mobgen | mobgen <q> <r> <area_id>".to_string()
                        ));
                    }
                    let q  = parts[0].parse::<i32>().map_err(|_| ParseError::MissingTarget("zone q must be an integer".to_string()))?;
                    let r  = parts[1].parse::<i32>().map_err(|_| ParseError::MissingTarget("zone r must be an integer".to_string()))?;
                    let id = parts[2].parse::<u32>().map_err(|_| ParseError::MissingTarget("area_id must be a non-negative integer".to_string()))?;
                    Ok(Command::MobGen(Some((q, r, id))))
                },
            },
            CommandDef {
                name: "time", priority: 30, aliases: &[], full_word_only: false,
                category: Category::Info,
                usage: "time",
                description: "Show the time of day and the game day.",
                parse: |rest| no_args(rest, "time", Command::Time),
            },
            CommandDef {
                name: "pref", priority: 30, aliases: &[], full_word_only: false,
                category: Category::Info,
                usage: "pref [<name> [<value>]]",
                description: "List your preferences, show one, or change one.",
                parse: parse_pref,
            },
            CommandDef {
                name: "describe", priority: 30, aliases: &[], full_word_only: false,
                category: Category::Info,
                usage: "describe [<facts> | edit | redo | retry | accept | cancel]",
                description: "Show your description, or have a new one written for you.",
                parse: parse_describe,
            },
            CommandDef {
                name: "areainfo", priority: 30, aliases: &[], full_word_only: false,
                category: Category::Admin,
                usage: "areainfo",
                description: "Show this area's evolution and traffic. [Admin|Builder]",
                parse: |rest| no_args(rest, "areainfo", Command::AreaInfo),
            },
            CommandDef {
                name: "eventlog", priority: 30, aliases: &[], full_word_only: false,
                category: Category::Admin,
                usage: "eventlog [count]",
                description: "Show the most recent world events. [Admin]",
                parse: parse_eventlog,
            },
            CommandDef {
                name: "quit", priority: 10, aliases: &["exit"], full_word_only: false,
                category: Category::Info,
                usage: "quit",
                description: "Quit the game.",
                parse: |_| Ok(Command::Quit),
            },
            CommandDef {
                name: "shutdown", priority: 20, aliases: &[], full_word_only: true,
                category: Category::Admin,
                usage: "shutdown",
                description: "Shut down the game and gateway. [Admin]",
                parse: |_| Ok(Command::Shutdown),
            },
            CommandDef {
                name: "reboot", priority: 20, aliases: &[], full_word_only: true,
                category: Category::Admin,
                usage: "reboot [refresh]",
                description: "Restart the game ('refresh' sends all home). [Admin|Dev]",
                parse: parse_reboot,
            },
            CommandDef {
                name: "teleport", priority: 20, aliases: &["goto"], full_word_only: false,
                category: Category::Admin,
                usage: "teleport <room_id>  |  teleport <q> <r> <area_id>",
                description: "Teleport to a room or outdoor area. [Admin]",
                parse: parse_teleport,
            },
        ])
    }

    // Lookup order:
    //   1. Exact name match
    //   2. Exact alias match
    //   3. Prefix match on name — all matches sorted by priority, lowest wins.
    //      Ties (same priority, multiple matches) are a configuration error → AmbiguousCommand.
    pub fn find(&self, verb: &str) -> Result<&CommandDef, ParseError> {
        if let Some(def) = self.0.iter().find(|d| d.name == verb) {
            return Ok(def);
        }
        if let Some(def) = self.0.iter().find(|d| d.aliases.contains(&verb)) {
            return Ok(def);
        }

        let mut matches: Vec<&CommandDef> = self.0.iter()
            .filter(|d| !d.full_word_only && d.name.starts_with(verb))
            .collect();

        match matches.len() {
            0 => Err(ParseError::UnknownCommand(verb.to_string())),
            1 => Ok(matches[0]),
            _ => {
                matches.sort_by_key(|d| d.priority);
                // If the top two share the same priority, neither wins — configuration error.
                if matches[0].priority == matches[1].priority {
                    Err(ParseError::AmbiguousCommand(verb.to_string()))
                } else {
                    Ok(matches[0])
                }
            }
        }
    }

    pub fn all(&self) -> &[CommandDef] {
        &self.0
    }
}

// --- Shared argument helper ---

// Matches input to a Direction. Resolution order:
// 1. Exact full-name match ("north", "northeast", etc.)
// 2. Canonical single/dual-char alias ("n", "ne", "nw", "s", "se", "sw", "e", "w", "u", "d")
// 3. Unambiguous prefix of a full name — only if exactly one full name starts with input.
pub fn prefix_match_direction(input: &str) -> Option<Direction> {
    const DIRS: &[(&str, Direction)] = &[
        ("north",     Direction::North),
        ("northeast", Direction::NorthEast),
        ("northwest", Direction::NorthWest),
        ("south",     Direction::South),
        ("southeast", Direction::SouthEast),
        ("southwest", Direction::SouthWest),
        ("east",      Direction::East),
        ("west",      Direction::West),
        ("up",        Direction::Up),
        ("down",      Direction::Down),
    ];
    if let Some(&(_, dir)) = DIRS.iter().find(|(n, _)| *n == input) {
        return Some(dir);
    }
    let dir = match input {
        "n"  => Direction::North,
        "ne" => Direction::NorthEast,
        "nw" => Direction::NorthWest,
        "s"  => Direction::South,
        "se" => Direction::SouthEast,
        "sw" => Direction::SouthWest,
        "e"  => Direction::East,
        "w"  => Direction::West,
        "u"  => Direction::Up,
        "d"  => Direction::Down,
        _    => {
            let mut iter = DIRS.iter().filter(|(name, _)| name.starts_with(input));
            let first = iter.next()?;
            return if iter.next().is_none() { Some(first.1) } else { None };
        }
    };
    Some(dir)
}

// --- Individual argument parsers ---

fn parse_look(rest: &str) -> Result<Command, ParseError> {
    if rest.is_empty() {
        return Ok(Command::Look(None));
    }
    // `look in <container>`
    if let Some(container) = rest.strip_prefix("in ") {
        let container = container.trim();
        if !container.is_empty() {
            return Ok(Command::LookIn(container.to_string()));
        }
    }
    if rest == "at" {
        return Err(ParseError::MissingTarget("Look at what?".to_string()));
    }
    let target = rest.strip_prefix("at ").unwrap_or(rest).trim();
    if target.is_empty() {
        return Ok(Command::Look(None));
    }
    match prefix_match_direction(target) {
        Some(dir) => Ok(Command::Look(Some(dir))),
        None      => Ok(Command::LookAt(target.to_string())),
    }
}

fn parse_examine(rest: &str) -> Result<Command, ParseError> {
    if rest.is_empty() {
        return Err(ParseError::MissingTarget("Examine what?".to_string()));
    }
    let target = rest.strip_prefix("at ").unwrap_or(rest).trim();
    Ok(Command::Examine(target.to_string()))
}

fn parse_get(rest: &str) -> Result<Command, ParseError> {
    if rest.is_empty() {
        return Err(ParseError::MissingTarget("Get what?".to_string()));
    }
    // `get <item> from <container>` — split on last " from "
    if let Some(pos) = rest.rfind(" from ") {
        let item = rest[..pos].trim().to_string();
        let container = rest[pos + 6..].trim().to_string();
        if !item.is_empty() && !container.is_empty() {
            return Ok(Command::GetFrom { item, container });
        }
    }
    Ok(Command::Get(rest.to_string()))
}

fn parse_drop(rest: &str) -> Result<Command, ParseError> {
    if rest.is_empty() {
        return Err(ParseError::MissingTarget("Drop what?".to_string()));
    }
    Ok(Command::Drop(rest.to_string()))
}

fn parse_read(rest: &str) -> Result<Command, ParseError> {
    if rest.is_empty() {
        return Err(ParseError::MissingTarget("Read what?".to_string()));
    }
    Ok(Command::Read(rest.to_string()))
}

fn parse_eat(rest: &str) -> Result<Command, ParseError> {
    if rest.is_empty() {
        return Err(ParseError::MissingTarget("Eat what?".to_string()));
    }
    Ok(Command::Eat(rest.to_string()))
}

fn parse_drink(rest: &str) -> Result<Command, ParseError> {
    if rest.is_empty() {
        return Err(ParseError::MissingTarget("Drink what?".to_string()));
    }
    Ok(Command::Drink(rest.to_string()))
}

fn parse_use_item(rest: &str) -> Result<Command, ParseError> {
    if rest.is_empty() {
        return Err(ParseError::MissingTarget("Use what?".to_string()));
    }
    Ok(Command::UseItem(rest.to_string()))
}

fn parse_put_in(rest: &str) -> Result<Command, ParseError> {
    if rest.is_empty() {
        return Err(ParseError::MissingTarget("Put what where? Usage: put <item> in <container>".to_string()));
    }
    if let Some(pos) = rest.find(" in ") {
        let item = rest[..pos].trim().to_string();
        let container = rest[pos + 4..].trim().to_string();
        if !item.is_empty() && !container.is_empty() {
            return Ok(Command::PutIn { item, container });
        }
    }
    Err(ParseError::MissingTarget("Put what where? Usage: put <item> in <container>".to_string()))
}

fn parse_get_from(rest: &str) -> Result<Command, ParseError> {
    if rest.is_empty() {
        return Err(ParseError::MissingTarget("Get what from where? Usage: get <item> from <container>".to_string()));
    }
    if let Some(pos) = rest.find(" from ") {
        let item = rest[..pos].trim().to_string();
        let container = rest[pos + 6..].trim().to_string();
        if !item.is_empty() && !container.is_empty() {
            return Ok(Command::GetFrom { item, container });
        }
    }
    Err(ParseError::MissingTarget("Get what from where? Usage: get <item> from <container>".to_string()))
}

fn parse_wield(rest: &str) -> Result<Command, ParseError> {
    if rest.is_empty() {
        return Err(ParseError::MissingTarget("Wield what?".to_string()));
    }
    Ok(Command::Wield(rest.to_string()))
}

fn parse_wear(rest: &str) -> Result<Command, ParseError> {
    if rest.is_empty() {
        return Err(ParseError::MissingTarget("Wear what?".to_string()));
    }
    Ok(Command::Wear(rest.to_string()))
}

fn parse_remove(rest: &str) -> Result<Command, ParseError> {
    if rest.is_empty() {
        return Err(ParseError::MissingTarget("Remove what?".to_string()));
    }
    Ok(Command::Remove(rest.to_string()))
}

fn parse_say(rest: &str) -> Result<Command, ParseError> {
    if rest.is_empty() {
        return Err(ParseError::MissingTarget("Say what?".to_string()));
    }
    Ok(Command::Say(rest.to_string()))
}

fn parse_yell(rest: &str) -> Result<Command, ParseError> {
    if rest.is_empty() {
        return Err(ParseError::MissingTarget("Yell what?".to_string()));
    }
    Ok(Command::Yell(rest.to_string()))
}

fn parse_gossip(rest: &str) -> Result<Command, ParseError> {
    if rest.is_empty() {
        return Err(ParseError::MissingTarget("Gossip what?".to_string()));
    }
    Ok(Command::Gossip(rest.to_string()))
}

fn parse_ooc(rest: &str) -> Result<Command, ParseError> {
    if rest.is_empty() {
        return Err(ParseError::MissingTarget("Say what out-of-character?".to_string()));
    }
    Ok(Command::Ooc(rest.to_string()))
}

fn parse_faction_chat(rest: &str) -> Result<Command, ParseError> {
    if rest.is_empty() {
        return Err(ParseError::MissingTarget("Say what to your faction?".to_string()));
    }
    Ok(Command::FactionChat(rest.to_string()))
}

fn parse_whisper(rest: &str) -> Result<Command, ParseError> {
    let usage = "Usage: whisper <player> <message>";
    let mut parts = rest.splitn(2, ' ');
    let target = parts.next().unwrap_or("").trim();
    let text   = parts.next().unwrap_or("").trim();
    if target.is_empty() || text.is_empty() {
        return Err(ParseError::MissingTarget(usage.to_string()));
    }
    Ok(Command::Whisper { target: target.to_string(), text: text.to_string() })
}

fn parse_tell(rest: &str) -> Result<Command, ParseError> {
    let usage = "Usage: tell <player> <message>";
    let mut parts = rest.splitn(2, ' ');
    let target = parts.next().unwrap_or("").trim();
    let text   = parts.next().unwrap_or("").trim();
    if target.is_empty() || text.is_empty() {
        return Err(ParseError::MissingTarget(usage.to_string()));
    }
    Ok(Command::Tell { target: target.to_string(), text: text.to_string() })
}

fn parse_go(rest: &str) -> Result<Command, ParseError> {
    if rest.is_empty() {
        return Err(ParseError::MissingDirection);
    }
    match prefix_match_direction(rest) {
        Some(dir) => Ok(Command::Go(dir)),
        None      => Err(ParseError::UnknownDirection(rest.to_string())),
    }
}

fn parse_enter(rest: &str) -> Result<Command, ParseError> {
    if rest.is_empty() {
        return Err(ParseError::MissingDirection);
    }
    match prefix_match_direction(rest) {
        Some(dir) => Ok(Command::Enter(dir)),
        None      => Err(ParseError::UnknownDirection(rest.to_string())),
    }
}

fn parse_help(rest: &str) -> Result<Command, ParseError> {
    if rest.is_empty() {
        Ok(Command::Help(None))
    } else {
        Ok(Command::Help(Some(rest.to_string())))
    }
}

fn parse_reboot(rest: &str) -> Result<Command, ParseError> {
    match rest {
        ""        => Ok(Command::Reboot),
        "refresh" => Ok(Command::RebootRefresh),
        _         => Err(ParseError::UnknownCommand(format!("reboot {rest}"))),
    }
}

fn parse_ohelp(rest: &str) -> Result<Command, ParseError> {
    if rest.is_empty() {
        return Ok(Command::OHelp(OHelpQuery::Overview));
    }
    if rest == "-list" {
        return Ok(Command::OHelp(OHelpQuery::List));
    }
    if rest == "-desc" || rest.starts_with("-desc ") {
        let text = rest.strip_prefix("-desc").unwrap_or("").trim();
        if text.is_empty() {
            return Err(ParseError::MissingTarget("ohelp -desc requires search text.".to_string()));
        }
        return Ok(Command::OHelp(OHelpQuery::Desc(text.to_string())));
    }
    Ok(Command::OHelp(OHelpQuery::Search(rest.to_string())))
}

fn parse_teleport(rest: &str) -> Result<Command, ParseError> {
    let parts: Vec<&str> = rest.split_whitespace().collect();
    let usage = "Usage: teleport <room_id>  or  teleport <q> <r> <area_id>";
    match parts.as_slice() {
        [id] => {
            let room_id = id.parse::<u32>()
                .map_err(|_| ParseError::MissingTarget(usage.to_string()))?;
            Ok(Command::Teleport(PlayerLocation::room(room_id)))
        }
        [q, r, area_id] => {
            let q  = q.parse::<i32>()
                .map_err(|_| ParseError::MissingTarget(usage.to_string()))?;
            let r  = r.parse::<i32>()
                .map_err(|_| ParseError::MissingTarget(usage.to_string()))?;
            let id = area_id.parse::<u32>()
                .map_err(|_| ParseError::MissingTarget(usage.to_string()))?;
            Ok(Command::Teleport(PlayerLocation::area(HexCoord::new(q, r), id)))
        }
        _ => Err(ParseError::MissingTarget(usage.to_string())),
    }
}

// --- Tests ---

#[cfg(test)]
mod tests {
    use super::*;

    fn reg() -> Registry { Registry::build() }

    // Helper to build a minimal CommandDef for registry tests.
    fn def(name: &'static str, priority: u32) -> CommandDef {
        CommandDef {
            name, priority, aliases: &[], full_word_only: false,
            category: Category::Info,
            usage: "", description: "",
            parse: |_| Ok(Command::Quit),
        }
    }

    // Every prefix of every command name must resolve to exactly one command.
    // A same-priority tie is a configuration error (see AGENTS.md); this catches
    // it when a new command is added rather than when a player types it.
    #[test]
    fn no_prefix_is_ambiguous() {
        let r = reg();
        let mut ambiguous = Vec::new();
        for d in r.all() {
            for end in 1..=d.name.len() {
                let prefix = &d.name[..end];
                if let Err(ParseError::AmbiguousCommand(_)) = r.find(prefix) {
                    ambiguous.push(prefix.to_string());
                }
            }
        }
        ambiguous.sort();
        ambiguous.dedup();
        assert!(ambiguous.is_empty(), "ambiguous prefixes: {ambiguous:?}");
    }

    #[test]
    fn full_word_only_commands_need_the_full_word() {
        let r = reg();
        for name in ["shutdown", "reboot"] {
            assert_eq!(r.find(name).unwrap().name, name);
            for end in 1..name.len() {
                let prefix = &name[..end];
                if let Ok(d) = r.find(prefix) {
                    assert_ne!(d.name, name, "'{prefix}' must not resolve to {name}");
                }
            }
        }
    }

    // --- exact matches ---
    #[test] fn find_exact_name()  { assert_eq!(reg().find("look").unwrap().name, "look"); }
    #[test] fn find_exact_alias() { assert_eq!(reg().find("?").unwrap().name,    "help"); }
    #[test] fn find_exit_alias()  { assert_eq!(reg().find("exit").unwrap().name, "quit"); }
    #[test] fn find_move_alias()  { assert_eq!(reg().find("move").unwrap().name, "go"); }
    #[test] fn find_i_alias()     { assert_eq!(reg().find("i").unwrap().name,    "inventory"); }
    #[test] fn find_inv_alias()   { assert_eq!(reg().find("inv").unwrap().name,  "inventory"); }
    #[test] fn find_take_alias()  { assert_eq!(reg().find("take").unwrap().name, "get"); }

    // --- prefix → unique match ---
    #[test] fn find_prefix_look()      { assert_eq!(reg().find("lo").unwrap().name,  "look"); }
    #[test] fn find_prefix_quit()      { assert_eq!(reg().find("qu").unwrap().name,  "quit"); }
    #[test] fn find_prefix_help()      { assert_eq!(reg().find("hel").unwrap().name, "help"); }
    #[test] fn find_prefix_examine()   { assert_eq!(reg().find("ex").unwrap().name,  "examine"); }
    #[test] fn find_prefix_get()       { assert_eq!(reg().find("ge").unwrap().name,  "get"); }
    #[test] fn find_prefix_drop()      { assert_eq!(reg().find("dr").unwrap().name,  "drop"); }
    #[test] fn find_prefix_inventory() { assert_eq!(reg().find("inven").unwrap().name, "inventory"); }

    // --- priority resolution: movement beats same-letter item commands ---
    #[test] fn find_g_resolves_go()    { assert_eq!(reg().find("g").unwrap().name,  "go"); }
    #[test] fn find_d_resolves_down()  { assert_eq!(reg().find("d").unwrap().name,  "down"); }
    #[test] fn find_e_resolves_east()  { assert_eq!(reg().find("e").unwrap().name,  "east"); }

    // --- prefix → single-char (no alias needed) ---
    #[test] fn find_l_resolves_look()  { assert_eq!(reg().find("l").unwrap().name, "look"); }
    #[test] fn find_n_resolves_north() { assert_eq!(reg().find("n").unwrap().name, "north"); }
    #[test] fn find_s_resolves_south() { assert_eq!(reg().find("s").unwrap().name, "south"); }
    #[test] fn find_w_resolves_west()  { assert_eq!(reg().find("w").unwrap().name, "west"); }
    #[test] fn find_h_resolves_help()  { assert_eq!(reg().find("h").unwrap().name, "help"); }
    #[test] fn find_q_resolves_quit()  { assert_eq!(reg().find("q").unwrap().name, "quit"); }

    // --- priority resolution ---
    #[test]
    fn priority_resolves_ambiguous_prefix() {
        let reg = Registry(vec![
            def("look",  1),
            def("learn", 2),
            def("leer",  3),
        ]);
        assert_eq!(reg.find("l").unwrap().name,   "look");   // priority 1 wins
        assert_eq!(reg.find("le").unwrap().name,  "learn");  // priority 2 wins
        assert_eq!(reg.find("lee").unwrap().name, "leer");   // only match
        assert_eq!(reg.find("look").unwrap().name,"look");   // exact name
    }

    // --- same-priority tie → error ---
    #[test]
    fn same_priority_tie_returns_ambiguous_error() {
        let reg = Registry(vec![
            def("look",  1),
            def("learn", 1), // same priority — misconfiguration
        ]);
        assert!(matches!(reg.find("l"), Err(ParseError::AmbiguousCommand(_))));
        // Unambiguous prefix still works even with same priority
        assert_eq!(reg.find("loo").unwrap().name,  "look");
        assert_eq!(reg.find("lea").unwrap().name, "learn");
    }

    // --- unknown ---
    #[test]
    fn find_unknown_returns_error() {
        assert!(matches!(reg().find("fly"), Err(ParseError::UnknownCommand(_))));
    }

    // --- prefix_match_direction ---
    #[test] fn pmdir_full()        { assert_eq!(prefix_match_direction("north"),     Some(Direction::North)); }
    #[test] fn pmdir_single_n()    { assert_eq!(prefix_match_direction("n"),         Some(Direction::North)); }
    #[test] fn pmdir_single_s()    { assert_eq!(prefix_match_direction("s"),         Some(Direction::South)); }
    #[test] fn pmdir_alias_ne()    { assert_eq!(prefix_match_direction("ne"),        Some(Direction::NorthEast)); }
    #[test] fn pmdir_alias_nw()    { assert_eq!(prefix_match_direction("nw"),        Some(Direction::NorthWest)); }
    #[test] fn pmdir_alias_se()    { assert_eq!(prefix_match_direction("se"),        Some(Direction::SouthEast)); }
    #[test] fn pmdir_alias_sw()    { assert_eq!(prefix_match_direction("sw"),        Some(Direction::SouthWest)); }
    #[test] fn pmdir_full_ne()     { assert_eq!(prefix_match_direction("northeast"), Some(Direction::NorthEast)); }
    #[test] fn pmdir_east()        { assert_eq!(prefix_match_direction("e"),         Some(Direction::East)); }
    #[test] fn pmdir_unknown()     { assert_eq!(prefix_match_direction("xyz"),       None); }
    // "no" is ambiguous: north, northeast, northwest all start with "no".
    #[test] fn pmdir_ambiguous_no() { assert_eq!(prefix_match_direction("no"), None); }
}
