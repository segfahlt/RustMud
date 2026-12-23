//! `blaze <direction>`: forge a new outdoor trail into unmapped wilderness
//! inside the current zone, up to `zone.radius_steps`. Kicks off an async LLM
//! call (`area_description` in `data/world/ai.json`) while playing varied
//! trail-clearing beats, and only creates the new area (with two-way exits)
//! once the description arrives or falls back to a biome template.

use super::*;
use crate::ai::{AiReply, AiRequest, Purpose};
use crate::world::{Area, AreaRef, Direction};
use rand::Rng;

pub const USE: &str = "area_description";
const PRISTINE_STRIDE: u32 = 50;

/// An in-progress `blaze` waiting on trail-clearing beats and/or the LLM.
#[derive(Debug, Clone)]
pub struct PendingBlaze {
    pub zone:         HexCoord,
    pub from_area_id: u32,
    pub dir:          Direction,
    /// Remaining delay beats before completion may fire.
    pub beats_left:   u8,
    /// Ready `(name, description)` once the AI replies or falls back.
    pub ready:        Option<(String, String)>,
}

const START_LINES: &[&str] = &[
    "You break out your {tool} and start chopping a way {dir}.",
    "You grip your {tool} and begin hacking back the scrub to the {dir}.",
    "You put your {tool} to work, carving a rough trail {dir}.",
    "You ready your {tool} and set to clearing the growth to the {dir}.",
];

const MID_LINES: &[&str] = &[
    "You hack deeper into the brush to the {dir}.",
    "You push aside tangled stalks and loose stone, clearing ground {dir}.",
    "You chop steadily onward, widening the gap to the {dir}.",
];

fn pick_line(list: &[&str], dir: Direction, tool: Option<&str>) -> String {
    let idx = rand::thread_rng().gen_range(0..list.len());
    let mut s = list[idx].replace("{dir}", &dir.to_string());
    if let Some(t) = tool {
        s = s.replace("{tool}", t);
    }
    s
}

/// Finds a carried or wielded `ClearingTool`, returning its bare name
/// (e.g. `"machete"` instead of `"a machete"`).
fn find_clearing_tool(p: &Player, registry: &ObjectRegistry) -> Option<String> {
    let is_tool = |o: &ObjectInstance| {
        registry.get(&o.template_id)
            .filter(|t| t.flags.contains(&ObjectFlag::ClearingTool))
            .map(|t| {
                t.short.strip_prefix("an ")
                    .or_else(|| t.short.strip_prefix("a "))
                    .unwrap_or(&t.short)
                    .to_string()
            })
    };
    p.equipment.main_hand.as_ref().and_then(is_tool)
        .or_else(|| p.equipment.off_hand.as_ref().and_then(is_tool))
        .or_else(|| p.inventory.iter().find_map(is_tool))
}

pub(super) fn cmd_blaze(dir: Direction, client_id: u32, state: &mut GameState) -> String {
    if matches!(dir, Direction::Up | Direction::Down) {
        return "You can only blaze a trail horizontally (n, s, e, w, ne, nw, se, sw).\n".to_string();
    }
    let Some((char_id, loc, tool)) = state.players.get(&client_id).map(|p| {
        (p.character_id.clone(), p.core.location, find_clearing_tool(p, &state.world.object_registry))
    }) else {
        return String::new();
    };
    if state.pending_blazes.contains_key(&char_id) {
        return "You are already clearing a trail.\n".to_string();
    }
    let Some(cur_ref) = loc.as_area_ref() else {
        return "You can only blaze a trail outdoors.\n".to_string();
    };
    let Some(tool_name) = tool else {
        return "You need a clearing tool (such as a machete) to blaze a trail.\n".to_string();
    };
    let (zone_name, biome, coherence, radius_steps, cur_offset, cur_has_exit, next_id) = {
        let Some(zone) = state.world.get_zone(cur_ref.zone) else {
            return "You are nowhere.\n".to_string();
        };
        let Some(area) = zone.get_area(cur_ref.area_id) else {
            return "You are nowhere.\n".to_string();
        };
        let next_id = zone.area_ids().into_iter().max().unwrap_or(0) + 1;
        (
            zone.name.clone(),
            zone.biome_origin.clone(),
            zone.coherence,
            zone.radius_steps as u32,
            area.offset,
            area.exits.contains_key(&dir),
            next_id,
        )
    };
    if cur_has_exit {
        return format!("There is already a way {dir}. Just walk that way.\n");
    }
    if cur_offset.saturating_add(1) > radius_steps {
        return format!(
            "You have reached the edge of {zone_name} ({radius_steps} steps out). \
             Charting beyond the zone boundary isn't built yet.\n"
        );
    }

    let use_ai = state.ai.has_use(USE);
    let ready = if use_ai {
        let (system, user) = area_prompt(&zone_name, &biome, coherence, dir.opposite());
        state.ai_queue.push(AiRequest {
            use_name: USE.to_string(),
            client_id,
            character_id: char_id.clone(),
            purpose: Purpose::BlazeArea {
                zone: cur_ref.zone,
                from_area_id: cur_ref.area_id,
                dir,
            },
            system,
            user,
        });
        None
    } else {
        Some(generate_area_text(&biome, coherence, next_id, dir.opposite()))
    };

    state.pending_blazes.insert(char_id, PendingBlaze {
        zone: cur_ref.zone,
        from_area_id: cur_ref.area_id,
        dir,
        beats_left: 1,
        ready,
    });

    format!("{}\n", pick_line(START_LINES, dir, Some(&tool_name)))
}

