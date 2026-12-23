# Combat & Organic Mob Stats

Status: **Ready for Phase 1** — all design questions settled (2026-12-23).

Connects to:
- `design/mobs.md` — region spawning, life stages, mating, persistence
- `design/player-stats.md` — the shared six stats (`STR`, `DEX`, `CON`, `INT`, `WIS`, `CHA`), HP/stamina, and Eye stats (`Attunement`, `Exposure`, `Composure`, `Friction`)
- `design/skills.md` — `Melee`, `Firearms`, `Bows & Thrown`, `Unarmed`, `Tactics`, `Butchery`, `Surgery`
- `design/death.md` — corpses, lingering pattern, cloning stations, clone sickness
- `memory/lore_biology.md` — triradial/hexaradial symmetry, field locus, coherence abilities

---

## Core Decisions (2026-12-23)

1. **Classic auto-attack rounds.** Type `kill <target>` to engage. Exchanges tick automatically every ~2.5 seconds while players watch, use consumables, swap gear, or `flee`.
2. **Unified 6 stats across players and mobs.** `STR`, `DEX`, `CON`, `INT`, `WIS`, and `CHA` mean the same thing on creatures as on characters — same modifier curve, same combat formulas.
3. **Emergent intelligence tiers.** Most species roll low `INT`, but **every mob template has a small chance to roll `INT > 8`** (higher for ancient hexaradial / high-coherence species):
   - **`INT 1–4` (Instinct):** attacks nearest target, flees strictly at `flee_threshold`.
   - **`INT 5–7` (Cunning):** pack coordination (`calls_for_help`), picks weaker/wounded targets, flees slightly smarter.
   - **`INT 8–9` (Clever):** avoids obvious ambushes / low-odds fights; remembers threats.
   - **`INT 10–14` (Tool-user):** can equip/use simple tools or weapons to augment combat.
   - **`INT 15+` (Sapient / Custom Gear):** future tier — custom/crafted gear, complex tactics, possibly non-hostile or teachable interactions.
4. **Coherence & field abilities on mobs.** Because native Kepler-442b life has a **field locus** (`memory/lore_biology.md`), creatures carry a `coherence` / `attunement` rating driven by zone coherence and lineage:
   - Low coherence: physical attacks only.
   - Mid/high coherence (or `FoodChainTier::Coherence`): can trigger coherence abilities (e.g. a disorienting coherence pulse affecting `Exposure` / `Composure`, or `DamageType::Coherence` strikes).

---

## Organic Mob Stats

### Meaning of Each Stat for Fauna

| Stat | Combat & World Role | Primary Drivers in Generation |
|------|---------------------|-------------------------------|
| **STR** | Melee damage bonus, grapple/knockback | Size (`Tiny` → `Massive`), Tier (`Predator`/`Apex`) |
| **DEX** | Hit chance, dodge/defense, initiative, flee chance | Size (smaller = faster), Tier (stalkers/grazers) |
| **CON** | HP pool (`max_health`), stamina, poison/physical resist | Size, Integument (`Chitin`/`Crystal`) |
| **INT** | Target selection, pack tactics, tool/gear use (10+/15+) | Tier, rare breakout roll (`INT > 8`), coherence |
| **WIS** | Detection range, ambush awareness, coherence/psionic resist, flee judgement | Sensory organ (`Compound`/`CoherenceSensitive`/`EM`), coherence |
| **CHA** | Pack leadership (alphas), intimidation, `animal_handling`/taming, eerie presence | Tier (`Apex`/`Coherence`), rare breakout roll |

### Generation Flow

1. **Per species (`MonsterTemplate`):** stores optional `stat_ranges` (`[min, max]` per stat).
   - Hand-written templates (`data/zones/*.json`) can override any stat range.
   - Procedural templates (`mob_gen.rs`) compute ranges from `tier` + `size` + `integument` + `sensory` + `coherence`.
   - Each template gets a **small breakout chance** for higher `INT` (e.g., ~5% chance to bump `INT` into `9–12`, ~1% into `15+`, nudged upward by high coherence and `Hexaradial` / `Coherence` tier).
2. **Per individual (`MonsterInstance`):** rolls its own 6 stats inside the species' range when spawned.
   - Saved in `SavedMonster` so individuals keep their identity across restarts.
   - Future follow-up: offspring inherit the mean of both parents' stats ± small noise (connecting straight to trait drift in `design/mobs.md`).
3. **Life-stage scaling:**
   - `Juvenile`: physical stats (`STR`/`DEX`/`CON`) scaled down; HP at 0.4×.
   - `Adult`: peak (1.0×).
   - `Elder`: slight dip in `STR`/`DEX`/`CON` (HP at 0.8×); `INT`/`WIS`/`CHA` stay full or tick up by +1.

---

## Combat Loop (Phase 1 Scope)

