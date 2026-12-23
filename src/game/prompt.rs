//! Customizable player prompt with classic presets and dynamic tokens.

use super::look::area_exits;
use super::GameState;
use crate::world::{AreaRef, Direction, HexCoord, PlayerLocation};

pub const DEFAULT_PROMPT: &str = "<%hhp %ssp%t> ";
pub const MAX_PROMPT_LEN: usize = 120;

pub const PRESETS: &[(&str, &str, &str)] = &[
    ("default",  "<%hhp %ssp%t> ",               "Compact classic vitals + target HP%"),
    ("minimal",  "{c}>{/} ",                      "Bare chevron"),
    ("full",     "<%h/%Hhp %s/%Ssp %cc %ee%t> ",  "Vitals, Composure, Exposure + target"),
    ("explorer", "[%b] [%x] <%hhp %ssp> ",        "Location IDs, exits and vitals"),
    ("combat",   "<HP:%h/%H SP:%s/%S%t> ",        "Crisp combat readout"),
    ("brief",    "%h/%H %s/%S%t> ",               "Ultra-compact numbers only"),
    ("time",     "[%T] <%hhp %ssp%t> ",           "In-game clock, vitals + target"),
];

pub fn find_preset(name: &str) -> Option<(&'static str, &'static str)> {
    let lower = name.to_lowercase();
    PRESETS.iter()
        .find(|(k, _, _)| *k == lower)
        .map(|&(k, fmt, _)| (k, fmt))
}

fn dir_short(dir: Direction) -> &'static str {
    match dir {
        Direction::North     => "n",
        Direction::South     => "s",
        Direction::East      => "e",
        Direction::West      => "w",
        Direction::Up        => "u",
        Direction::Down      => "d",
        Direction::NorthEast => "ne",
        Direction::NorthWest => "nw",
        Direction::SouthEast => "se",
        Direction::SouthWest => "sw",
    }
}

fn color_pct(val: u32, max: u32, high: &str) -> String {
    let pct = if max > 0 { (val * 100) / max } else { 100 };
    let tag = if pct >= 70 { high } else if pct >= 35 { "Y" } else { "R" };
    format!("{{{tag}}}{val}{{/}}")
}

fn exits_string(loc: PlayerLocation, state: &GameState) -> String {
    let mut dirs: Vec<&'static str> = match loc {
        PlayerLocation::Area { zone_q, zone_r, area_id } => {
            area_exits(&state.world, AreaRef { zone: HexCoord::new(zone_q, zone_r), area_id })
                .into_iter()
                .map(|(d, _)| dir_short(d))
                .collect()
        }
        PlayerLocation::Room { room_id } => state.world.get_room(room_id)
            .map(|r| r.exits.keys().map(|&d| dir_short(d)).collect())
            .unwrap_or_default(),
    };
    if dirs.is_empty() {
        return "none".to_string();
    }
    dirs.sort_unstable();
    dirs.join(",")
}

fn place_name(loc: PlayerLocation, state: &GameState) -> &str {
    match loc {
        PlayerLocation::Area { zone_q, zone_r, area_id } => state.world
            .get_area(AreaRef { zone: HexCoord::new(zone_q, zone_r), area_id })
            .map_or("Unknown", |a| a.name.as_str()),
        PlayerLocation::Room { room_id } => state.world
            .get_room(room_id)
            .map_or("Unknown", |r| r.name.as_str()),
    }
}

/// Renders the prompt for `client_id` using their saved format (or `DEFAULT_PROMPT`).
pub fn render_prompt(client_id: u32, state: &GameState) -> String {
    let Some(p) = state.players.get(&client_id) else {
        return "{c}>{/} ".to_string();
    };
    let fmt = p.prompt.as_deref().unwrap_or(DEFAULT_PROMPT);
    render_format(fmt, client_id, state)
}

