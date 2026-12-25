pub mod registry;

use std::fmt;
use std::sync::OnceLock;

use crate::world::{Direction, PlayerLocation};
use registry::{Category, Registry};

// --- OHelpQuery ---

#[derive(Debug)]
pub enum OHelpQuery {
    Overview,
    List,
    Search(String),  // exact id → full detail; otherwise name substring → list
    Desc(String),    // description substring → list
}

// --- DescribeArg ---

#[derive(Debug, PartialEq)]
pub enum DescribeArg {
    Show,
    Facts(String),
    Edit,
    Redo,
    Retry,
    Accept,
    Cancel,
}

impl Command {
    /// Whether the command does something in the world, so a minute of it
    /// earns Insight. Looking, lists, settings and staff commands do not.
    pub fn acts(&self) -> bool {
        matches!(self,
            Command::Examine(_) | Command::Go(_) | Command::Enter(_) | Command::Blaze(_) | Command::Get(_) | Command::Drop(_)
            | Command::Read(_) | Command::Eat(_) | Command::Drink(_) | Command::UseItem(_)
            | Command::PutIn { .. } | Command::GetFrom { .. } | Command::Open(_) | Command::Close(_)
            | Command::Wield(_) | Command::Equip(_) | Command::Remove(_) | Command::Study(_)
            | Command::Learn(_)
            | Command::Search | Command::Group(_) | Command::Teach(_) | Command::Say(_) | Command::Yell(_)
            | Command::Kill(_) | Command::Flee(_) | Command::Skin(_)
            | Command::Whisper { .. } | Command::Tell { .. } | Command::Talk(_) | Command::Ask(_)
            | Command::Gossip(_) | Command::Ooc(_) | Command::FactionChat(_))
    }
}

/// Longest list of facts `describe` takes.
pub const MAX_FACTS_CHARS: usize = 300;

// --- Command ---
// The parsed result of a player's input.
// Variants carry typed arguments — no raw strings past the parser.

#[derive(Debug)]
pub enum Command {
    Look(Option<Direction>),    // look | look <dir>
    Examine(String),            // examine <thing>: a careful look
    LookAt(String),             // look [at] <thing>: a glance
    Go(Direction),
    Enter(Direction),           // enter <dir> — enter a fixture when area exit also exists
    Blaze(Direction),           // blaze <dir> — forge a new trail into the wilderness
    Get(String),                // get <thing>
    Drop(String),               // drop <thing>
    Read(String),               // read <thing>
    Eat(String),                // eat <food>
    Drink(String),              // drink <liquid>
    UseItem(String),            // use <item>   — generic consume trigger
    PutIn { item: String, container: String },     // put <item> in <container>
    GetFrom { item: String, container: String },   // get <item> from <container>
    LookIn(String),             // look in <container>
    Open(String),               // open <container>
    Close(String),              // close <container>
    Wield(String),              // wield <weapon>
    Equip(String),              // equip <item> | wear
    Remove(String),             // remove <item>  — unequip
    Equipment,                  // equipment | eq
    Inventory,                  // inventory | i
    WorldMap,                   // wmap | worldmap
    Time,                       // time
    Score,                      // score
    Stat { ability: crate::stats::Ability, trend: crate::stats::Trend },  // stat <name> raise|lower|lock
    PointBuy(String),           // pointbuy [<stat> <score>|suggested|reset|done|back]
    Skills(Option<String>),     // skills [all|<group>|<era>]
    Skill { name: String, trend: crate::stats::Trend },  // skill <name> raise|lower|lock
    Study(String),              // study [<archive|chip> <skill> [insight]]
    Learn(String),              // learn [<skill> from <teacher> [insight]]
    Search,                     // search: look for hidden things here (Perception)
    Group(String),              // group [invite <player>|accept|leave]
    Teach(String),              // teach [<player> <skill>|accept|stop]
    Set(String),                // set <player> <attribute> <value>  [set]
    Role(String),               // role [...]  [roles]
    Players,                    // players  [roles]
    DeleteChar { name: String, confirmed: bool }, // delchar <player> [confirm]  [shutdown]
    SetPassword { account: String, password: String }, // set_password <account> <password>  [shutdown]
    Password { current: String, new_password: String }, // password <current> <new>
    Give(String),               // give [<player>] <template_id> [count]  [set]
    OSearch(String),            // osearch <query|-flag|-cat|-mat|-slot> ...  [build]
    MobList(String),            // moblist [here|<q> <r>]  [build]
    MobTemplates,               // mobtemplates  [build]
    Kill(String),               // kill <target> (alias: attack)
    Flee(Option<Direction>),    // flee [direction]
    Rest,                       // rest: faster HP/stamina/Composure recovery
    Sleep,                      // sleep: fastest HP/stamina/Composure recovery
    Stand,                      // stand (alias: wake)
    Consider(String),           // consider <target>
    Scan,                       // scan: creatures in adjacent areas/rooms
    Skin(Option<String>),       // skin [corpse] (alias: butcher)
    Balance,                    // balance: carried credit chip + bank balance
    Deposit(String),            // deposit <amount | all>
    Withdraw(String),           // withdraw <amount | all>
    List,                       // list: show items for sale in a shop
    Value(String),              // value <item>: check what a shop will pay
    Buy(String),                // buy <item>: buy from a shop
    Sell(String),               // sell <item>: sell to a shop
    Calm,                       // calm: stop all fighting in the room  [build]
    Heal(Option<String>),       // heal [player]: full heal  [build]
    Inspect(String),            // inspect <#mob_id | mob | npc | player>  [build]
    Pref { name: Option<String>, value: Option<String> },  // pref [<name> [<value>]]
    Prompt(String),                                          // prompt [<preset|format>]
    Describe(DescribeArg),                                   // describe [<facts>|retry|accept|cancel]
    Say(String),                 // say <message>            — current location only
    Yell(String),                // yell <message>            — current location + adjacent areas
    Whisper { target: String, text: String },  // whisper <player> <message> — same location, private
    Tell { target: String, text: String },     // tell <player> <message>    — anywhere, private
    Talk(String),                              // talk <npc> [text]          — speak to an NPC
    Ask(String),                               // ask <npc> [about] <topic>
    Gossip(String),              // gossip <message>          — global
    Ooc(String),                 // ooc <message>             — global, out-of-character
    FactionChat(String),         // faction <message>         — everyone online sharing your faction
    Help(Option<String>),       // help | help <topic>
    OHelp(OHelpQuery),          // ohelp object reference system
    OFind(String),              // ofind <template_id>  [build]
    MobGen(Option<(i32, i32, u32)>), // mobgen [<q> <r> <area_id>]  [build]
    AreaInfo,                   // areainfo  [build]
    EventLog(usize),            // eventlog [count]  [events]
    Quit,
    Exit,                       // exit: quits outdoors; inside, shows the way out
    Shutdown,                   // kill game + gateway  [shutdown]
    Reboot,                     // graceful game restart [reboot]
    RebootRefresh,              // game restart + player reset [shutdown]
    Teleport(PlayerLocation),   // teleport to room/area  [teleport]
    GotoPlayer(String),         // teleport <player>  [teleport]
}