### Commands
- **`kill <target>`** (alias `attack`): starts auto-attack combat with a mob in the same location.
- **`flee [direction]`**: attempts to break away (DEX / `Tactics` vs. opponent's DEX / `WIS`) and move to a random (or named) exit.

### Round Resolution (every ~2.5 s while anyone is fighting)
1. **Initiative:** ordered by `DEX` mod + `Tactics` bonus (+ small random roll).
2. **Attack roll:** `d20` (or `50 + ...` percentage check matching `training::attempt`) comparing attacker's skill (`Melee`/`Unarmed`/`Firearms`/`Bows & Thrown` or mob `attack`) + stat mod (`STR`/`DEX`) vs. defender's defense + `DEX` mod.
3. **Damage:** weapon or mob `damage_min..=damage_max` + `STR` mod (mitigated by armor/resistances/immunities).
4. **Coherence pulse (optional):** mobs with coherence ability may periodically substitute a pulse attack (`DamageType::Coherence`) dealing light damage + `Exposure`/`Composure` pressure.
5. **Skill training:** each real combat exchange calls `state.practise()` on the weapon skill (`Melee`, `Unarmed`, etc.) and `Tactics` — zero extra work for teaching or stat growth!
6. **Mob flee:** when a mob's HP% drops below `flee_threshold`, it attempts to move to an adjacent outdoor area.
7. **Defeat & loot:**
   - **Mob dies:** drops items from `loot_table` (using `chance_of_loot`) onto the floor and is removed from `state.monsters`.
   - **Player dies:** see open question below (full `design/death.md` cloning vs. temporary respawn at home while balancing).

---

## Phased Build Order

1. **Phase 1 — Mob Stats & Core Combat Loop:**
   - Add `MobStats` (6 stats + `coherence`) with ranges on `MonsterTemplate` and rolled values on `MonsterInstance` (persisted in `SavedMonster`).
   - Add `kill` / `flee` commands and a 2.5 s `combat_tick` interval in `server.rs`.
   - Wire `Melee` / `Unarmed` / `Tactics` training into combat rounds, mob fleeing, and loot drops on death.
2. **Phase 2 — Intelligence, Tools & Coherence Abilities:**
   - `INT 5+` pack/target behavior; `INT 10+` weapon/tool use; coherence pulse attacks affecting `Exposure`/`Composure`.
3. **Phase 3 — Death & Corpses ([death.md](death.md)):**
   - Corpses with gear, `Butchery` harvesting, 5-minute lingering pattern, cloning stations, clone sickness, on-spot resurrection.
4. **Phase 4 — Narration & Polish:**
   - Varied combat prose (cached LLM narration pools from `design/llm-integration.md`), `Attack`/`Hit`/`Death` events (`design/events.md`).

---

## Open Questions / Deferred Tuning

- **Fine-tune `consider_score()` and buckets later (noted 2026-12-23):** Phase 1 uses `current_hp + (STR_mod + DEX_mod)*4 + skill` vs `mob_hp + (mob_STR_mod + mob_DEX_mod)*4 + attack + defense`. Circle back later to fold in weapon damage, armor mitigation, mob damage/resistances/immunities, nearby packmates (`calls_for_help`/`INT >= 5`), and coherence/WIS/INT factors, and revisit the rating buckets (`+30/+12/-11/-29`).
- **Coherence abilities (Phase 2a built 2026-12-23):** **Resonance Pulse** (light `Coherence` damage + `Exposure` spike + `Composure` dip, stronger on attuned players, partially resisted by `WIS` + `Field Sense`) and **Field Mend** (small HP regen when `coherence >= 50`). Later candidates: Daze/Static, Resonant Lure, Hive-Call, Pattern Drain.

1. **Player death during Phase 1:** **Decided (2026-12-23):** keep it simple — respawn safely at home after falling, leaving a placeholder death message/drop; build full corpses & cloning ([death.md](death.md)) immediately after Phase 1 combat.
2. **Combat tick speed:** **Decided (2026-12-23): 2 seconds per round** (`PULSE_VIOLENCE`, matching classic DikuMUD / CircleMUD).
3. **Aggressive mobs:** **Decided (2026-12-23):** shared threat assessment (`consider`) drives both a future `consider <target>` command and mob aggro:
   - Low `INT` (`< 10`): attacks on sight when `aggressive` (sized up against the player, or with pack mates present).
   - High `INT` (`>= 10`): evaluates the player first; if likely to lose, declines to attack on sight (small chance to slip away rather than always bolting, so players can still engage).
   - **Pack help (`calls_for_help` or `INT >= 5`):** when engaged or hit, same-species adults in the same area can join the fight to help their packmate.
   - **Mob memory (grudges):** each `MonsterInstance` keeps a small list of `character_id`s that attacked it (persisted on `SavedMonster`). Creatures remember attackers while alive — low/mid `INT` may re-engage on sight, while `INT >= 10` pairs memory with `consider`. Memory dies with the individual.