fn render_format(fmt: &str, client_id: u32, state: &GameState) -> String {
    let Some(p) = state.players.get(&client_id) else {
        return "{c}>{/} ".to_string();
    };
    let max_sp = p.max_stamina(&state.stats_cfg);
    let mut out = String::with_capacity(fmt.len() + 32);
    let mut chars = fmt.chars();
    while let Some(ch) = chars.next() {
        if ch != '%' {
            out.push(ch);
            continue;
        }
        let Some(tok) = chars.next() else {
            out.push('%');
            break;
        };
        match tok {
            '%' => out.push('%'),
            'h' => out.push_str(&color_pct(p.core.health, p.core.max_health, "G")),
            'H' => out.push_str(&p.core.max_health.to_string()),
            's' => out.push_str(&color_pct(p.stats.stamina, max_sp, "C")),
            'S' => out.push_str(&max_sp.to_string()),
            'c' => out.push_str(&format!("{}", p.stats.composure.round() as i32)),
            'e' => out.push_str(&format!("{}", p.stats.exposure.round() as i32)),
            'a' => out.push_str(&format!("{}", p.stats.attunement.round() as i32)),
            'i' => out.push_str(&p.study.insight.to_string()),
            'p' => match p.posture {
                crate::mob::player::Posture::Standing => {}
                crate::mob::player::Posture::Resting  => out.push_str("rest"),
                crate::mob::player::Posture::Sleeping => out.push_str("sleep"),
            },
            't' => {
                if let Some(tid) = p.combat_target
                    && let Some(m) = state.monsters.get(&tid).filter(|m| !m.dead)
                {
                    let pct = if m.core.max_health > 0 {
                        (m.core.health * 100) / m.core.max_health
                    } else {
                        0
                    };
                    let short = m.core.name
                        .split_whitespace()
                        .last()
                        .unwrap_or(&m.core.name);
                    out.push_str(&format!(" {{R}}[{short}:{pct}%]{{/}}"));
                }
            }
            'x' => out.push_str(&exits_string(p.core.location, state)),
            'r' => out.push_str(place_name(p.core.location, state)),
            'z' => match p.core.location {
                PlayerLocation::Area { zone_q, zone_r, .. } => out.push_str(&format!("{zone_q},{zone_r}")),
                PlayerLocation::Room { room_id } => {
                    let z = state.world.get_room(room_id)
                        .map_or("-", |r| r.breadcrumb_zone.as_str());
                    out.push_str(z);
                }
            },
            'A' => match p.core.location {
                PlayerLocation::Area { area_id, .. } => out.push_str(&area_id.to_string()),
                PlayerLocation::Room { .. } => out.push('-'),
            },
            'R' => match p.core.location {
                PlayerLocation::Room { room_id } => out.push_str(&room_id.to_string()),
                PlayerLocation::Area { .. } => out.push('-'),
            },
            'b' => match p.core.location {
                PlayerLocation::Area { zone_q, zone_r, area_id } => {
                    out.push_str(&format!("{{c}}q:{{y}}{zone_q} {{c}}r:{{y}}{zone_r} {{c}}a:{{y}}{area_id}{{/}}"));
                }
                PlayerLocation::Room { room_id } => {
                    out.push_str(&format!("{{c}}room:{{y}}{room_id}{{/}}"));
                }
            },
            'T' => {
                let secs = state.clock.now() % crate::clock::GAME_SECS_PER_DAY;
                out.push_str(&format!("{:02}:{:02}", secs / 3600, secs % 3600 / 60));
            }
            'n' => out.push('\n'),
            other => {
                out.push('%');
                out.push(other);
            }
        }
    }
    out
}