// --- ParseError ---

#[derive(Debug)]
pub enum ParseError {
    Empty,
    UnknownCommand(String),
    AmbiguousCommand(String),
    UnknownDirection(String),
    MissingDirection,
    MissingTarget(String),      // command that requires a target but got none
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParseError::Empty =>
                write!(f, "No command entered."),
            ParseError::UnknownCommand(cmd) =>
                write!(f, "Unknown command: '{}'. Type 'help' for a list.", cmd),
            ParseError::AmbiguousCommand(cmd) =>
                write!(f, "Ambiguous command: '{}' — be more specific.", cmd),
            ParseError::UnknownDirection(dir) =>
                write!(f, "Unknown direction: '{}'.", dir),
            ParseError::MissingDirection =>
                write!(f, "'go' requires a direction: n, ne, nw, s, se, sw, e, w, up, down."),
            ParseError::MissingTarget(cmd) =>
                write!(f, "{}", cmd),
        }
    }
}

// --- Registry (initialized once, lives for the program's lifetime) ---

static REGISTRY: OnceLock<Registry> = OnceLock::new();

pub(crate) fn registry() -> &'static Registry {
    REGISTRY.get_or_init(Registry::build)
}

// --- parse ---
// Splits input into verb + rest, resolves the verb via the registry,
// then delegates argument parsing to the matched CommandDef.

pub fn parse(input: &str) -> Result<Command, ParseError> {
    let input = input.trim();
    if input.is_empty() {
        return Err(ParseError::Empty);
    }

    let (verb, rest) = input.split_once(char::is_whitespace).unwrap_or((input, ""));
    let rest = rest.trim();

    let def = registry().find(&verb.to_lowercase())?;
    // Chat, description facts and passwords keep the user's own capitalisation;
    // everything else matches against lowercase names and directions.
    if def.category == Category::Communication || def.name == "describe" || def.name == "set_password" || def.name == "password" || def.name == "prompt" {
        (def.parse)(rest)
    } else {
        (def.parse)(&rest.to_lowercase())
    }
}

// --- help_text ---
// Returns formatted help, either a full listing grouped by category,
// or detailed info for a single command.

/// Colours labels (`Examples:`, `See also:`, `Filters:`) and option switches
/// (`-flag`, `-cat`, `-mat`, `-slot`) in a help page.
fn help_label(line: &str) -> String {
    for label in ["Examples:", "Example:", "See also:", "Filters"] {
        if let Some(rest) = line.strip_prefix(label) {
            return format!("{{c}}{label}{{/}}{rest}");
        }
    }
    for flag in ["-flag ", "-cat  ", "-mat  ", "-slot "] {
        if let Some(rest) = line.strip_prefix(flag) {
            return format!("{{y}}{flag}{{/}}{rest}");
        }
    }
    line.to_string()
}

fn help_rule(width: usize) -> String {
    format!("{{K}}{}{{/}}", "─".repeat(width))
}

fn colour_perm_tag(desc: &str) -> String {
    if let Some(pos) = desc.rfind(" [")
        && desc.ends_with(']')
    {
        return format!("{}{{y}}{}{{/}}", &desc[..pos], &desc[pos..]);
    }
    desc.to_string()
}

pub fn help_text(topic: Option<&str>) -> String {
    let reg = registry();

    match topic {
        Some(t) => match reg.find(t) {
            Ok(def) => {
                let mut out = format!("{{W}}{}{{/}} {{K}}[{}]{{/}}\n{}\n",
                    def.name, def.category.label(), help_rule(40));
                out.push_str(&format!("  {{c}}Usage:{{/}}  {}\n", def.usage));
                if !def.aliases.is_empty() {
                    out.push_str(&format!("  {{c}}Aliases:{{/}} {}\n", def.aliases.join(", ")));
                }
                out.push_str(&format!("  {}", colour_perm_tag(def.description)));
                if !def.details.is_empty() {
                    out.push('\n');
                    for line in def.details.lines() {
                        out.push_str(&format!("\n  {}", help_label(line)));
                    }
                }
                out
            }
            Err(_) => format!("No help available for '{}'.", t),
        },

        None => {
            let order = [
                Category::Movement,
                Category::Items,
                Category::Info,
                Category::Communication,
                Category::Admin,
            ];
            let mut out = format!("{{W}}Available commands{{/}}\n{}\n", help_rule(76));
            for cat in &order {
                let mut cmds: Vec<_> = reg.all().iter().filter(|d| &d.category == cat).collect();
                if cmds.is_empty() { continue; }
                cmds.sort_by_key(|d| d.name);
                let label = cat.label();
                let dashes = "─".repeat(74usize.saturating_sub(label.len()));
                out.push_str(&format!("\n{{Y}}{label}{{/}} {{K}}{dashes}{{/}}\n"));
                for def in cmds {
                    let (plain, coloured) = if def.aliases.is_empty() {
                        (def.name.to_string(), format!("{{C}}{}{{/}}", def.name))
                    } else {
                        let aliases = format!("({})", def.aliases.join(", "));
                        (format!("{} {aliases}", def.name), format!("{{C}}{}{{/}} {{K}}{aliases}{{/}}", def.name))
                    };
                    let pad = " ".repeat(20usize.saturating_sub(plain.chars().count()));
                    out.push_str(&format!("  {coloured}{pad}{}\n", colour_perm_tag(def.description)));
                }
            }
            out.push_str(&format!("\n{}{{K}}Use 'help <command>' for details and examples.{{/}}\n", ""));
            out
        }
    }
}

