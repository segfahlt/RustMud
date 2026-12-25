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
    /// The longer explanation `help <command>` gives after the description.
    pub details:        &'static str,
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

fn parse_stat(rest: &str) -> Result<Command, ParseError> {
    let usage = || ParseError::MissingTarget("Usage: stat <name> raise|lower|lock (for example: stat str lock)".to_string());
    let words: Vec<&str> = rest.split_whitespace().collect();
    let [name, trend] = words.as_slice() else { return Err(usage()) };
    let ability = crate::stats::Ability::parse(name)
        .ok_or_else(|| ParseError::MissingTarget(format!("'{name}' is not a stat: str, dex, con, int, wis or cha.")))?;
    let trend = crate::stats::Trend::parse(trend).ok_or_else(usage)?;
    Ok(Command::Stat { ability, trend })
}

fn parse_group(rest: &str) -> Result<Command, ParseError> {
    let rest = rest.trim().to_lowercase();
    match rest.split_whitespace().collect::<Vec<_>>().as_slice() {
        [] | ["accept"] | ["leave"] | ["invite", _] => Ok(Command::Group(rest)),
        _ => Err(ParseError::MissingTarget("Usage: group, group invite <player>, group accept, group leave".to_string())),
    }
}

fn parse_teach(rest: &str) -> Result<Command, ParseError> {
    let rest = rest.trim().to_lowercase();
    match rest.split_whitespace().collect::<Vec<_>>().as_slice() {
        [] | ["accept"] | ["stop"] | [_, _, ..] => Ok(Command::Teach(rest)),
        _ => Err(ParseError::MissingTarget("Usage: teach <player> <skill>, teach accept, teach stop".to_string())),
    }
}

fn parse_study(rest: &str) -> Result<Command, ParseError> {
    let rest = rest.trim().to_lowercase();
    if rest.split_whitespace().last().is_some_and(|w| w.starts_with('-')) {
        return Err(ParseError::MissingTarget(
            "Usage: study <archive|chip> <skill> [insight] (for example: study archive botany 10)".to_string()));
    }
    Ok(Command::Study(rest))
}

fn parse_skill(rest: &str) -> Result<Command, ParseError> {
    let usage = || ParseError::MissingTarget("Usage: skill <name> raise|lower|lock (for example: skill fab lock)".to_string());
    let (name, trend) = rest.rsplit_once(char::is_whitespace).ok_or_else(usage)?;
    let trend = crate::stats::Trend::parse(trend).ok_or_else(usage)?;
    Ok(Command::Skill { name: name.trim().to_string(), trend })
}