/// Receives an async `BlazeArea` LLM reply and attaches the parsed description
/// (or deterministic fallback) to the waiting `PendingBlaze`.
pub fn on_reply(state: &mut GameState, reply: AiReply) {
    let Purpose::BlazeArea { zone, from_area_id, dir } = reply.purpose else { return };
    let (biome, coherence, next_id) = match state.world.get_zone(zone) {
        Some(z) => (z.biome_origin.clone(), z.coherence, z.area_ids().into_iter().max().unwrap_or(0) + 1),
        None => return,
    };
    let Some(pending) = state.pending_blazes.get_mut(&reply.character_id) else { return };
    if pending.zone != zone || pending.from_area_id != from_area_id || pending.dir != dir {
        return;
    }
    pending.ready = Some(match reply.result {
        Ok(text) => parse_area_reply(&text, &biome, coherence, next_id, dir.opposite()),
        Err(_)   => generate_area_text(&biome, coherence, next_id, dir.opposite()),
    });
}

/// Advances pending trail-clearing actions by one beat (~1.5s). When the final
/// beat has played AND the description is ready, creates the area, links
/// two-way exits, trains Navigation/Conditioning, and tells the player.
pub fn tick_blazes(state: &mut GameState) {
    let keys: Vec<String> = state.pending_blazes.keys().cloned().collect();
    let mut finished = Vec::new();
    for char_id in keys {
        let Some(client_id) = state.client_for_character(&char_id) else {
            finished.push(char_id);
            continue;
        };
        let Some(pending) = state.pending_blazes.get_mut(&char_id) else { continue };
        if pending.beats_left > 0 {
            pending.beats_left -= 1;
            let dir = pending.dir;
            state.push_outbox(client_id, format!("{}\n", pick_line(MID_LINES, dir, None)));
            continue;
        }
        if pending.ready.is_none() {
            continue;
        }
        let pending = state.pending_blazes.remove(&char_id).unwrap();
        let (name, description) = pending.ready.unwrap();
        finish_blaze(client_id, pending.zone, pending.from_area_id, pending.dir, name, description, state);
    }
    for char_id in finished {
        state.pending_blazes.remove(&char_id);
    }
}

fn finish_blaze(
    client_id: u32,
    zone_coord: HexCoord,
    from_area_id: u32,
    dir: Direction,
    name: String,
    description: String,
    state: &mut GameState,
) {
    let cur_ref = AreaRef { zone: zone_coord, area_id: from_area_id };
    let (coherence, next_id, new_offset, already_exists) = {
        let Some(zone) = state.world.get_zone(zone_coord) else { return };
        let Some(area) = zone.get_area(from_area_id) else { return };
        let next_id = zone.area_ids().into_iter().max().unwrap_or(0) + 1;
        (zone.coherence, next_id, area.offset.saturating_add(1), area.exits.contains_key(&dir))
    };
    if already_exists {
        state.push_outbox(client_id, format!("A way {dir} is already clear.\n"));
        return;
    }
    let new_ref = AreaRef { zone: zone_coord, area_id: next_id };
    let mut new_area = Area {
        id: next_id,
        name: name.clone(),
        description,
        exits: [(dir.opposite(), cur_ref)].into_iter().collect(),
        stride: PRISTINE_STRIDE,
        offset: new_offset,
        generated: true,
        ..Area::default()
    };
    new_area.evolution.visit_count = 0;

    if let Some(zone) = state.world.get_zone_mut(zone_coord) {
        if let Some(cur) = zone.get_area_mut(from_area_id) {
            cur.exits.insert(dir, new_ref);
        }
        zone.add_area(new_area);
    }
    state.push_outbox(client_id, format!("{{G}}You have cleared a way {dir} toward {name}.{{/}}\n"));
    state.practise(client_id, "navigation", (coherence as f64) * 0.4);
    state.practise(client_id, "conditioning", 20.0);
}