// --- Tests ---

#[cfg(test)]
mod tests {
    use super::*;

    // --- look ---
    #[test] fn parse_look()           { assert!(matches!(parse("look"),    Ok(Command::Look(None)))); }
    #[test] fn parse_look_short()     { assert!(matches!(parse("l"),       Ok(Command::Look(None)))); }
    #[test] fn parse_look_prefix()    { assert!(matches!(parse("lo"),      Ok(Command::Look(None)))); }
    #[test] fn parse_look_north()     { assert!(matches!(parse("look north"),    Ok(Command::Look(Some(Direction::North))))); }
    #[test] fn parse_look_dir_short() { assert!(matches!(parse("look n"),        Ok(Command::Look(Some(Direction::North))))); }
    #[test] fn parse_look_ne()        { assert!(matches!(parse("look ne"),       Ok(Command::Look(Some(Direction::NorthEast))))); }
    #[test] fn parse_look_northeast() { assert!(matches!(parse("look northeast"),Ok(Command::Look(Some(Direction::NorthEast))))); }

    // --- examine (via look at) ---
    #[test] fn parse_look_at_thing()  { assert!(matches!(parse("look at forge"), Ok(Command::LookAt(t)) if t == "forge")); }
    #[test] fn parse_look_target()    { assert!(matches!(parse("look forge"),    Ok(Command::LookAt(_)))); }
    #[test] fn parse_l_target()       { assert!(matches!(parse("l forge"),       Ok(Command::LookAt(_)))); }
    #[test] fn parse_look_at_nothing() { assert!(matches!(parse("look at"),       Err(ParseError::MissingTarget(_)))); }
    #[test] fn parse_examine()        { assert!(matches!(parse("examine forge"), Ok(Command::Examine(_)))); }
    #[test] fn parse_examine_prefix() { assert!(matches!(parse("ex forge"),      Ok(Command::Examine(_)))); }

    // --- inventory ---
    #[test] fn parse_inventory()      { assert!(matches!(parse("inventory"), Ok(Command::Inventory))); }
    #[test] fn parse_inventory_alias(){ assert!(matches!(parse("i"),         Ok(Command::Inventory))); }
    #[test] fn parse_inventory_inv()  { assert!(matches!(parse("inv"),       Ok(Command::Inventory))); }

    // --- get / drop / read ---
    #[test] fn parse_get()            { assert!(matches!(parse("get knife"), Ok(Command::Get(_)))); }
    #[test] fn parse_get_take()       { assert!(matches!(parse("take knife"),Ok(Command::Get(_)))); }
    #[test] fn parse_drop()           { assert!(matches!(parse("drop knife"),Ok(Command::Drop(_)))); }
    #[test] fn parse_get_nothing()    { assert!(matches!(parse("get"),       Err(ParseError::MissingTarget(_)))); }
    #[test] fn parse_drop_nothing()   { assert!(matches!(parse("drop"),      Err(ParseError::MissingTarget(_)))); }
    #[test] fn parse_read()           { assert!(matches!(parse("read note"),   Ok(Command::Read(_)))); }
    #[test] fn parse_read_nothing()   { assert!(matches!(parse("read"),        Err(ParseError::MissingTarget(_)))); }
    #[test] fn parse_put_in()         { assert!(matches!(parse("put knife in bag"), Ok(Command::PutIn { .. }))); }
    #[test] fn parse_put_in_nothing() { assert!(matches!(parse("put knife"),        Err(ParseError::MissingTarget(_)))); }
    #[test] fn parse_get_from()       { assert!(matches!(parse("get knife from bag"), Ok(Command::GetFrom { .. }))); }
    #[test] fn parse_look_in()        { assert!(matches!(parse("look in bag"),    Ok(Command::LookIn(_)))); }
    #[test] fn parse_open()           { assert!(matches!(parse("open locker"), Ok(Command::Open(t)) if t == "locker")); }
    #[test] fn parse_open_needs_target() { assert!(matches!(parse("open"), Err(ParseError::MissingTarget(_)))); }
    #[test] fn parse_close()          { assert!(matches!(parse("close locker"), Ok(Command::Close(t)) if t == "locker")); }
    #[test] fn parse_close_needs_target() { assert!(matches!(parse("close"), Err(ParseError::MissingTarget(_)))); }
    #[test]
    fn full_help_list_fits_eighty_columns() {
        let text = shown(&help_text(None));
        let wide: Vec<&str> = text.lines().filter(|l| l.chars().count() > 80).collect();
        assert!(wide.is_empty(), "{wide:?}");
    }

    /// Help as the player sees it, without colour codes.
    fn shown(text: &str) -> String {
        crate::color::colorize(text, false)
    }

