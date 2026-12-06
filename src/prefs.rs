//! Player preferences, shown and set with `pref`. A new preference is one more
//! entry in `PREFS`.

use crate::color::escape_player_text;
use crate::game::GameState;
use crate::mob::Player;
use crate::pager::{self, PAGE_LENGTH_RANGE, PAGE_WIDTH_RANGE};

struct PrefDef {
    name:        &'static str,
    description: &'static str,
    values:      &'static str,
    show:        fn(&GameState, u32) -> String,
    set:         fn(&mut Player, &str) -> Result<(), String>,
}

const PREFS: &[PrefDef] = &[
    PrefDef {
        name:        "pagelength",
        description: "Lines shown before a --More-- prompt.",
        values:      "10-200, off (never pause), auto (fit your client's window)",
        show:        show_page_length,
        set:         |p, v| { p.preferred_page_length = parse_size(v, PAGE_LENGTH_RANGE, true)?; Ok(()) },
    },
    PrefDef {
        name:        "pagewidth",
        description: "Your screen width in characters; long lines count as several when paging.",
        values:      "40-250, auto (your client's window)",
        show:        show_page_width,
        set:         |p, v| { p.preferred_page_width = parse_size(v, PAGE_WIDTH_RANGE, false)?; Ok(()) },
    },
];

/// `auto` clears the preference (None); `off` is stored as 0.
fn parse_size(value: &str, range: std::ops::RangeInclusive<u16>, allow_off: bool) -> Result<Option<u16>, String> {
    match value {
        "auto"             => Ok(None),
        "off" if allow_off => Ok(Some(0)),
        v => match v.parse::<u16>() {
            Ok(n) if range.contains(&n) => Ok(Some(n)),
            _                           => Err(format!("{} is not allowed.", escape_player_text(v))),
        },
    }
}

fn source(preferred: Option<u16>, usable: Option<u16>) -> String {
    match (preferred, usable) {
        (Some(_), _)    => "your setting".to_string(),
        (None, Some(n)) => format!("your client reports {n}"),
        (None, None)    => "default; your client did not report a size".to_string(),
    }
}

fn show_page_length(state: &GameState, client_id: u32) -> String {
    let preferred = state.players.get(&client_id).and_then(|p| p.preferred_page_length);
    let reported = state.reported_windows.get(&client_id).map(|&(_, h)| h);
    match state.page_size(client_id).0 {
        None    => "off (your setting)".to_string(),
        Some(n) => format!("{n} lines ({})", source(preferred, pager::usable_height(reported))),
    }
}

fn show_page_width(state: &GameState, client_id: u32) -> String {
    let preferred = state.players.get(&client_id).and_then(|p| p.preferred_page_width);
    let reported = state.reported_windows.get(&client_id).map(|&(w, _)| w);
    format!("{} characters ({})", state.page_size(client_id).1, source(preferred, pager::usable_width(reported)))
}

/// Exact name, or a prefix that matches only one preference.
fn find(name: &str) -> Result<&'static PrefDef, String> {
    if let Some(def) = PREFS.iter().find(|d| d.name == name) {
        return Ok(def);
    }
    let matches: Vec<_> = PREFS.iter().filter(|d| d.name.starts_with(name)).collect();
    match matches[..] {
        [def] => Ok(def),
        []    => Err(format!("There is no preference called '{}'. Type 'pref' to list them.\n",
            escape_player_text(name))),
        _     => Err(format!("'{}' could mean {}. Be more specific.\n", escape_player_text(name),
            matches.iter().map(|d| d.name).collect::<Vec<_>>().join(" or "))),
    }
}

pub fn cmd_pref(name: Option<&str>, value: Option<&str>, client_id: u32, state: &mut GameState) -> String {
    let Some(name) = name else {
        let mut out = String::from("Your preferences:\n");
        for def in PREFS {
            out.push_str(&format!("  {:<12}{}\n", def.name, (def.show)(state, client_id)));
        }
        out.push_str("Type 'pref <name>' for details, or 'pref <name> <value>' to change one.\n");
        return out;
    };
    let def = match find(name) {
        Ok(d)  => d,
        Err(e) => return e,
    };
    let Some(value) = value else {
        return format!("{}: {}\n  {}\n  Values: {}\n", def.name, (def.show)(state, client_id), def.description, def.values);
    };
    let Some(player) = state.players.get_mut(&client_id) else {
        return "(You don't exist. This is a bug.)\n".to_string();
    };
    match (def.set)(player, value) {
        Ok(())   => format!("{} is now {}.\n", def.name, (def.show)(state, client_id)),
        Err(why) => format!("{why} {} takes: {}.\n", def.name, def.values),
    }
}