fn area_prompt(zone_name: &str, biome: &str, coherence: u8, back: Direction) -> (String, String) {
    let system = "\
You write short outdoor area names and descriptions for a science-fiction \
text game set on an alien colony world called The Eye (deep purple/burgundy \
flora, K-type orange-red star, triradial/pentaradial life).

Rules:
- Output in exact format: NAME: <2-4 word Title Case name> | <2-3 sentence description>
- Third person, present tense. Never use 'you', 'your', or 'yours'.
- Include at least one non-visual sense (sound, smell, touch, or taste).
- Never force actions, emotions, or character history.
- No dynamic states (no creatures, no NPCs, no weather in progress).
- Plain text only: no quotes, no braces, no markdown, no color codes.
- Mention that ground leads back to the given direction.";
    let user = format!(
        "Zone: {zone_name}\nBiome: {biome}\nCoherence (0-100): {coherence}\n\
         Return direction: {back}\nWrite the new wilderness area."
    );
    (system.to_string(), user)
}

fn parse_area_reply(text: &str, biome: &str, coherence: u8, id: u32, back: Direction) -> (String, String) {
    let cleaned = text.trim();
    if let Some(rest) = cleaned.strip_prefix("NAME:")
        && let Some((name_part, desc_part)) = rest.split_once('|')
    {
        let name = name_part.trim().to_string();
        let desc = desc_part.trim().to_string();
        if !name.is_empty() && name.chars().count() <= 50 && desc.len() >= 20 {
            return (name, desc);
        }
    }
    let (fallback_name, _) = generate_area_text(biome, coherence, id, back);
    if cleaned.len() >= 20 {
        (fallback_name, cleaned.to_string())
    } else {
        generate_area_text(biome, coherence, id, back)
    }
}