    #[test]
    fn every_command_has_details_within_eighty_columns() {
        for def in registry().all() {
            assert!(!def.details.trim().is_empty(), "{} has no details", def.name);
            let text = shown(&help_text(Some(def.name)));
            assert!(text.lines().all(|l| l.chars().count() <= 80), "{text}");
        }
        let get = help_text(Some("get"));
        let get_plain = shown(&get);
        assert!(get_plain.starts_with("get [Items]\n"), "{get}");
        assert!(get.contains("\n  {c}Usage:{/}  get <thing>\n"), "{get}");
        assert!(get.contains("\n  {c}Aliases:{/} take\n") && get.contains("\n  {c}See also:{/} drop"), "{get}");
        assert!(get.contains("\n  {c}Examples:{/} get knife"), "{get}");
        assert!(!help_text(Some("drop")).contains("Aliases"), "no aliases, no line");
        let pref = help_text(Some("pref"));
        assert!(pref.contains("\n    pagelength  lines") && pref.contains("\n    pagewidth   your"), "{pref}");
    }

    #[test]
    fn help_ask_and_talk_explain_themselves_within_eighty_columns() {
        let ask = shown(&help_text(Some("ask")));
        for part in ["ask <person> self", "optional", "remember you", "See also: talk"] {
            assert!(ask.contains(part), "missing {part}: {ask}");
        }
        let talk = shown(&help_text(Some("talk")));
        assert!(talk.contains("greets the person") && talk.contains("See also: ask"), "{talk}");
        for text in [ask, talk] {
            assert!(text.lines().all(|l| l.chars().count() <= 80), "{text}");
        }
    }