fn parse_skills(rest: &str) -> Result<Command, ParseError> {
    match rest.split_whitespace().count() {
        0 => Ok(Command::Skills(None)),
        1 => Ok(Command::Skills(Some(rest.to_string()))),
        _ => Err(ParseError::MissingTarget("Usage: skills [all|<group>|<era>] (for example: skills combat)".to_string())),
    }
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
                details: "On its own, shows where you are: the place, the people and creatures\n\
                        here, what lies about and the ways out. With a direction, shows what is\n\
                        that way. With 'at', a quick glance at a thing or a person. 'look in'\n\
                        shows what a container holds.\n\
                        Examples: look, look north, look at priya, look in locker\n\
                        See also: examine",
                parse: parse_look,
            },
            CommandDef {
                name: "examine", priority: 10, aliases: &[], full_word_only: false,
                category: Category::Items,
                usage: "examine <thing>",
                description: "Look closely: what it's made of, condition, contents.",
                details: "A close look at something here, something you carry or wear, a person\n\
                        or a creature. Things show what they are made of, their size, weight and\n\
                        condition, and what is inside them if you carry or wear them. People and\n\
                        creatures show what they wear and hold; creatures also show how hurt they\n\
                        are.\n\
                        Examples: examine vest, examine priya, examine locker\n\
                        See also: look",
                parse: parse_examine,
            },
            CommandDef {
                name: "get", priority: 15, aliases: &["take"], full_word_only: false,
                category: Category::Items,
                usage: "get <thing>\n          \
                        get <thing|all|number> [from] <container>\n          \
                        get <container>.<all|*|number|word>",
                description: "Pick up an object, or take things out of a container.",
                details: "Picks up something here, or takes things out of a container you carry,\n\
                        wear or own. With a container, a number is the one 'look in' shows, and\n\
                        'all' takes everything. With the dot, a word takes every item whose name\n\
                        contains it. For a stack, 'get 3 scrap' takes three.\n\
                        Examples: get knife, get all from locker, get locker.3, get locker.personal\n\
                        See also: drop, put, look in",
                parse: parse_get,
            },
            CommandDef {
                name: "drop", priority: 15, aliases: &[], full_word_only: false,
                category: Category::Items,
                usage: "drop <thing>",
                description: "Drop something from your inventory.",
                details: "Puts something you carry down here. For a stack, a number drops only\n\
                        that many. Some things cannot be dropped, such as items bound to you.\n\
                        Examples: drop knife, drop 3 scrap\n\
                        See also: get",
                parse: parse_drop,
            },
            CommandDef {
                name: "read", priority: 15, aliases: &[], full_word_only: false,
                category: Category::Items,
                usage: "read <thing>",
                description: "Read a note, book, or data item.",
                details: "Reads writing on something you carry or something here: notes, books,\n\
                        data chips, signs.\n\
                        Examples: read note, read sign",
                parse: parse_read,
            },
            CommandDef {
                name: "eat", priority: 15, aliases: &[], full_word_only: false,
                category: Category::Items,
                usage: "eat <food>",
                description: "Eat a food item.",
                details: "Eats food you carry, one at a time from a stack. Some food restores\n\
                        health. Eat, drink and use all work on anything consumable.\n\
                        Example: eat ration\n\
                        See also: drink, use",
                parse: parse_eat,
            },
            CommandDef {
                name: "drink", priority: 20, aliases: &[], full_word_only: false,
                category: Category::Items,
                usage: "drink <liquid>",
                description: "Drink something.",
                details: "Drinks something you carry. Some drinks restore health. Eat, drink and\n\
                        use all work on anything consumable.\n\
                        Example: drink water\n\
                        See also: eat, use",
                parse: parse_drink,
            },
            CommandDef {
                name: "use", priority: 15, aliases: &[], full_word_only: false,
                category: Category::Items,
                usage: "use <item>",
                description: "Use a consumable item.",
                details: "Uses up a consumable you carry, such as a stimpak or a medical kit. Some\n\
                        restore health. Eat, drink and use all work on anything consumable.\n\
                        Example: use stimpak\n\
                        See also: eat, drink",
                parse: parse_use_item,
            },
            CommandDef {
                name: "put", priority: 15, aliases: &[], full_word_only: false,
                category: Category::Items,
                usage: "put <item> in <container>",
                description: "Put an item into a container.",
                details: "Puts something you carry into a container you carry, wear or own, such\n\
                        as your locker or a backpack on your back. The container must be open and\n\
                        have room. Stacks join the same kind already inside.\n\
                        Examples: put knife in bag, put ration in locker\n\
                        See also: get, look in, open",
                parse: parse_put_in,
            },
            CommandDef {
                name: "open", priority: 20, aliases: &[], full_word_only: false,
                category: Category::Items,
                usage: "open <container>",
                description: "Open a container, such as your locker.",
                details: "Opens a container with a lid and shows what is inside. Your personal\n\
                        locker opens to your transit ID. A container without a lid is always\n\
                        open; opening it just shows what it holds.\n\
                        Examples: open locker, open pack\n\
                        See also: close, look in",
                parse: |rest| target(rest, "Open what?", Command::Open),
            },
            CommandDef {
                name: "close", priority: 20, aliases: &[], full_word_only: false,
                category: Category::Items,
                usage: "close <container>",
                description: "Close a container that has a lid.",
                details: "Closes a container with a lid. Nothing can be put in or taken out of a\n\
                        closed container, and what is inside cannot be seen.\n\
                        Example: close locker\n\
                        See also: open",
                parse: |rest| target(rest, "Close what?", Command::Close),
            },
            CommandDef {
                name: "getfrom", priority: 99, aliases: &[], full_word_only: false,
                category: Category::Items,
                usage: "get <item> from <container>",
                description: "Take an item from a container.",
                details: "The same as 'get <item> from <container>'; see 'help get'.\n\
                        See also: get",
                parse: parse_get_from,
            },
            CommandDef {
                name: "wield", priority: 15, aliases: &[], full_word_only: false,
                category: Category::Items,
                usage: "wield <weapon>",
                description: "Wield a weapon in your main hand.",
                details: "Takes a weapon you carry into your main hand. A two-handed weapon also\n\
                        needs your off hand free. 'equip' does the same for a weapon.\n\
                        Example: wield machete\n\
                        See also: equip, remove",
                parse: parse_wield,
            },
            CommandDef {
                name: "equip", priority: 15, aliases: &["wear"], full_word_only: false,
                category: Category::Items,
                usage: "equip <item>",
                description: "Put on clothing, jewellery or a pack, or wield a weapon.",
                details: "Puts on something you carry: clothing on your head, neck, torso, back,\n\
                        waist, hands, legs or feet; a ring on either ring finger; a shield or a\n\
                        lantern in your off hand. A weapon is wielded instead. Each place holds\n\
                        one thing, so take off what is there first. A worn pack or pouch can\n\
                        still be used with put and get.\n\
                        Examples: equip boots, wear ring, equip backpack, equip pistol\n\
                        See also: remove, equipment, wield",
                parse: parse_equip,
            },
            CommandDef {
                name: "remove", priority: 16, aliases: &["unwield", "unequip"], full_word_only: false,
                category: Category::Items,
                usage: "remove <item>",
                description: "Remove a worn or wielded item.",
                details: "Takes off something you wear, or lowers a weapon you wield, and puts it\n\
                        back in your inventory.\n\
                        Examples: remove boots, unwield rifle\n\
                        See also: equip, equipment",
                parse: parse_remove,
            },
            CommandDef {
                name: "equipment", priority: 10, aliases: &["eq"], full_word_only: false,
                category: Category::Items,
                usage: "equipment",
                description: "Show what you have equipped.",
                details: "Lists every place something can be worn or held, and what is there now,\n\
                        with its condition.\n\
                        See also: equip, remove, inventory",
                parse: |_| Ok(Command::Equipment),
            },
            CommandDef {
                name: "inventory", priority: 10, aliases: &["i", "inv"], full_word_only: false,
                category: Category::Items,
                usage: "inventory",
                description: "List what you are carrying.",
                details: "Lists what you carry, with each item's condition. Stacks show how many.\n\
                        Worn things are listed by 'equipment' instead.\n\
                        See also: equipment",
                parse: |_| Ok(Command::Inventory),
            },
            CommandDef {
                name: "wmap", priority: 10, aliases: &["worldmap"], full_word_only: false,
                category: Category::Info,
                usage: "wmap",
                description: "Display the world geological survey map.",
                details: "Shows the survey map of the world, with a key to the terrain.\n\
                        See also: look",
                parse: |rest| no_args(rest, "wmap", Command::WorldMap),
            },
            CommandDef {
                name: "talk", priority: 20, aliases: &[], full_word_only: false,
                category: Category::Communication,
                usage: "talk [to] <person> [what you say]",
                description: "Speak to someone, or greet them.",
                details: "On its own, greets the person, and they greet you back. Anything you add\n\
                        is said to them, and they answer the words they know about, the same as\n\
                        ask. Everyone in the room hears both sides.\n\
                        Examples: talk priya, talk to fatima what's for dinner?\n\
                        See also: ask",
                parse: parse_talk,
            },
            CommandDef {
                name: "ask", priority: 20, aliases: &[], full_word_only: false,
                category: Category::Communication,
                usage: "ask <person> [about] <topic>\n          \
                        ask <person> self",
                description: "Ask about something; 'ask <person> self' for their story.",
                details: "The person must be here. A name can be several words, and 'about' is\n\
                        optional. People answer when they hear a word they know about; their\n\
                        greeting says which, and so does the reminder when you greet them again.\n\
                        Ask about anything else and they say so. 'ask <person> self' gets their\n\
                        story, as they would tell it to a stranger. They remember you: when you\n\
                        met, how often you have talked, and what you asked about.\n\
                        Examples: ask priya about the gates, ask gate guard work, ask maren self\n\
                        See also: talk",
                parse: parse_ask,
            },
            CommandDef {
                name: "say", priority: 15, aliases: &[], full_word_only: false,
                category: Category::Communication,
                usage: "say <message>",
                description: "Say something to everyone in your location.",
                details: "Says something to everyone in the same place as you.\n\
                        Example: say Anyone heading north?\n\
                        See also: yell, whisper, tell",
                parse: parse_say,
            },
            CommandDef {
                name: "yell", priority: 15, aliases: &["shout"], full_word_only: false,
                category: Category::Communication,
                usage: "yell <message>",
                description: "Yell something — carries to adjacent areas as well.",
                details: "Yells so everyone in the same place hears it, and outdoors in the\n\
                        neighbouring areas too. Inside a building it carries no further than the\n\
                        room.\n\
                        Example: yell Over here!\n\
                        See also: say",
                parse: parse_yell,
            },
            CommandDef {
                name: "whisper", priority: 15, aliases: &[], full_word_only: false,
                category: Category::Communication,
                usage: "whisper <player> <message>",
                description: "Privately say something to a player in your location.",
                details: "Says something privately to one player in the same place. Use their full\n\
                        name.\n\
                        Example: whisper ash meet me at the gate\n\
                        See also: say, tell",
                parse: parse_whisper,
            },
            CommandDef {
                name: "tell", priority: 15, aliases: &[], full_word_only: false,
                category: Category::Communication,
                usage: "tell <player> <message>",
                description: "Privately message a player anywhere (comm implant).",
                details: "Sends a private message to one player anywhere in the world, through\n\
                        your comm implant. Use their full name.\n\
                        Example: tell ash where are you?\n\
                        See also: whisper, gossip",
                parse: parse_tell,
            },
            CommandDef {
                name: "gossip", priority: 15, aliases: &[], full_word_only: false,
                category: Category::Communication,
                usage: "gossip <message>",
                description: "Chat with every player online, regardless of location.",
                details: "Talks, in character, to every player online, wherever they are.\n\
                        Example: gossip Anyone seen the north gate open today?\n\
                        See also: ooc, faction",
                parse: parse_gossip,
            },
            CommandDef {
                name: "ooc", priority: 9, aliases: &[], full_word_only: false,
                category: Category::Communication,
                usage: "ooc <message>",
                description: "Out-of-character chat with every player online.",
                details: "Out-of-character chat to every player online: for talk about the game\n\
                        itself rather than the story.\n\
                        Example: ooc how do I open my locker?\n\
                        See also: gossip",
                parse: parse_ooc,
            },
            CommandDef {
                name: "faction", priority: 15, aliases: &[], full_word_only: false,
                category: Category::Communication,
                usage: "faction <message>",
                description: "Chat with every online player who shares your faction.",
                details: "Talks to every online player of your own faction, wherever they are.\n\
                        Example: faction Meeting at the Main Hall tonight.\n\
                        See also: gossip",
                parse: parse_faction_chat,
            },
            CommandDef {
                name: "go", priority: 10, aliases: &["move"], full_word_only: false,
                category: Category::Movement,
                usage: "go <direction>",
                description: "Move in a direction.",
                details: "Moves you in a direction. The direction commands do the same with less\n\
                        typing: 'north' or 'n', 'northeast' or 'ne', 'up' or 'u'.\n\
                        Examples: go north, go ne, n\n\
                        See also: enter, look",
                parse: parse_go,
            },
            CommandDef {
                name: "enter", priority: 10, aliases: &[], full_word_only: false,
                category: Category::Movement,
                usage: "enter <direction>",
                description: "Enter a building fixture when a regular exit also exists.",
                details: "Goes into a building from outside when the same direction also has an\n\
                        ordinary path. Without 'enter', that direction takes the path.\n\
                        Example: enter north\n\
                        See also: go",
                parse: parse_enter,
            },
            CommandDef {
                name: "blaze", priority: 20, aliases: &[], full_word_only: false,
                category: Category::Movement,
                usage: "blaze <direction>",
                description: "Forge a new trail outward into the wilderness.",
                details: "From an outdoor area, pushes into unmapped ground in one of the\n\
                        eight horizontal directions (n, s, e, w, ne, nw, se, sw), up to\n\
                        the edge of the zone. Links two-way exits, trains Navigation and\n\
                        Conditioning, and saves the new trail permanently.\n\
                        Examples: blaze north, blaze ne\n\
                        See also: go, look",
                parse: parse_blaze,
            },
            CommandDef {
                name: "north", priority: 5, aliases: &[], full_word_only: false,
                category: Category::Movement,
                usage: "north",
                description: "Move north.",
                details: "Moves you north, if there is a way north from here.\n\
                        'n' is short for it. 'look north' shows what is that way first.\n\
                        See also: go, look",
                parse: |_| Ok(Command::Go(Direction::North)),
            },
            CommandDef {
                name: "south", priority: 5, aliases: &[], full_word_only: false,
                category: Category::Movement,
                usage: "south",
                description: "Move south.",
                details: "Moves you south, if there is a way south from here.\n\
                        's' is short for it. 'look south' shows what is that way first.\n\
                        See also: go, look",
                parse: |_| Ok(Command::Go(Direction::South)),
            },
            CommandDef {
                name: "east", priority: 5, aliases: &[], full_word_only: false,
                category: Category::Movement,
                usage: "east",
                description: "Move east.",
                details: "Moves you east, if there is a way east from here.\n\
                        'e' is short for it. 'look east' shows what is that way first.\n\
                        See also: go, look",
                parse: |_| Ok(Command::Go(Direction::East)),
            },
            CommandDef {
                name: "west", priority: 5, aliases: &[], full_word_only: false,
                category: Category::Movement,
                usage: "west",
                description: "Move west.",
                details: "Moves you west, if there is a way west from here.\n\
                        'w' is short for it. 'look west' shows what is that way first.\n\
                        See also: go, look",
                parse: |_| Ok(Command::Go(Direction::West)),
            },
            CommandDef {
                name: "up", priority: 5, aliases: &[], full_word_only: false,
                category: Category::Movement,
                usage: "up",
                description: "Move up.",
                details: "Moves you up, if there is a way up from here.\n\
                        'u' is short for it. 'look up' shows what is that way first.\n\
                        See also: go, look",
                parse: |_| Ok(Command::Go(Direction::Up)),
            },
            CommandDef {
                name: "down", priority: 5, aliases: &[], full_word_only: false,
                category: Category::Movement,
                usage: "down",
                description: "Move down.",
                details: "Moves you down, if there is a way down from here.\n\
                        'd' is short for it. 'look down' shows what is that way first.\n\
                        See also: go, look",
                parse: |_| Ok(Command::Go(Direction::Down)),
            },
            CommandDef {
                name: "northeast", priority: 6, aliases: &["ne"], full_word_only: false,
                category: Category::Movement,
                usage: "northeast",
                description: "Move northeast.",
                details: "Moves you northeast, if there is a way northeast from here.\n\
                        'ne' is short for it. 'look northeast' shows what is that way first.\n\
                        See also: go, look",
                parse: |_| Ok(Command::Go(Direction::NorthEast)),
            },
            CommandDef {
                name: "northwest", priority: 6, aliases: &["nw"], full_word_only: false,
                category: Category::Movement,
                usage: "northwest",
                description: "Move northwest.",
                details: "Moves you northwest, if there is a way northwest from here.\n\
                        'nw' is short for it. 'look northwest' shows what is that way first.\n\
                        See also: go, look",
                parse: |_| Ok(Command::Go(Direction::NorthWest)),
            },
            CommandDef {
                name: "southeast", priority: 6, aliases: &["se"], full_word_only: false,
                category: Category::Movement,
                usage: "southeast",
                description: "Move southeast.",
                details: "Moves you southeast, if there is a way southeast from here.\n\
                        'se' is short for it. 'look southeast' shows what is that way first.\n\
                        See also: go, look",
                parse: |_| Ok(Command::Go(Direction::SouthEast)),
            },
            CommandDef {
                name: "southwest", priority: 6, aliases: &["sw"], full_word_only: false,
                category: Category::Movement,
                usage: "southwest",
                description: "Move southwest.",
                details: "Moves you southwest, if there is a way southwest from here.\n\
                        'sw' is short for it. 'look southwest' shows what is that way first.\n\
                        See also: go, look",
                parse: |_| Ok(Command::Go(Direction::SouthWest)),
            },
            CommandDef {
                name: "help", priority: 10, aliases: &["?"], full_word_only: false,
                category: Category::Info,
                usage: "help [command]",
                description: "Show available commands, or help for a specific command.",
                details: "On its own, lists every command you can use. With a command's name,\n\
                        explains that command. Abbreviations work: 'help eq'.\n\
                        Examples: help, help ask\n\
                        See also: ohelp",
                parse: parse_help,
            },
            CommandDef {
                name: "ohelp", priority: 10, aliases: &[], full_word_only: false,
                category: Category::Info,
                usage: "ohelp | ohelp -list | ohelp <name> | ohelp -desc <text>",
                description: "Object reference: browse and search the object registry.",
                details: "The object reference. On its own, explains its forms. '-list' lists every\n\
                        object; a name finds objects whose names contain it; an object's id\n\
                        shows everything about it; '-desc' searches descriptions.\n\
                        Examples: ohelp -list, ohelp boots, ohelp colony_boots, ohelp -desc glass",
                parse: parse_ohelp,
            },
            CommandDef {
                name: "ofind", priority: 10, aliases: &[], full_word_only: false,
                category: Category::Admin,
                usage: "ofind <template_id>",
                description: "Find every instance of a template ID. [build]",
                details: "Finds every copy of an object, by its template id: on the ground, in\n\
                        containers, and carried or worn by players online or in their saves.\n\
                        Example: ofind service_pistol\n\
                        See also: ohelp",
                parse: |rest| {
                    if rest.is_empty() {
                        return Err(ParseError::MissingTarget("ofind requires a template ID.".to_string()));
                    }
                    Ok(Command::OFind(rest.to_string()))
                },
            },
            CommandDef {
                name: "osearch", priority: 20, aliases: &[], full_word_only: false,
                category: Category::Admin,
                usage: "osearch <text> | -flag <flag> | -cat <cat> | -mat <mat> | -slot <slot>",
                description: "Search object templates by name or flag. [build]",
                details: "Searches all registered object templates. On its own, matches id,\n\
                        name, short text, description, flags, category, or material.\n\
                        \n\
                        Filters (omit the value to list all options):\n\
                        -flag  nodrop, nosell, nogive, notrade, bonded, earth_origin,\n\
                               corporate_issue, settler_made, alien_made, salvaged,\n\
                               stackable, two_handed, light_source, perishable,\n\
                               restricted, hidden, quest, personal, closeable,\n\
                               clearing_tool\n\
                        \n\
                        -cat   weapon, armor, tool, consumable, component, container,\n\
                               data, currency, tradegood, quest, bonded, structural,\n\
                               crafting_station, environmental, toggle, commerce,\n\
                               coherence\n\
                        \n\
                        -mat   metal, composite, fabric, organic, alien_organic,\n\
                               electronic, paper, ceramic, crystal, unknown\n\
                        \n\
                        -slot  main hand, off hand, head, neck, torso, back, waist,\n\
                               hands, left ring, right ring, legs, feet\n\
                        \n\
                        Examples: osearch -flag clearing_tool, osearch -cat weapon\n\
                        See also: ohelp, ofind, give",
                parse: |rest| {
                    if rest.trim().is_empty() {
                        return Err(ParseError::MissingTarget(
                            "Usage: osearch <text> | -flag <flag> | -cat <cat> | -mat <mat> | -slot <slot>".to_string()));
                    }
                    Ok(Command::OSearch(rest.trim().to_string()))
                },
            },
            CommandDef {
                name: "give", priority: 20, aliases: &[], full_word_only: true,
                category: Category::Admin,
                usage: "give [<player>] <template_id> [count]",
                description: "Spawn an object into your or a player's inventory. [set]",
                details: "Creates copies of an object template and puts them directly into\n\
                        your inventory, or an online player's inventory. Stackable items\n\
                        join as one stack; others are added individually (up to 20).\n\
                        Examples: give machete, give ration 5, give ashvarga machete\n\
                        See also: osearch, ohelp, ofind",
                parse: |rest| {
                    if rest.trim().is_empty() {
                        return Err(ParseError::MissingTarget("Usage: give [<player>] <template_id> [count]".to_string()));
                    }
                    Ok(Command::Give(rest.trim().to_string()))
                },
            },
            CommandDef {
                name: "mobgen", priority: 10, aliases: &[], full_word_only: false,
                category: Category::Admin,
                usage: "mobgen | mobgen <q> <r> <area_id>",
                description: "Dry-run mob generation here or at an area. [build]",
                details: "Shows which creatures would be generated here, or at another outdoor\n\
                        area, without creating any.\n\
                        Examples: mobgen, mobgen 0 0 3",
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
                name: "moblist", priority: 20, aliases: &[], full_word_only: false,
                category: Category::Admin,
                usage: "moblist [here | <q> <r>]",
                description: "List live creatures in the world or a zone. [build]",
                details: "Lists every living creature instance with its ID, life stage, template,\n\
                        HP, location, and age in game days. Pass 'here' (or 'zone') for your\n\
                        current zone, or '<q> <r>' for a specific zone.\n\
                        Examples: moblist, moblist here, moblist 0 -1\n\
                        See also: mobtemplates, mobgen",
                parse: |rest| Ok(Command::MobList(rest.trim().to_string())),
            },
            CommandDef {
                name: "mobtemplates", priority: 20, aliases: &["mobt"], full_word_only: false,
                category: Category::Admin,
                usage: "mobtemplates",
                description: "List all mob templates and live counts. [build]",
                details: "Lists every registered creature template (static and procedurally\n\
                        generated) with its tier, HP range, flags, and living instance count.\n\
                        See also: moblist, mobgen",
                parse: |rest| no_args(rest, "mobtemplates", Command::MobTemplates),
            },
            CommandDef {
                name: "inspect", priority: 20, aliases: &[], full_word_only: false,
                category: Category::Admin,
                usage: "inspect <#mob_id | mob | npc | player>",
                description: "Show full stats for a mob, NPC, or player. [build]",
                details: "Displays detailed stats for a live creature (by '#id' from anywhere,\n\
                        or by name here), an NPC here, or an online player.\n\
                        Examples: inspect #7, inspect grazer, inspect fatima\n\
                        See also: moblist, mobtemplates, players",
                parse: |rest| target(rest, "Usage: inspect <#mob_id | mob | npc | player>", Command::Inspect),
            },
            CommandDef {
                name: "calm", priority: 25, aliases: &[], full_word_only: false,
                category: Category::Admin,
                usage: "calm",
                description: "Stop all fighting in the current room or area. [build]",
                details: "Ends combat for every player and creature in your current location\n\
                        and clears creatures' grudges so they do not immediately re-aggro.\n\
                        See also: kill, flee, inspect",
                parse: |rest| no_args(rest, "calm", Command::Calm),
            },
            CommandDef {
                name: "heal", priority: 25, aliases: &[], full_word_only: false,
                category: Category::Admin,
                usage: "heal [player]",
                description: "Restore a player's HP, stamina and Eye vitals. [build]",
                details: "Restores HP and stamina to maximum, clears Exposure to 0, and\n\
                        restores Composure to 100. Without a name, heals yourself.\n\
                        Examples: heal, heal ash\n\
                        See also: set, score, inspect",
                parse: |rest| {
                    let t = rest.trim();
                    if t.is_empty() { Ok(Command::Heal(None)) } else { Ok(Command::Heal(Some(t.to_string()))) }
                },
            },
            CommandDef {
                name: "kill", priority: 20, aliases: &["attack"], full_word_only: false,
                category: Category::Movement,
                usage: "kill <target>",
                description: "Engage a creature in combat.",
                details: "Starts auto-attack combat with a creature here. Rounds run every\n\
                        2 seconds while you watch, use items, or 'flee'. Pack creatures\n\
                        may call in nearby allies.\n\
                        Examples: kill grazer, attack stalker\n\
                        See also: consider, flee",
                parse: |rest| target(rest, "Kill what?", Command::Kill),
            },
            CommandDef {
                name: "flee", priority: 20, aliases: &[], full_word_only: false,
                category: Category::Movement,
                usage: "flee [direction]",
                description: "Try to break away from combat.",
                details: "Attempts to escape your current fight using DEX and Tactics, or\n\
                        bolts away if you are not fighting. Costs stamina; you cannot flee\n\
                        if exhausted.\n\
                        Examples: flee, flee south\n\
                        See also: kill, consider, rest",
                parse: |rest| {
                    if rest.trim().is_empty() {
                        Ok(Command::Flee(None))
                    } else {
                        match prefix_match_direction(rest.trim()) {
                            Some(dir) => Ok(Command::Flee(Some(dir))),
                            None => Err(ParseError::UnknownDirection(rest.trim().to_string())),
                        }
                    }
                },
            },
            CommandDef {
                name: "rest", priority: 25, aliases: &[], full_word_only: false,
                category: Category::Movement,
                usage: "rest",
                description: "Rest to recover HP, stamina and Composure.",
                details: "Sit down and catch your breath for faster HP, stamina and Composure\n\
                        recovery. Moving, fighting or taking a hit brings you to your feet.\n\
                        See also: sleep, stand",
                parse: |rest| no_args(rest, "rest", Command::Rest),
            },
            CommandDef {
                name: "sleep", priority: 25, aliases: &[], full_word_only: false,
                category: Category::Movement,
                usage: "sleep",
                description: "Sleep to recover HP, stamina and Composure fastest.",
                details: "Lie down and sleep for the fastest HP, stamina and Composure\n\
                        recovery. Moving, fighting or taking a hit wakes you.\n\
                        See also: rest, stand",
                parse: |rest| no_args(rest, "sleep", Command::Sleep),
            },
            CommandDef {
                name: "stand", priority: 25, aliases: &["wake"], full_word_only: false,
                category: Category::Movement,
                usage: "stand",
                description: "Stand up from resting or wake from sleep.",
                details: "Gets you back on your feet from resting or sleeping.\n\
                        See also: rest, sleep",
                parse: |rest| no_args(rest, "stand", Command::Stand),
            },
            CommandDef {
                name: "consider", priority: 25, aliases: &[], full_word_only: false,
                category: Category::Info,
                usage: "consider <target>",
                description: "Size up a creature's strength before a fight.",
                details: "Estimates how tough a fight with a creature here would be, using\n\
                        stats, health, and gear. Smart creatures (high INT) do the same\n\
                        before deciding to attack on sight.\n\
                        Example: consider stalker\n\
                        See also: kill, flee, scan",
                parse: |rest| target(rest, "Consider what?", Command::Consider),
            },
            CommandDef {
                name: "scan", priority: 30, aliases: &[], full_word_only: false,
                category: Category::Info,
                usage: "scan",
                description: "List creatures in adjacent areas or rooms.",
                details: "Checks each exit leading away from where you stand and names any\n\
                        living creatures waiting just beyond it.\n\
                        See also: look, consider",
                parse: |rest| no_args(rest, "scan", Command::Scan),
            },
            CommandDef {
                name: "prompt", priority: 35, aliases: &[], full_word_only: false,
                category: Category::Info,
                usage: "prompt [<preset | format>]",
                description: "Customize your prompt or pick a classic preset.",
                details: "Without arguments, shows your current prompt, a live preview, all\n\
                        presets, and tokens. Presets: {y}default{/}, {y}minimal{/}, {y}full{/},\n\
                        {y}explorer{/}, {y}combat{/}, {y}brief{/}, {y}time{/}. Supports {{tag} colors.\n\
                        {c}Tokens:{/}\n\
                        {y}%h/%H{/} HP / max      {y}%s/%S{/} stamina / max   {y}%t{/}  target HP%\n\
                        {y}%c{/}    composure     {y}%e{/}    exposure        {y}%a{/}  attunement\n\
                        {y}%i{/}    insight       {y}%p{/}    posture         {y}%r{/}  room name\n\
                        {y}%x{/}    exits         {y}%T{/}    game time       {y}%n{/}  newline\n\
                        {y}%z{/}    zone #        {y}%A{/}    area #          {y}%R{/}  room #\n\
                        {y}%b{/}    breadcrumb    {y}%%{/}    literal %\n\
                        Examples: prompt full, prompt <%hhp %ssp> \n\
                        See also: pref, score",
                parse: |rest| Ok(Command::Prompt(rest.to_string())),
            },
            CommandDef {
                name: "skin", priority: 25, aliases: &["butcher"], full_word_only: false,
                category: Category::Items,
                usage: "skin [corpse]",
                description: "Harvest meat, hides and parts from a corpse.",
                details: "Uses your Butchery skill (DEX and WIS) to recover usable meat,\n\
                        hides, bones or plates from a defeated creature's corpse here.\n\
                        Higher Butchery recovers more of what the creature holds.\n\
                        Examples: skin, skin grazer, butcher corpse\n\
                        See also: kill, skills",
                parse: |rest| {
                    let t = rest.trim();
                    if t.is_empty() { Ok(Command::Skin(None)) } else { Ok(Command::Skin(Some(t.to_string()))) }
                },
            },
            CommandDef {
                name: "balance", priority: 25, aliases: &[], full_word_only: false,
                category: Category::Items,
                usage: "balance",
                description: "Show carried credit chip and bank balance.",
                details: "Shows credits on your credit chip, your bank account balance, and\n\
                        the combined total.\n\
                        See also: deposit, withdraw, score",
                parse: |rest| no_args(rest, "balance", Command::Balance),
            },
            CommandDef {
                name: "deposit", priority: 25, aliases: &[], full_word_only: false,
                category: Category::Items,
                usage: "deposit <amount | all>",
                description: "Deposit carried credits at a banking terminal.",
                details: "Moves credits from your credit chip into your bank balance.\n\
                        Examples: deposit 50, deposit all\n\
                        See also: withdraw, balance",
                parse: |rest| target(rest, "Usage: deposit <amount | all>", Command::Deposit),
            },
            CommandDef {
                name: "withdraw", priority: 25, aliases: &[], full_word_only: false,
                category: Category::Items,
                usage: "withdraw <amount | all>",
                description: "Withdraw bank credits onto your credit chip.",
                details: "Moves credits from your bank balance onto your credit chip.\n\
                        Examples: withdraw 50, withdraw all\n\
                        See also: deposit, balance",
                parse: |rest| target(rest, "Usage: withdraw <amount | all>", Command::Withdraw),
            },
            CommandDef {
                name: "list", priority: 25, aliases: &[], full_word_only: false,
                category: Category::Items,
                usage: "list",
                description: "List items for sale in the current shop.",
                details: "Shows everything stocked in the shop here and its price in credits.\n\
                        See also: buy, sell, value",
                parse: |rest| no_args(rest, "list", Command::List),
            },
            CommandDef {
                name: "value", priority: 25, aliases: &[], full_word_only: false,
                category: Category::Items,
                usage: "value <item>",
                description: "Check what a shop will pay for an item.",
                details: "Shows what the shop here would pay for something you carry.\n\
                        Example: value hide\n\
                        See also: sell, buy, list",
                parse: |rest| target(rest, "Value what?", Command::Value),
            },
            CommandDef {
                name: "buy", priority: 25, aliases: &[], full_word_only: false,
                category: Category::Items,
                usage: "buy <item | number>",
                description: "Buy an item from the current shop.",
                details: "Buys an item from the shop here using credits on your credit chip.\n\
                        Examples: buy ration, buy 1\n\
                        See also: list, sell, value",
                parse: |rest| target(rest, "Buy what?", Command::Buy),
            },
            CommandDef {
                name: "sell", priority: 25, aliases: &[], full_word_only: false,
                category: Category::Items,
                usage: "sell <item>",
                description: "Sell an item you carry to the current shop.",
                details: "Sells an item from your inventory to the shop here for credits.\n\
                        Example: sell meat\n\
                        See also: value, list, buy",
                parse: |rest| target(rest, "Sell what?", Command::Sell),
            },
            CommandDef {
                name: "time", priority: 30, aliases: &[], full_word_only: false,
                category: Category::Info,
                usage: "time",
                description: "Show the time of day and the game day.",
                details: "Shows the time of day and the game day. A game day lasts two real\n\
                        hours.",
                parse: |rest| no_args(rest, "time", Command::Time),
            },
            CommandDef {
                name: "score", priority: 10, aliases: &[], full_word_only: false,
                category: Category::Info,
                usage: "score",
                description: "Show your stats, vitals and condition.",
                details: "Shows your six stats with their modifiers, your hit points and stamina,\n\
                        and the stats unique to The Eye: Attunement, Exposure, Composure and\n\
                        Friction. The symbol after each stat is its direction: \u{25b2} may rise,\n\
                        \u{25bc} gives way to other stats, \u{25cf} stays as it is. Each has its\n\
                        own help topic: help strength, help attunement, help hit points, ...\n\
                        See also: stat, pointbuy, help stats.",
                parse: |rest| no_args(rest, "score", Command::Score),
            },
            CommandDef {
                name: "skills", priority: 15, aliases: &[], full_word_only: false,
                category: Category::Info,
                usage: "skills [all|<group>|<era>]",
                description: "List your skills, or every skill in a group or era.",
                details: "Lists the skills you have trained, by group, with value, rank and\n\
                        direction, then your total against the cap. Name a group (combat,\n\
                        body, wilderness, land, medical, crafting, technical, knowledge,\n\
                        social, subterfuge, coherence) or an era (survival, building,\n\
                        industry) to see every skill in it, trained or not; all shows every\n\
                        skill. Every skill is open to everyone.\n\
                        Examples: skills, skills crafting, skills all\n\
                        See also: skill, score.",
                parse: parse_skills,
            },
            CommandDef {
                name: "skill", priority: 30, aliases: &[], full_word_only: false,
                category: Category::Info,
                usage: "skill <name> raise|lower|lock",
                description: "Set whether a skill may rise, give way, or stay.",
                details: "Your skills together can hold at most the cap. raise lets a skill\n\
                        grow (the default). lower lets it give up points to raising skills\n\
                        once you are at the cap. lock keeps it as it is. The start of a name,\n\
                        or of any word in it, is enough.\n\
                        Example: skill fab lock\n\
                        See also: skills.",
                parse: parse_skill,
            },
            CommandDef {
                name: "group", priority: 30, aliases: &[], full_word_only: false,
                category: Category::Info,
                usage: "group [invite <player>|accept|leave]",
                description: "Form a group with other players.",
                details: "group lists your group and who is here with you. The first member\n\
                        leads and invites others; the invited player types group accept.\n\
                        group leave takes you out. Groups last while their members stay\n\
                        connected; a server restart ends them. A teacher must share a\n\
                        group with a student.\n\
                        Examples: group, group invite maren, group accept\n\
                        See also: teach.",
                parse: parse_group,
            },
            CommandDef {
                name: "teach", priority: 30, aliases: &[], full_word_only: false,
                category: Category::Info,
                usage: "teach [<player> <skill>|accept|stop]",
                description: "Help someone in your group learn a skill faster.",
                details: "Offer with teach <player> <skill>; the student types teach accept.\n\
                        You must be well ahead of them in the skill. While you are in the\n\
                        same place, each time they use the skill for real they are far more\n\
                        likely to improve. Teaching helps only so far below your own value,\n\
                        and only so much each day (days start at midnight UTC); help training\n\
                        gives the numbers. It ends when either of you leaves the group or types\n\
                        teach stop, which also withdraws an offer not yet accepted.\n\
                        Examples: teach ash navigation, teach accept, teach stop\n\
                        See also: learn, group, help training.",
                parse: parse_teach,
            },
            CommandDef {
                name: "search", priority: 35, aliases: &[], full_word_only: false,
                category: Category::Info,
                usage: "search",
                description: "Look carefully for anything hidden here.",
                details: "Some things are hidden and do not show when you look around. Searching\n\
                        is a Perception check: on a success you find everything hidden here. What\n\
                        you find stays visible to you until it is moved or the game restarts.\n\
                        Finding nothing does not mean nothing is there.",
                parse: |rest| no_args(rest, "search", Command::Search),
            },
            CommandDef {
                name: "study", priority: 35, aliases: &[], full_word_only: false,
                category: Category::Info,
                usage: "study [<archive|chip> <skill> [insight]]",
                description: "Spend Insight to learn from a data chip or the archive.",
                details: "You earn Insight by playing and study spends it at once. A data\n\
                        chip, read on a datapad or at an archive terminal, teaches its own\n\
                        skills at the full rate; the archive at a terminal teaches any skill\n\
                        except the body and field skills, more slowly. Study takes a skill\n\
                        only so far; after that, practice and teaching. Without an amount,\n\
                        as much Insight as you have goes in. study alone shows your Insight\n\
                        and what you can study here; help insight gives the numbers.\n\
                        Examples: study, study archive botany 10, study medical medicine\n\
                        See also: skills, help training, help insight.",
                parse: parse_study,
            },
            CommandDef {
                name: "learn", priority: 20, aliases: &[], full_word_only: false,
                category: Category::Info,
                usage: "learn [<skill> from <teacher> [insight]]",
                description: "Spend Insight to learn from a teacher here.",
                details: "On its own, lists every teacher here (NPCs, objects and creatures)\n\
                        and what they can teach. You can also 'ask <npc> teach' to hear\n\
                        what an NPC teaches and how high they can take you. With a skill\n\
                        and teacher, spends Insight at once to raise the skill up to 30\n\
                        below the teacher's value, sharing the daily teaching limit.\n\
                        Without an amount, as much Insight as you have goes in.\n\
                        Examples: learn, ask fatima teach, learn cooking from fatima 10\n\
                        See also: study, teach, ask, help insight.",
                parse: |rest| Ok(Command::Learn(rest.trim().to_string())),
            },
            CommandDef {
                name: "stat", priority: 30, aliases: &[], full_word_only: false,
                category: Category::Info,
                usage: "stat <name> raise|lower|lock",
                description: "Set whether a stat may rise, give way, or stay.",
                details: "Stats rise slowly as you use the skills that lean on them, up to a\n\
                        total cap. raise lets a stat grow (the default). lower lets it give up\n\
                        points to raising stats once your total is at the cap. lock keeps it\n\
                        as it is.\n\
                        Example: stat str lock\n\
                        See also: score, help stats.",
                parse: parse_stat,
            },
            CommandDef {
                name: "pointbuy", priority: 30, aliases: &[], full_word_only: false,
                category: Category::Info,
                usage: "pointbuy [<stat> <score>|suggested|reset|done|back]",
                description: "Choose the stats of a character made before stats existed.",
                details: "Only for characters made before stats existed, and only once. Every\n\
                        stat starts at the same base and can be bought up to a limit (help\n\
                        stats gives the numbers); your profession adds its bonus on top.\n\
                        suggested fills in a spread for your profession; done sets the stats\n\
                        once every point is spent; back decides later.\n\
                        Example: pointbuy con 14\n\
                        See also: score.",
                parse: |rest| {
                    if rest.split_whitespace().count() > 2 {
                        return Err(ParseError::MissingTarget(
                            "Usage: pointbuy [<stat> <score>|suggested|reset|done|back], one change at a time.".to_string()));
                    }
                    Ok(Command::PointBuy(rest.to_string()))
                },
            },
            CommandDef {
                name: "pref", priority: 30, aliases: &[], full_word_only: false,
                category: Category::Info,
                usage: "pref [<name> [<value>]]",
                description: "List your preferences, show one, or change one.",
                details: "On its own, lists your preferences and their values. With a name, shows\n\
                        one. With a name and a value, changes it.\n\
                        \x20 pagelength  lines before a --More-- prompt: 10-200, off, or auto\n\
                        \x20 pagewidth   your screen width: 40-250, or auto\n\
                        'auto' follows your client's window size when it reports one.\n\
                        Examples: pref, pref pagelength 40, pref pagewidth auto",
                parse: parse_pref,
            },
            CommandDef {
                name: "describe", priority: 30, aliases: &[], full_word_only: false,
                category: Category::Info,
                usage: "describe [<facts> | edit | redo | retry | accept | cancel]",
                description: "Show your description, or have a new one written for you.",
                details: "Your description is what others see when they examine you. On its own,\n\
                        shows it. Give a short list of facts, and a new description is written\n\
                        from them for you to accept or not; 'redo' writes a fresh one from your\n\
                        appearance; 'retry' tries the last request again. 'edit' lets you enter\n\
                        facts over several lines. 'accept' takes the proposal; 'cancel' drops it.\n\
                        You can have five written an hour.\n\
                        Examples: describe tall, a scar across one cheek, describe accept",
                parse: parse_describe,
            },
            CommandDef {
                name: "areainfo", priority: 30, aliases: &[], full_word_only: false,
                category: Category::Admin,
                usage: "areainfo",
                description: "Show this area's evolution and traffic. [build]",
                details: "Shows this outdoor area's evolution stage and how much traffic it has\n\
                        had.",
                parse: |rest| no_args(rest, "areainfo", Command::AreaInfo),
            },
            CommandDef {
                name: "eventlog", priority: 30, aliases: &[], full_word_only: false,
                category: Category::Admin,
                usage: "eventlog [count]",
                description: "Show the most recent world events. [events]",
                details: "Shows the most recent world events, such as arrivals, departures and\n\
                        conversations with NPCs, newest last. Shows 20 unless a count of 1 to\n\
                        200 is given.\n\
                        Example: eventlog 50",
                parse: parse_eventlog,
            },
            CommandDef {
                name: "quit", priority: 10, aliases: &[], full_word_only: false,
                category: Category::Info,
                usage: "quit",
                description: "Quit the game.",
                details: "Saves your character and leaves the game. Type it on its own.",
                parse: |rest| parse_quit(rest, "quit").map(|_| Command::Quit),
            },
            CommandDef {
                name: "exit", priority: 10, aliases: &[], full_word_only: true,
                category: Category::Info,
                usage: "exit",
                description: "Quit the game; inside a building, shows the way out.",
                details: "Outdoors, exit is the same as quit. Inside a building it does not quit:\n\
                        it names the way out, since that is usually what was meant.",
                parse: |rest| parse_quit(rest, "exit").map(|_| Command::Exit),
            },
            CommandDef {
                name: "shutdown", priority: 20, aliases: &[], full_word_only: true,
                category: Category::Admin,
                usage: "shutdown",
                description: "Shut down the game and gateway. [shutdown]",
                details: "Saves everything and shuts down the game and the gateway. Everyone is\n\
                        disconnected. Must be typed in full.",
                parse: |_| Ok(Command::Shutdown),
            },
            CommandDef {
                name: "reboot", priority: 20, aliases: &[], full_word_only: true,
                category: Category::Admin,
                usage: "reboot [refresh]",
                description: "Restart the game. [reboot; 'refresh': shutdown]",
                details: "Saves everything and restarts the game; players stay connected and come\n\
                        back where they were. 'reboot refresh' sends everyone to their home and\n\
                        disconnects them instead. Must be typed in full.",
                parse: parse_reboot,
            },
            CommandDef {
                name: "teleport", priority: 20, aliases: &["goto"], full_word_only: false,
                category: Category::Admin,
                usage: "teleport <room_id> | <q> <r> <area_id> | <player>",
                description: "Go to a room, an outdoor area or a player. [teleport]",
                details: "Moves you straight to a room by its number, to an outdoor area by its\n\
                        zone coordinates and area number, or to where an online player is.\n\
                        Examples: teleport 28, goto 0 0 3, goto ashvarga",
                parse: parse_teleport,
            },
            CommandDef {
                name: "set", priority: 20, aliases: &[], full_word_only: true,
                category: Category::Admin,
                usage: "set <player> <attribute> <value>",
                description: "Change an online player's stats, skills or vitals. [set]",
                details: "Attributes: str dex con int wis cha (1 to the stat maximum); any skill\n\
                        by name (0-100, tenths allowed); hp and stamina (up to the maximum);\n\
                        insight; attunement, exposure, friction and composure (0-100).\n\
                        The player is told, and the change is logged. Skills may go over\n\
                        the total cap; you are warned when they do.\n\
                        Examples: set ashvarga medicine 60, set tamsin con 14, set ash hp 20",
                parse: parse_set,
            },
            CommandDef {
                name: "role", priority: 20, aliases: &[], full_word_only: true,
                category: Category::Admin,
                usage: "role [perms|create|delete|who|grant|revoke|assign|remove ...]",
                description: "Make roles, set their permissions, give them out. [roles]",
                details: "role lists the roles and what they allow; role perms lists every\n\
                        permission. role create <role> and role delete <role> make and\n\
                        remove roles; role grant|revoke <role> <perm> changes one. role\n\
                        assign|remove <player> <role> works for characters online or off,\n\
                        and role who <role> lists who holds it. You can only hand out\n\
                        permissions you hold. The owner role is built in and holds every\n\
                        permission; it cannot be changed or given out.\n\
                        Examples: role create mod, role grant mod events, role assign tamsin mod",
                parse: parse_role,
            },
            CommandDef {
                name: "players", priority: 20, aliases: &[], full_word_only: true,
                category: Category::Admin,
                usage: "players",
                description: "List every character, online and off. [roles]",
                details: "Lists every character on the server, whether they are online or\n\
                        offline, with their account, current location if online, and roles.\n\
                        Must be typed in full.",
                parse: |rest| no_args(rest, "players", Command::Players),
            },
            CommandDef {
                name: "delchar", priority: 20, aliases: &[], full_word_only: true,
                category: Category::Admin,
                usage: "delchar <player> [confirm]",
                description: "Permanently delete an offline character. [shutdown]",
                details: "Permanently deletes an offline character, dropping it from its\n\
                        account and removing its files and any items bound to it. Refuses\n\
                        to delete online characters or the server owner. Without 'confirm',\n\
                        only shows a warning. Must be typed in full.\n\
                        Example: delchar testchar confirm",
                parse: parse_delchar,
            },
            CommandDef {
                name: "set_password", priority: 20, aliases: &[], full_word_only: true,
                category: Category::Admin,
                usage: "set_password <account> <password>",
                description: "Reset an account's password. [shutdown]",
                details: "Sets a new password (at least 8 characters, case preserved) on an\n\
                        existing account. The change is logged without the password. Must\n\
                        be typed in full.\n\
                        Example: set_password billy NewPass123",
                parse: parse_set_password,
            },
            CommandDef {
                name: "password", priority: 30, aliases: &[], full_word_only: true,
                category: Category::Info,
                usage: "password <current> <new>",
                description: "Change your account's password.",
                details: "Changes the password for your account. Your current password is\n\
                        checked first, and the new one must be at least 8 characters\n\
                        (case preserved). Neither password is logged. Must be typed in\n\
                        full.\n\
                        Example: password OldPass123 NewPass456",
                parse: parse_password,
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

fn parse_equip(rest: &str) -> Result<Command, ParseError> {
    if rest.is_empty() {
        return Err(ParseError::MissingTarget("Equip what?".to_string()));
    }
    Ok(Command::Equip(rest.to_string()))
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
    let (target, text) = rest.trim().split_once(char::is_whitespace).unwrap_or((rest.trim(), ""));
    let text = text.trim();
    if target.is_empty() || text.is_empty() {
        return Err(ParseError::MissingTarget(usage.to_string()));
    }
    Ok(Command::Whisper { target: target.to_string(), text: text.to_string() })
}

fn parse_talk(rest: &str) -> Result<Command, ParseError> {
    let rest = match rest.split_once(char::is_whitespace) {
        Some((first, more)) if first.eq_ignore_ascii_case("to") => more.trim(),
        _                                                       => rest.trim(),
    };
    if rest.is_empty() || rest.eq_ignore_ascii_case("to") {
        return Err(ParseError::MissingTarget("Talk to whom?".to_string()));
    }
    Ok(Command::Talk(rest.to_string()))
}

/// The person and topic are split in the game, which knows who is present:
/// `ask gate guard work` has no marker between them.
fn parse_ask(rest: &str) -> Result<Command, ParseError> {
    if rest.split_whitespace().count() < 2 {
        return Err(ParseError::MissingTarget("Ask whom about what? Try: ask <person> [about] <topic>".to_string()));
    }
    Ok(Command::Ask(rest.to_string()))
}

fn parse_tell(rest: &str) -> Result<Command, ParseError> {
    let usage = "Usage: tell <player> <message>";
    let (target, text) = rest.trim().split_once(char::is_whitespace).unwrap_or((rest.trim(), ""));
    let text = text.trim();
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

/// Only the bare word quits: `exit north` is someone trying to walk out.
fn parse_quit(rest: &str, word: &str) -> Result<(), ParseError> {
    if rest.trim().is_empty() {
        return Ok(());
    }
    Err(ParseError::MissingTarget(format!(
        "'{word}' takes nothing after it. To leave the game, type 'quit' on its own; to walk, type the direction.")))
}

fn parse_enter(rest: &str) -> Result<Command, ParseError> {
    if rest.is_empty() {
        return Err(ParseError::MissingTarget("Enter which way? Try: enter <direction>".to_string()));
    }
    match prefix_match_direction(rest) {
        Some(dir) => Ok(Command::Enter(dir)),
        None      => Err(ParseError::UnknownDirection(rest.to_string())),
    }
}

fn parse_blaze(rest: &str) -> Result<Command, ParseError> {
    if rest.is_empty() {
        return Err(ParseError::MissingTarget("Blaze which way? Try: blaze <direction>".to_string()));
    }
    match prefix_match_direction(rest) {
        Some(Direction::Up | Direction::Down) =>
            Err(ParseError::MissingTarget("You can only blaze a trail horizontally (n, s, e, w, ne, nw, se, sw).".to_string())),
        Some(dir) => Ok(Command::Blaze(dir)),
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

fn parse_role(rest: &str) -> Result<Command, ParseError> {
    let rest = rest.trim().to_lowercase();
    let words: Vec<&str> = rest.split_whitespace().collect();
    let ok = matches!(words.as_slice(),
        [] | ["perms"] | ["create" | "delete" | "who", _] | ["grant" | "revoke" | "assign" | "remove", _, _]);
    if !ok {
        return Err(ParseError::MissingTarget(
            "Usage: role, role perms, role create|delete|who <role>, role grant|revoke <role> <perm>, \
             role assign|remove <player> <role>".to_string()));
    }
    Ok(Command::Role(rest))
}

fn parse_delchar(rest: &str) -> Result<Command, ParseError> {
    let words: Vec<&str> = rest.split_whitespace().collect();
    match words.as_slice() {
        [name] => Ok(Command::DeleteChar { name: name.to_lowercase(), confirmed: false }),
        [name, "confirm"] => Ok(Command::DeleteChar { name: name.to_lowercase(), confirmed: true }),
        _ => Err(ParseError::MissingTarget("Usage: delchar <player> [confirm]".to_string())),
    }
}

fn parse_set_password(rest: &str) -> Result<Command, ParseError> {
    let Some((account, password)) = rest.split_once(char::is_whitespace) else {
        return Err(ParseError::MissingTarget("Usage: set_password <account> <password>".to_string()));
    };
    let password = password.trim();
    if account.is_empty() || password.is_empty() {
        return Err(ParseError::MissingTarget("Usage: set_password <account> <password>".to_string()));
    }
    Ok(Command::SetPassword { account: account.to_lowercase(), password: password.to_string() })
}

fn parse_password(rest: &str) -> Result<Command, ParseError> {
    let Some((current, new_password)) = rest.split_once(char::is_whitespace) else {
        return Err(ParseError::MissingTarget("Usage: password <current> <new>".to_string()));
    };
    let new_password = new_password.trim();
    if current.is_empty() || new_password.is_empty() {
        return Err(ParseError::MissingTarget("Usage: password <current> <new>".to_string()));
    }
    Ok(Command::Password { current: current.to_string(), new_password: new_password.to_string() })
}

fn parse_set(rest: &str) -> Result<Command, ParseError> {
    let rest = rest.trim().to_lowercase();
    if rest.split_whitespace().count() < 3 {
        return Err(ParseError::MissingTarget("Usage: set <player> <attribute> <value>".to_string()));
    }
    Ok(Command::Set(rest))
}

fn parse_teleport(rest: &str) -> Result<Command, ParseError> {
    let parts: Vec<&str> = rest.split_whitespace().collect();
    let usage = "Usage: teleport <room_id>  or  teleport <q> <r> <area_id>  or  teleport <player>";
    match parts.as_slice() {
        [name] if name.chars().all(|c| c.is_ascii_alphabetic()) => Ok(Command::GotoPlayer(name.to_lowercase())),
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
            usage: "", description: "", details: "",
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
    #[test] fn find_exit()        { assert_eq!(reg().find("exit").unwrap().name, "exit"); }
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