/// Deterministic fallback following `.agents/skills/room-building/SKILL.md`.
pub(super) fn generate_area_text(biome: &str, coherence: u8, id: u32, back: Direction) -> (String, String) {
    let (names, bodies): (&[&str], &[&str]) = match biome {
        "crater_scrub" => (
            &["Ejecta Shelf", "Cinder Hollow", "Basalt Wash", "Ash Flats", "Fractured Rise", "Gravel Bench"],
            &[
                "Dark impact gravel crunches over buried stone, laced with pale metallic seams. A dry wind carries the sharp scent of iron dust across sparse tufts of purple lichen.",
                "Tilted slabs of vitrified rock break the open scrub, catching the orange-red light along glassy edges. Small grit skitters down the shaded hollows whenever the breeze turns.",
                "Shallow ridges of scorched ash curve between low mounds of fractured basalt. The air sits dry and faintly coppery, quiet except for the faint click of settling stone.",
            ],
        ),
        "coastal_scrub" => (
            &["Salt Barrens", "Kelp Shelf", "Spray Flats", "Burgundy Brush", "Brine Hollow", "Windward Ridge"],
            &[
                "Low pentaradial scrub presses thick across damp coastal soil, dark plum stalks rattling in the wind. Cool salt mist hangs low over the stones, carrying the steady hush of distant surf.",
                "Pale grit gives way to glossy mats of alien lichen slick with condensation. The breeze tastes faintly of brine and wet stone, rattling brittle seed pods along the ridges.",
                "Tangled crimson-black brush shelters shallow pools of brackish water between weathered ledges. Damp earth yields underfoot, steeped in the sharp, sweet smell of crushed kelp.",
            ],
        ),
        "deep_interior" => (
            &["Spiral Break", "Moss Shelf", "Amber Hollow", "Root Terrace", "Quiet Understory", "Glowing Reach"],
            &[
                "Tall spiral trunks arch over deep burgundy moss, breaking the orange-red sun into dim coins of light. Humid air smells of sweet resin and carries a faint, steady hum through the soil.",
                "Ribbed roots weave across spongy ground speckled with pale violet fungi. Cool stillness settles beneath the canopy, broken only by soft drips from overlapping fronds.",
                "Broad pentaradial ferns crowd a shallow dip lined with damp, glowing filaments. The ground vibrates faintly underfoot, cool against the skin and thick with the scent of wet fiber.",
            ],
        ),
        _ => (
            &["Unmarked Scrub", "Open Flats", "Outer Ridge", "Wild Hollow", "Broken Ground"],
            &[
                "Untrodden alien terrain stretches beneath the orange-red sky, scattered with dark stones and low burgundy growth. The wind carries an earthy, unfamiliar scent across the open ground.",
                "Uneven soil and weathered rock form a quiet shelf away from the settled perimeter. Sparse scrub rustles steadily in the cool breeze, giving little cover from the open sky.",
            ],
        ),
    };
    let name = names[(id as usize) % names.len()].to_string();
    let mut desc = bodies[(id as usize) % bodies.len()].to_string();
    if coherence >= 70 {
        desc.push_str(" Faint amber luminescence drifts low between the stems.");
    }
    desc.push_str(&format!(" Broken ground leads back to the {back}."));
    (name, desc)
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::test_support::*;

    fn give_machete(s: &mut GameState) {
        let tmpl = ObjectTemplate {
            id: "machete".into(),
            names: vec!["machete".into()],
            short: "a machete".into(),
            room_look: "A machete lies here.".into(),
            description: "A heavy-bladed machete.".into(),
            look: None,
            read: None,
            persist_state: false,
            category: ObjectCategory::Weapon,
            weight: Weight::Medium,
            volume: Volume::Medium,
            material: Material::Metal,
            flags: vec![ObjectFlag::ClearingTool],
            value: 30,
            equip_slot: None,
            health_restore: 0,
            consume_message: None,
            treatment: None,
            study: None,
            teaches: None,
            capacity: 0,
            state_lines: None,
            permanence: None,
            minimum_stage: None,
            coherence_driven: false,
            connects_to_room: None,
            direction: None,
        };
        s.world.object_registry.insert("machete".into(), tmpl);
        s.players.get_mut(&CLIENT).unwrap().inventory.push(ObjectInstance::new("machete"));
    }

    #[test]
    fn blaze_stages_beats_creates_two_way_exit_and_respects_radius_steps() {
        let mut s = make_state();
        let coord = HexCoord::new(0, 0);
        {
            let z = s.world.get_zone_mut(coord).unwrap();
            z.radius_steps = 1;
            z.biome_origin = "crater_scrub".into();
        }
        s.players.get_mut(&CLIENT).unwrap().core.location = PlayerLocation::area(coord, 1);

        // Refused without a clearing tool
        assert!(execute(Command::Blaze(Direction::East), CLIENT, &mut s).0.contains("need a clearing tool"));
        give_machete(&mut s);

        // Start blazing east (no AI configured -> fallback ready immediately, 1 mid beat before completion).
        let start_out = execute(Command::Blaze(Direction::East), CLIENT, &mut s).0;
        assert!(start_out.contains("machete"), "{start_out}");
        assert!(s.world.get_area(AreaRef { zone: coord, area_id: 1 }).unwrap().exits.get(&Direction::East).is_none());
        assert!(execute(Command::Blaze(Direction::North), CLIENT, &mut s).0.contains("already clearing"));

        // Beat 1: mid message
        tick_blazes(&mut s);
        let mid = s.take_outbox();
        assert_eq!(mid.len(), 1);
        assert!(s.world.get_area(AreaRef { zone: coord, area_id: 1 }).unwrap().exits.get(&Direction::East).is_none());

        // Beat 2: completes and links two-way exits
        tick_blazes(&mut s);
        let done: String = s.take_outbox().into_iter().map(|(_, t)| t).collect();
        assert!(done.contains("You have cleared a way east"), "{done}");
        let new_ref = s.world.get_area(AreaRef { zone: coord, area_id: 1 }).unwrap().exits[&Direction::East];
        assert_eq!(s.world.get_area(new_ref).unwrap().exits[&Direction::West].area_id, 1);

        // Walk east and verify radius_steps = 1 blocks blazing further
        execute(Command::Go(Direction::East), CLIENT, &mut s);
        assert!(execute(Command::Blaze(Direction::East), CLIENT, &mut s).0.contains("edge of"));
    }

    #[test]
    fn blaze_refuses_indoors_and_parses_ai_reply() {
        let mut s = make_state();
        s.players.get_mut(&CLIENT).unwrap().core.location = PlayerLocation::room(ROOM_ID);
        assert!(execute(Command::Blaze(Direction::North), CLIENT, &mut s).0.contains("only blaze a trail outdoors"));

        let (name, desc) = parse_area_reply(
            "NAME: Glassy Ridge | Dark shards crunch underfoot in a cold iron-scented wind. Broken ground leads back to the south.",
            "crater_scrub", 35, 7, Direction::South,
        );
        assert_eq!(name, "Glassy Ridge");
        assert!(desc.contains("Dark shards crunch"));
    }
}