pub(super) fn cmd_prompt(args: &str, client_id: u32, state: &mut GameState) -> String {
    let trimmed = args.trim();
    if trimmed.is_empty() {
        let current = state.players.get(&client_id)
            .and_then(|p| p.prompt.as_deref())
            .unwrap_or(DEFAULT_PROMPT)
            .to_string();
        let preview = render_format(&current, client_id, state);
        let shown_current = crate::color::escape_player_text(&current);
        let mut out = format!(
            "{{W}}Prompt{{/}}\n{{K}}{}{{/}}\n\
             {{c}}Current:{{/}} {shown_current}\n\
             {{c}}Preview:{{/}} {preview}\n\n\
             {{c}}Presets:{{/}}\n",
            "─".repeat(48)
        );
        for (name, fmt, desc) in PRESETS {
            out.push_str(&format!("  {{y}}{name:<10}{{/}} {desc:<38} {{K}}{fmt}{{/}}\n"));
        }
        out.push_str(
            "\n{c}Tokens:{/}\n\
             \x20 {y}%h/%H{/} HP / max      {y}%s/%S{/} stamina / max   {y}%t{/}  target HP%\n\
             \x20 {y}%c{/}    composure     {y}%e{/}    exposure        {y}%a{/}  attunement\n\
             \x20 {y}%i{/}    insight       {y}%p{/}    posture         {y}%r{/}  room name\n\
             \x20 {y}%x{/}    exits         {y}%T{/}    game time       {y}%n{/}  newline\n\
             \x20 {y}%z{/}    zone #        {y}%A{/}    area #          {y}%R{/}  room #\n\
             \x20 {y}%b{/}    breadcrumb    {y}%%{/}    literal %\n\n\
             Use {y}prompt <preset>{/} or {y}prompt <custom format>{/}.\n"
        );
        return out;
    }

    if let Some((name, fmt)) = find_preset(trimmed) {
        if let Some(p) = state.players.get_mut(&client_id) {
            p.prompt = if name == "default" { None } else { Some(fmt.to_string()) };
        }
        let preview = render_format(fmt, client_id, state);
        return format!("{{g}}Prompt set to preset '{name}'.{{/}} Preview: {preview}\n");
    }

    let cleaned: String = trimmed.chars()
        .filter(|c| !c.is_control())
        .take(MAX_PROMPT_LEN)
        .collect();
    // Keep one trailing space if the player typed a raw format ending in a symbol like `>`.
    let final_fmt = if args.ends_with(' ') || cleaned.ends_with("%n") {
        if args.ends_with(' ') { format!("{cleaned} ") } else { cleaned }
    } else {
        format!("{cleaned} ")
    };
    if let Some(p) = state.players.get_mut(&client_id) {
        p.prompt = Some(final_fmt.clone());
    }
    let preview = render_format(&final_fmt, client_id, state);
    format!("{{g}}Prompt updated.{{/}} Preview: {preview}\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::test_support::*;

    #[test]
    fn default_prompt_shows_vitals_and_target() {
        let mut s = make_state();
        let loc = start_loc();
        let p = s.players.get_mut(&CLIENT).unwrap();
        p.core.location = loc;
        p.core.max_health = 50;
        p.core.health = 25;
        p.stats.stamina = 40;
        let rendered = crate::color::colorize(&render_prompt(CLIENT, &s), false);
        assert!(rendered.contains("25hp") && rendered.contains("40sp"), "{rendered}");

        let tmpl: crate::world::MonsterTemplate = serde_json::from_value(serde_json::json!({
            "id": "grazer", "names": ["grazer"], "short": "an ash grazer",
            "description": "d", "room_look": "l", "health_min": 20, "health_max": 20,
            "combat": { "attack": 1, "defense": 1, "damage_min": 1, "damage_max": 2, "xp_value": 5 }
        })).unwrap();
        let mut m = crate::mob::MonsterInstance::spawn(7, &tmpl, loc);
        m.core.health = 10;
        m.core.max_health = 20;
        s.monsters.insert(7, m);
        s.players.get_mut(&CLIENT).unwrap().combat_target = Some(7);
        let in_combat = crate::color::colorize(&render_prompt(CLIENT, &s), false);
        assert!(in_combat.contains("[grazer:50%]"), "{in_combat}");
    }

    #[test]
    fn presets_and_custom_formats_save_and_render() {
        let mut s = make_state();
        s.players.get_mut(&CLIENT).unwrap().core.location = start_loc();
        let out = cmd_prompt("explorer", CLIENT, &mut s);
        assert!(out.contains("explorer"), "{out}");
        let exp = crate::color::colorize(&render_prompt(CLIENT, &s), false);
        assert!(exp.contains("q:0 r:0 a:1") && exp.contains("n"), "{exp}");

        cmd_prompt("[%T] %p %h/%H%%>", CLIENT, &mut s);
        let custom = crate::color::colorize(&render_prompt(CLIENT, &s), false);
        assert!(custom.contains(':') && custom.contains("%>"), "{custom}");

        cmd_prompt("default", CLIENT, &mut s);
        assert_eq!(s.players[&CLIENT].prompt, None);

        cmd_prompt("[%z|%A|%R|%b]>", CLIENT, &mut s);
        let area_loc = crate::color::colorize(&render_prompt(CLIENT, &s), false);
        assert!(area_loc.contains("[0,0|1|-|q:0 r:0 a:1]>"), "{area_loc}");

        s.players.get_mut(&CLIENT).unwrap().core.location = PlayerLocation::room(ROOM_ID);
        let room_loc = crate::color::colorize(&render_prompt(CLIENT, &s), false);
        assert!(room_loc.contains("[Test Zone|-|10|room:10]>"), "{room_loc}");
    }
}