    #[test]
    fn help_get_explains_every_form_within_eighty_columns() {
        let text = shown(&help_text(Some("get")));
        println!("{text}");
        for form in ["[from] <container>", "<container>.<all|*|number|word>", "get locker.personal"] {
            assert!(text.contains(form), "missing {form}");
        }
        assert!(text.lines().all(|l| l.chars().count() <= 80), "{text}");
    }
    #[test] fn parse_get_all_from()   { assert!(matches!(parse("get all from locker"), Ok(Command::GetFrom { item, .. }) if item == "all")); }
    #[test] fn parse_eat()            { assert!(matches!(parse("eat ration"),  Ok(Command::Eat(_)))); }
    #[test] fn parse_eat_nothing()    { assert!(matches!(parse("eat"),         Err(ParseError::MissingTarget(_)))); }
    #[test] fn parse_drink()          { assert!(matches!(parse("drink water"), Ok(Command::Drink(_)))); }
    #[test] fn parse_drink_nothing()  { assert!(matches!(parse("drink"),       Err(ParseError::MissingTarget(_)))); }
    #[test] fn parse_use_item()       { assert!(matches!(parse("use stimpak"), Ok(Command::UseItem(_)))); }
    #[test] fn parse_use_nothing()    { assert!(matches!(parse("use"),         Err(ParseError::MissingTarget(_)))); }
    #[test] fn parse_wield()          { assert!(matches!(parse("wield knife"), Ok(Command::Wield(_)))); }
    #[test] fn parse_wield_nothing()  { assert!(matches!(parse("wield"),       Err(ParseError::MissingTarget(_)))); }
    #[test] fn parse_equip() {
        assert!(matches!(parse("equip vest"), Ok(Command::Equip(t)) if t == "vest"));
        assert!(matches!(parse("wear vest"),  Ok(Command::Equip(_))), "wear is an alias");
        assert!(matches!(parse("equ"),        Ok(Command::Equipment)), "a prefix still lists equipment");
    }
    #[test] fn parse_equip_nothing()  { assert!(matches!(parse("equip"), Err(ParseError::MissingTarget(_)))); }
    #[test] fn parse_wear_nothing()   { assert!(matches!(parse("wear"),        Err(ParseError::MissingTarget(_)))); }
    #[test] fn parse_remove()         { assert!(matches!(parse("remove vest"), Ok(Command::Remove(_)))); }
    #[test] fn parse_remove_nothing() { assert!(matches!(parse("remove"),      Err(ParseError::MissingTarget(_)))); }
    #[test] fn parse_equipment()      { assert!(matches!(parse("equipment"),   Ok(Command::Equipment))); }
    #[test] fn parse_eq_alias()       { assert!(matches!(parse("eq"),          Ok(Command::Equipment))); }

    // --- go ---
    #[test] fn parse_go_north()     { assert!(matches!(parse("go north"),     Ok(Command::Go(Direction::North)))); }
    #[test] fn parse_go_south()     { assert!(matches!(parse("go south"),     Ok(Command::Go(Direction::South)))); }
    #[test] fn parse_go_east()      { assert!(matches!(parse("go east"),      Ok(Command::Go(Direction::East)))); }
    #[test] fn parse_go_west()      { assert!(matches!(parse("go west"),      Ok(Command::Go(Direction::West)))); }
    #[test] fn parse_go_up()        { assert!(matches!(parse("go up"),        Ok(Command::Go(Direction::Up)))); }
    #[test] fn parse_go_down()      { assert!(matches!(parse("go down"),      Ok(Command::Go(Direction::Down)))); }
    #[test] fn parse_go_northeast() { assert!(matches!(parse("go northeast"), Ok(Command::Go(Direction::NorthEast)))); }
    #[test] fn parse_go_northwest() { assert!(matches!(parse("go northwest"), Ok(Command::Go(Direction::NorthWest)))); }
    #[test] fn parse_go_southeast() { assert!(matches!(parse("go southeast"), Ok(Command::Go(Direction::SouthEast)))); }
    #[test] fn parse_go_southwest() { assert!(matches!(parse("go southwest"), Ok(Command::Go(Direction::SouthWest)))); }
    #[test] fn parse_go_short()     { assert!(matches!(parse("go n"),         Ok(Command::Go(Direction::North)))); }
    #[test] fn parse_go_ne_short()  { assert!(matches!(parse("go ne"),        Ok(Command::Go(Direction::NorthEast)))); }

    // --- bare directions ---
    #[test] fn parse_bare_north()     { assert!(matches!(parse("north"),     Ok(Command::Go(Direction::North)))); }
    #[test] fn parse_bare_northeast() { assert!(matches!(parse("northeast"), Ok(Command::Go(Direction::NorthEast)))); }
    #[test] fn parse_alias_n()        { assert!(matches!(parse("n"),         Ok(Command::Go(Direction::North)))); }
    #[test] fn parse_alias_s()        { assert!(matches!(parse("s"),         Ok(Command::Go(Direction::South)))); }
    #[test] fn parse_alias_e()        { assert!(matches!(parse("e"),         Ok(Command::Go(Direction::East)))); }
    #[test] fn parse_alias_w()        { assert!(matches!(parse("w"),         Ok(Command::Go(Direction::West)))); }
    #[test] fn parse_alias_ne()       { assert!(matches!(parse("ne"),        Ok(Command::Go(Direction::NorthEast)))); }
    #[test] fn parse_alias_nw()       { assert!(matches!(parse("nw"),        Ok(Command::Go(Direction::NorthWest)))); }
    #[test] fn parse_alias_se()       { assert!(matches!(parse("se"),        Ok(Command::Go(Direction::SouthEast)))); }
    #[test] fn parse_alias_sw()       { assert!(matches!(parse("sw"),        Ok(Command::Go(Direction::SouthWest)))); }

    // --- teleport ---
    #[test]
    fn parse_teleport_room() {
        assert!(matches!(parse("teleport 1"), Ok(Command::Teleport(PlayerLocation::Room { room_id: 1 }))));
    }
    #[test]
    fn parse_teleport_area() {
        assert!(matches!(
            parse("teleport 0 1 5"),
            Ok(Command::Teleport(PlayerLocation::Area { zone_q: 0, zone_r: 1, area_id: 5 }))
        ));
    }
    #[test]
    fn parse_goto_alias() {
        assert!(matches!(parse("goto 2"), Ok(Command::Teleport(PlayerLocation::Room { room_id: 2 }))));
    }
    #[test]
    fn parse_teleport_no_args()  { assert!(matches!(parse("teleport"),     Err(ParseError::MissingTarget(_)))); }
    #[test]
    fn parse_teleport_bad_id()   { assert!(matches!(parse("teleport 12x"), Err(ParseError::MissingTarget(_)))); }
    #[test]
    fn parse_teleport_two_args() { assert!(matches!(parse("teleport 0 1"), Err(ParseError::MissingTarget(_)))); }

    // --- ohelp ---
    #[test] fn parse_ohelp_bare()   { assert!(matches!(parse("ohelp"),             Ok(Command::OHelp(OHelpQuery::Overview)))); }
    #[test] fn parse_ohelp_list()   { assert!(matches!(parse("ohelp -list"),        Ok(Command::OHelp(OHelpQuery::List)))); }
    #[test] fn parse_ohelp_search() { assert!(matches!(parse("ohelp knife"),        Ok(Command::OHelp(OHelpQuery::Search(_))))); }
    #[test] fn parse_ohelp_desc()   { assert!(matches!(parse("ohelp -desc blade"),  Ok(Command::OHelp(OHelpQuery::Desc(_))))); }
    #[test] fn parse_ohelp_desc_empty() { assert!(matches!(parse("ohelp -desc"),    Err(ParseError::MissingTarget(_)))); }

    // --- ofind ---
    #[test] fn parse_ofind_id()     { assert!(matches!(parse("ofind hunting_knife"), Ok(Command::OFind(_)))); }
    #[test] fn parse_ofind_empty()  { assert!(matches!(parse("ofind"),               Err(ParseError::MissingTarget(_)))); }

    // --- pref ---
    fn pref_parts(input: &str) -> Option<(Option<String>, Option<String>)> {
        match parse(input) { Ok(Command::Pref { name, value }) => Some((name, value)), _ => None }
    }
    #[test] fn parse_pref_bare()      { assert_eq!(pref_parts("pref"), Some((None, None))); }
    #[test] fn parse_pref_name()      { assert_eq!(pref_parts("pref PageLength"), Some((Some("pagelength".into()), None))); }
    #[test] fn parse_pref_set()       { assert_eq!(pref_parts("pref pagelength 30"), Some((Some("pagelength".into()), Some("30".into())))); }
    #[test] fn parse_pref_extra_args() { assert!(matches!(parse("pref pagelength 30 40"), Err(ParseError::MissingTarget(_)))); }
    #[test] fn parse_pre_is_pref()    { assert_eq!(pref_parts("pre"), Some((None, None))); }

    // --- describe ---
    fn describe_arg(input: &str) -> Option<DescribeArg> {
        match parse(input) { Ok(Command::Describe(a)) => Some(a), _ => None }
    }
    #[test] fn parse_describe_bare()  { assert_eq!(describe_arg("describe"), Some(DescribeArg::Show)); }
    #[test] fn parse_describe_facts() {
        assert_eq!(describe_arg("describe tall, shaved head"), Some(DescribeArg::Facts("tall, shaved head".into())));
        assert_eq!(describe_arg("describe Tattoo reading 'MOM'"),
                   Some(DescribeArg::Facts("Tattoo reading 'MOM'".into())), "facts keep their case");
    }
    #[test] fn parse_describe_words() {
        assert_eq!(describe_arg("describe retry"),  Some(DescribeArg::Retry));
        assert_eq!(describe_arg("describe ACCEPT"), Some(DescribeArg::Accept));
        assert_eq!(describe_arg("des cancel"),      Some(DescribeArg::Cancel));
        assert_eq!(describe_arg("describe edit"),   Some(DescribeArg::Edit));
        assert_eq!(describe_arg("describe redo"),   Some(DescribeArg::Redo));
    }
    #[test] fn parse_describe_too_long() {
        let long = format!("describe {}", "x".repeat(MAX_FACTS_CHARS + 1));
        assert!(matches!(parse(&long), Err(ParseError::MissingTarget(_))));
    }

    // --- score / stat / pointbuy ---
    #[test] fn parse_score()           { assert!(matches!(parse("score"),       Ok(Command::Score))); }
    #[test] fn parse_score_with_args() { assert!(matches!(parse("score str"),   Err(ParseError::MissingTarget(_)))); }
    #[test] fn parse_stat() {
        use crate::stats::{Ability, Trend};
        assert!(matches!(parse("stat str lock"),  Ok(Command::Stat { ability: Ability::Str, trend: Trend::Lock })));
        assert!(matches!(parse("stat Wisdom LOWER"), Ok(Command::Stat { ability: Ability::Wis, trend: Trend::Lower })));
    }
    #[test] fn parse_stat_errors() {
        assert!(matches!(parse("stat"),           Err(ParseError::MissingTarget(m)) if m.starts_with("Usage")));
        assert!(matches!(parse("stat str"),       Err(ParseError::MissingTarget(m)) if m.starts_with("Usage")));
        assert!(matches!(parse("stat str grow"),  Err(ParseError::MissingTarget(m)) if m.starts_with("Usage")));
        assert!(matches!(parse("stat luck lock"), Err(ParseError::MissingTarget(m)) if m.contains("not a stat")));
    }
    #[test] fn parse_pointbuy() {
        assert!(matches!(parse("pointbuy"),        Ok(Command::PointBuy(a)) if a.is_empty()));
        assert!(matches!(parse("pointbuy STR 14"), Ok(Command::PointBuy(a)) if a == "str 14"));
    }
    #[test] fn parse_pointbuy_too_many_words() {
        assert!(matches!(parse("pointbuy str 14 dex 12"), Err(ParseError::MissingTarget(m)) if m.starts_with("Usage")));
    }

    #[test] fn parse_skills() {
        assert!(matches!(parse("skills"),         Ok(Command::Skills(None))));
        assert!(matches!(parse("skills Combat"),  Ok(Command::Skills(Some(f))) if f == "combat"));
        assert!(matches!(parse("sk"),             Ok(Command::Skills(None))), "sk is skills, not skill");
    }
    #[test] fn parse_skills_too_many_words() {
        assert!(matches!(parse("skills combat body"), Err(ParseError::MissingTarget(m)) if m.starts_with("Usage")));
    }
    #[test] fn parse_skill() {
        use crate::stats::Trend;
        assert!(matches!(parse("skill fab lock"), Ok(Command::Skill { name, trend: Trend::Lock }) if name == "fab"));
        assert!(matches!(parse("skill Heavy Equipment RAISE"),
            Ok(Command::Skill { name, trend: Trend::Raise }) if name == "heavy equipment"));
    }
    #[test] fn parse_skill_errors() {
        assert!(matches!(parse("skill"),          Err(ParseError::MissingTarget(m)) if m.starts_with("Usage")));
        assert!(matches!(parse("skill fab"),      Err(ParseError::MissingTarget(m)) if m.starts_with("Usage")));
        assert!(matches!(parse("skill fab grow"), Err(ParseError::MissingTarget(m)) if m.starts_with("Usage")));
    }

    #[test] fn parse_study() {
        assert!(matches!(parse("study"), Ok(Command::Study(a)) if a.is_empty()));
        assert!(matches!(parse("study Archive Botany 10"), Ok(Command::Study(a)) if a == "archive botany 10"));
    }
    #[test] fn parse_study_rejects_symbols() {
        assert!(matches!(parse("study archive botany -5"), Err(ParseError::MissingTarget(m)) if m.starts_with("Usage")));
        assert!(matches!(parse("study archive bows & thrown"), Ok(Command::Study(a)) if a == "archive bows & thrown"));
    }

    #[test] fn parse_group_and_teach() {
        assert!(matches!(parse("group"), Ok(Command::Group(a)) if a.is_empty()));
        assert!(matches!(parse("group invite Bob"), Ok(Command::Group(a)) if a == "invite bob"));
        assert!(matches!(parse("teach Bob Navigation"), Ok(Command::Teach(a)) if a == "bob navigation"));
        assert!(matches!(parse("teach accept"), Ok(Command::Teach(a)) if a == "accept"));
        assert!(matches!(parse("teach bob"), Err(ParseError::MissingTarget(m)) if m.starts_with("Usage: teach")));
        assert!(matches!(parse("group invite"), Err(ParseError::MissingTarget(m)) if m.starts_with("Usage: group")));
    }

    #[test] fn parse_goto_player() {
        assert!(matches!(parse("goto Ashvarga"), Ok(Command::GotoPlayer(n)) if n == "ashvarga"));
        assert!(matches!(parse("goto 28"), Ok(Command::Teleport(_))));
        assert!(matches!(parse("goto ash-varga"), Err(ParseError::MissingTarget(m)) if m.starts_with("Usage: teleport")));
    }

    #[test] fn parse_role() {
        assert!(matches!(parse("role"), Ok(Command::Role(a)) if a.is_empty()));
        assert!(matches!(parse("role assign Ash MOD"), Ok(Command::Role(a)) if a == "assign ash mod"));
        assert!(matches!(parse("role grant mod"), Err(ParseError::MissingTarget(m)) if m.starts_with("Usage: role")));
    }

    #[test] fn parse_set() {
        assert!(matches!(parse("set Ashvarga Medicine 60"), Ok(Command::Set(a)) if a == "ashvarga medicine 60"));
        assert!(matches!(parse("set ashvarga 60"), Err(ParseError::MissingTarget(m)) if m.starts_with("Usage: set")));
    }

    // --- time / areainfo ---
    #[test] fn parse_time()            { assert!(matches!(parse("time"),          Ok(Command::Time))); }
    #[test] fn parse_time_with_args()  { assert!(matches!(parse("time now"),      Err(ParseError::MissingTarget(_)))); }
    #[test] fn parse_areainfo()        { assert!(matches!(parse("areainfo"),      Ok(Command::AreaInfo))); }
    #[test] fn parse_eventlog()        { assert!(matches!(parse("eventlog"),      Ok(Command::EventLog(20)))); }
    #[test] fn parse_eventlog_count()  { assert!(matches!(parse("eventlog 50"),   Ok(Command::EventLog(50)))); }
    #[test] fn parse_eventlog_bad()    { assert!(matches!(parse("eventlog lots"), Err(ParseError::MissingTarget(_)))); }
    #[test] fn parse_eventlog_zero()   { assert!(matches!(parse("eventlog 0"),    Err(ParseError::MissingTarget(_)))); }
    #[test] fn parse_areainfo_args()   { assert!(matches!(parse("areainfo 1 2"),  Err(ParseError::MissingTarget(_)))); }
    #[test] fn parse_t_is_still_tell() { assert!(matches!(parse("t bob hi"),      Ok(Command::Tell { .. }))); }
    #[test] fn parse_talk() {
        assert!(matches!(parse("talk Priya What about the Gate?"), Ok(Command::Talk(t)) if t == "Priya What about the Gate?"));
        assert!(matches!(parse("ta to priya"), Ok(Command::Talk(t)) if t == "priya"), "an optional 'to'");
        assert!(matches!(parse("talk TO priya"), Ok(Command::Talk(t)) if t == "priya"), "in any case");
    }
    #[test] fn parse_talk_nobody()  { assert!(matches!(parse("talk"),          Err(ParseError::MissingTarget(_)))); }
    #[test] fn parse_ask() {
        assert!(matches!(parse("ask gate guard about the South Gate"),
            Ok(Command::Ask(t)) if t == "gate guard about the South Gate"), "case kept");
        assert!(matches!(parse("a priya work"), Ok(Command::Ask(t)) if t == "priya work"));
    }
    #[test] fn parse_ask_incomplete() {
        assert!(matches!(parse("ask"),        Err(ParseError::MissingTarget(_))));
        assert!(matches!(parse("ask priya"),  Err(ParseError::MissingTarget(_))));
    }

    // --- mobgen ---
    #[test] fn parse_mobgen_no_args()   { assert!(matches!(parse("mobgen"),         Ok(Command::MobGen(None)))); }
    #[test] fn parse_mobgen_with_coords() {
        assert!(matches!(parse("mobgen 0 0 1"), Ok(Command::MobGen(Some((0, 0, 1))))));
    }
    #[test] fn parse_mobgen_bad_coords() { assert!(matches!(parse("mobgen 0 x 1"),  Err(ParseError::MissingTarget(_)))); }
    #[test] fn parse_mobgen_wrong_count() { assert!(matches!(parse("mobgen 0 1"),   Err(ParseError::MissingTarget(_)))); }

    // --- communication ---
    #[test] fn parse_say()            { assert!(matches!(parse("say hello"),      Ok(Command::Say(_)))); }
    #[test] fn parse_say_nothing()    { assert!(matches!(parse("say"),            Err(ParseError::MissingTarget(_)))); }
    #[test] fn parse_yell()           { assert!(matches!(parse("yell help"),      Ok(Command::Yell(_)))); }
    #[test] fn parse_shout_alias()    { assert!(matches!(parse("shout help"),     Ok(Command::Yell(_)))); }
    #[test] fn parse_yell_nothing()   { assert!(matches!(parse("yell"),           Err(ParseError::MissingTarget(_)))); }
    #[test] fn parse_gossip()         { assert!(matches!(parse("gossip hi all"),  Ok(Command::Gossip(_)))); }
    #[test] fn parse_gossip_nothing() { assert!(matches!(parse("gossip"),         Err(ParseError::MissingTarget(_)))); }
    #[test] fn parse_ooc()            { assert!(matches!(parse("ooc brb"),        Ok(Command::Ooc(_)))); }
    #[test] fn parse_ooc_nothing()    { assert!(matches!(parse("ooc"),            Err(ParseError::MissingTarget(_)))); }
    #[test] fn parse_faction_chat()   { assert!(matches!(parse("faction status?"),Ok(Command::FactionChat(_)))); }
    #[test] fn parse_faction_nothing(){ assert!(matches!(parse("faction"),        Err(ParseError::MissingTarget(_)))); }
    #[test]
    fn parse_whisper() {
        assert!(matches!(
            parse("whisper Bob hey there"),
            Ok(Command::Whisper { .. })
        ));
    }
    #[test] fn parse_whisper_no_target()  { assert!(matches!(parse("whisper"),     Err(ParseError::MissingTarget(_)))); }
    #[test] fn parse_whisper_no_message() { assert!(matches!(parse("whisper Bob"), Err(ParseError::MissingTarget(_)))); }
    #[test]
    fn parse_tell() {
        assert!(matches!(
            parse("tell Bob hey there"),
            Ok(Command::Tell { .. })
        ));
    }
    #[test]
    fn chat_keeps_original_case() {
        assert!(matches!(parse("say Hello BOB"), Ok(Command::Say(t)) if t == "Hello BOB"));
        assert!(matches!(parse("GOSSIP Hi All"), Ok(Command::Gossip(t)) if t == "Hi All"));
        assert!(matches!(
            parse("tell Bob Meet At The Gate"),
            Ok(Command::Tell { target, text }) if target == "Bob" && text == "Meet At The Gate"
        ));
    }
    #[test]
    fn non_chat_arguments_are_lowercased() {
        assert!(matches!(parse("GET Knife"), Ok(Command::Get(t)) if t == "knife"));
        assert!(matches!(parse("Look North"), Ok(Command::Look(Some(Direction::North)))));
    }
    #[test]
    fn tab_separates_verb_from_arguments() {
        assert!(matches!(parse("say\thello"), Ok(Command::Say(t)) if t == "hello"));
    }
    #[test] fn parse_shutdown_full_word()   { assert!(matches!(parse("shutdown"), Ok(Command::Shutdown))); }
    #[test] fn parse_shutdown_uppercase()   { assert!(matches!(parse("SHUTDOWN"), Ok(Command::Shutdown))); }
    #[test] fn parse_sh_is_not_shutdown()   { assert!(!matches!(parse("sh hi"),    Ok(Command::Shutdown))); }
    #[test] fn parse_shut_is_not_shutdown() { assert!(!matches!(parse("shut"),     Ok(Command::Shutdown))); }
    #[test] fn parse_reb_is_not_reboot()    { assert!(!matches!(parse("reb"),      Ok(Command::Reboot))); }
    #[test] fn parse_reboot_full_word()     { assert!(matches!(parse("reboot"),    Ok(Command::Reboot))); }
    #[test] fn parse_r_is_read()            { assert!(matches!(parse("r sign"),    Ok(Command::Read(_)))); }
    #[test] fn parse_rem_is_remove()        { assert!(matches!(parse("rem vest"),  Ok(Command::Remove(_)))); }
    #[test] fn parse_o_is_ooc()             { assert!(matches!(parse("o brb"),     Ok(Command::Ooc(_)))); }
    #[test] fn parse_tell_no_target()  { assert!(matches!(parse("tell"),     Err(ParseError::MissingTarget(_)))); }
    #[test] fn parse_tell_no_message() { assert!(matches!(parse("tell Bob"), Err(ParseError::MissingTarget(_)))); }

    // --- help ---
    #[test] fn parse_help()       { assert!(matches!(parse("help"),      Ok(Command::Help(None)))); }
    #[test] fn parse_help_topic() { assert!(matches!(parse("help look"), Ok(Command::Help(Some(_))))); }
    #[test] fn parse_help_short() { assert!(matches!(parse("h"),         Ok(Command::Help(None)))); }

    // --- quit ---
    #[test] fn parse_quit()      { assert!(matches!(parse("quit"), Ok(Command::Quit))); }
    #[test] fn parse_quit_short(){ assert!(matches!(parse("q"),    Ok(Command::Quit))); }
    #[test] fn parse_exit() {
        assert!(matches!(parse("exit"), Ok(Command::Exit)));
        assert!(matches!(parse("exit north"), Err(ParseError::MissingTarget(m)) if m.starts_with("'exit' takes nothing")));
    }
    #[test] fn exit_with_a_direction_does_not_quit() {
        assert!(matches!(parse("exit north"), Err(ParseError::MissingTarget(m)) if m.contains("type the direction")));
        assert!(matches!(parse("quit now"), Err(ParseError::MissingTarget(m)) if m.starts_with("'quit' takes nothing")));
    }
    #[test] fn tell_and_whisper_accept_tabs() {
        assert!(matches!(parse("tell\tBob\thi there"), Ok(Command::Tell { target, text }) if target == "Bob" && text == "hi there"));
        assert!(matches!(parse("whisper Bob\thi"), Ok(Command::Whisper { target, text }) if target == "Bob" && text == "hi"));
    }
    #[test] fn parse_enter() {
        assert!(matches!(parse("enter north"), Ok(Command::Enter(Direction::North))));
        assert!(matches!(parse("enter"), Err(ParseError::MissingTarget(m)) if m.starts_with("Enter which way")));
    }
    #[test] fn parse_search() {
        assert!(matches!(parse("search"), Ok(Command::Search)));
        assert!(matches!(parse("search crate"), Err(ParseError::MissingTarget(_))));
    }

    #[test] fn parse_wmap() {
        assert!(matches!(parse("wmap"), Ok(Command::WorldMap)));
        assert!(matches!(parse("worldmap"), Ok(Command::WorldMap)));
        assert!(matches!(parse("wmap big"), Err(ParseError::MissingTarget(_))));
    }
    #[test] fn parse_reboot() {
        assert!(matches!(parse("reboot"), Ok(Command::Reboot)));
        assert!(matches!(parse("reboot refresh"), Ok(Command::RebootRefresh)));
        assert!(matches!(parse("reboot now"), Err(ParseError::UnknownCommand(_))));
    }

    // --- whitespace and case ---
    #[test] fn parse_trims_whitespace() { assert!(matches!(parse("  look  "), Ok(Command::Look(None)))); }
    #[test] fn parse_case_insensitive() { assert!(matches!(parse("GO NORTH"), Ok(Command::Go(Direction::North)))); }
    #[test] fn parse_mixed_case()       { assert!(matches!(parse("Look"),     Ok(Command::Look(None)))); }

    // --- errors ---
    #[test] fn parse_empty()           { assert!(matches!(parse(""),           Err(ParseError::Empty))); }
    #[test] fn parse_whitespace_only() { assert!(matches!(parse("   "),        Err(ParseError::Empty))); }
    #[test] fn parse_go_alone()        { assert!(matches!(parse("go"),         Err(ParseError::MissingDirection))); }
    #[test] fn parse_go_bad_dir()      { assert!(matches!(parse("go sideways"),Err(ParseError::UnknownDirection(_)))); }
    #[test] fn parse_unknown_command() { assert!(matches!(parse("fly"),        Err(ParseError::UnknownCommand(_)))); }
}
