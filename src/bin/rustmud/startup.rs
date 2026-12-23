use super::*;

/// Loads everything the game needs, or exits with a message saying what is wrong.
pub(super) fn load_game() -> (GameState, WorldSave, AiRunner) {
    let mut world = load_world(Path::new("data")).unwrap_or_else(|e| {
        eprintln!("Error loading world: {e}");
        std::process::exit(1);
    });
    let missing = rustmud::world::mob_gen::missing_loot(&world.object_registry);
    if !missing.is_empty() {
        eprintln!("Error loading world:\n  {}", missing.join("\n  "));
        std::process::exit(1);
    }
    let time_cfg = TimeConfig::load(Path::new(CLOCK_CONFIG)).unwrap_or_else(|e| {
        eprintln!("Error loading clock settings: {e}");
        std::process::exit(1);
    });
    let creation = CreationConfig::load(Path::new(CREATION_CONFIG)).unwrap_or_else(|e| {
        eprintln!("Error loading character creation settings: {e}");
        std::process::exit(1);
    });
    let ai_cfg = AiConfig::load(Path::new(rustmud::ai::CONFIG_PATH)).unwrap_or_else(|e| {
        eprintln!("Error loading {}: {e}", rustmud::ai::CONFIG_PATH);
        std::process::exit(1);
    });
    let creation_errors = creation.validate(&world.object_registry);
    if !creation_errors.is_empty() {
        for e in &creation_errors {
            eprintln!("{CREATION_CONFIG}: {e}");
        }
        std::process::exit(1);
    }
    let stats_cfg = StatsConfig::load(Path::new(STATS_CONFIG)).unwrap_or_else(|e| {
        eprintln!("Error loading stats settings: {e}");
        std::process::exit(1);
    });
    let profession_ids: Vec<&str> = creation.professions.iter().map(|p| p.id.as_str()).collect();
    let stats_errors = stats_cfg.validate(&profession_ids);
    if !stats_errors.is_empty() {
        for e in &stats_errors {
            eprintln!("{STATS_CONFIG}: {e}");
        }
        std::process::exit(1);
    }
    let skills_cfg = SkillsConfig::load(Path::new(SKILLS_CONFIG)).unwrap_or_else(|e| {
        eprintln!("Error loading skills: {e}");
        std::process::exit(1);
    });
    let stages: Vec<&str> = stats_cfg.attunement_stages.iter().map(|s| s.name.as_str()).collect();
    let mut skills_errors = skills_cfg.validate(&profession_ids, &stages);
    skills_errors.extend(skills_cfg.treatment_problems(&world.object_registry));
    skills_errors.extend(skills_cfg.study_problems(&world.object_registry));
    skills_errors.extend(skills_cfg.teaches_problems(&world, &stages));
    if !skills_errors.is_empty() {
        for e in &skills_errors {
            eprintln!("{SKILLS_CONFIG}: {e}");
        }
        std::process::exit(1);
    }
    let help_topics = rustmud::help::HelpTopics::load(Path::new(HELP_TOPICS)).unwrap_or_else(|e| {
        eprintln!("Error loading help topics: {e}");
        std::process::exit(1);
    });
    let help_errors = help_topics.validate(&stats_cfg, &skills_cfg);
    if !help_errors.is_empty() {
        for e in &help_errors {
            eprintln!("{HELP_TOPICS}: {e}");
        }
        std::process::exit(1);
    }

    let mut save = load_world_save(Path::new(SAVE_PATH)).unwrap_or_else(|e| {
        eprintln!("Error loading save file {SAVE_PATH}: {e}");
        eprintln!("Refusing to start: continuing would overwrite saved progress.");
        let backup = backup_path(Path::new(SAVE_PATH));
        if backup.exists() {
            eprintln!("Repair the file or restore {} and restart.", backup.display());
        } else {
            eprintln!("Repair the file and restart (no backup exists yet).");
        }
        std::process::exit(1);
    });
    backup_world_save(Path::new(SAVE_PATH))
        .unwrap_or_else(|e| eprintln!("Could not back up save file: {e}"));
    match migrate_character_saves(&mut save, Path::new(PLAYERS_DIR)) {
        Ok(0) => {}
        Ok(n) => eprintln!("Moved {n} player record(s) from {SAVE_PATH} into {PLAYERS_DIR}/."),
        Err(e) => {
            eprintln!("Could not move player records into {PLAYERS_DIR}/: {e}");
            std::process::exit(1);
        }
    }

    // Restore player-blazed areas first so their floor objects and evolution
    // are restored along with the static areas below.
    rustmud::game::restore_blazed_areas_into(&mut world, save.blazed_areas.clone());

    // Restore floor object state from the saved snapshot. Areas and rooms not
    // present in the save keep their JSON-loaded initial state.
    let world_registry = world.object_registry.clone();
    for zone in world.zones_mut() {
        let coord = zone.coord;
        for area in zone.areas_mut() {
            let key = format!("{}:{}:{}", coord.q, coord.r, area.id);
            if let Some(objects) = save.area_objects.get(&key) {
                let (kept, dropped) = restore_floor(&area.objects, objects, &world_registry);
                for d in dropped {
                    eprintln!("Restore: removed {d} from area {key}");
                }
                area.objects = kept;
            }
            if let Some(evolution) = save.area_evolution.get(&key) {
                area.evolution = evolution.clone();
            }
        }
    }
    for (&room_id, room) in world.rooms.iter_mut() {
        if let Some(objects) = save.room_objects.get(&room_id) {
            let (kept, dropped) = restore_floor(&room.objects, objects, &world_registry);
            for d in dropped {
                eprintln!("Restore: removed {d} from room {room_id}");
            }
            room.objects = kept;
        }
    }

    let mut state     = GameState::new(world);
    state.creation    = creation;
    state.stats_cfg   = stats_cfg;
    state.skills_cfg  = skills_cfg;
    state.roles = rustmud::roles::Roles::load(Path::new(rustmud::roles::ROLES_FILE)).unwrap_or_else(|e| {
        eprintln!("Error loading roles: {e}");
        std::process::exit(1);
    });
    if let Err(e) = rustmud::roles::ensure_owner_record(Path::new(CHARS_DIR), Path::new(ACCOUNTS_DIR), Path::new(rustmud::roles::OWNER_FILE)) {
        eprintln!("Could not record the server's owner: {e}");
    }
    state.help_topics = help_topics;
    state.ai          = ai_cfg.clone();
    if ai_cfg.testing {
        eprintln!("AI testing mode is on: per-player AI limits are off ({}).", rustmud::ai::CONFIG_PATH);
    }
    let ai = AiRunner::new(ai_cfg);
    state.restore_generated_mobs(save.generated_mob_templates.clone());
    state.restore_monsters(save.monsters.clone());
    state.restore_corpses(save.corpses.clone());
    let now_ms = unix_ms_now();
    state.clock = match save.clock {
        Some(c) if c.real_minutes_per_game_day == 0 => {
            eprintln!("Error in save file {SAVE_PATH}: clock.real_minutes_per_game_day is 0.");
            eprintln!("Refusing to start: repair the file and restart.");
            std::process::exit(1);
        }
        Some(mut c) => {
            c.observe(now_ms);
            c.with_day_length(time_cfg.real_minutes_per_game_day, now_ms)
        }
        None => GameClock::start(now_ms, time_cfg.real_minutes_per_game_day),
    };
    state.time_cfg = time_cfg;
    eprintln!("Game time: {} (one game day = {} real minutes).",
        format_game_time(state.clock.now()), state.time_cfg.real_minutes_per_game_day);
    (state, save, ai)
}
