# Skills

Status: **Draft** (2026-12-08). Build step 1 is in the game (2026-12-08): the
58 skills in `data/world/skills.json`, saving, profession starting skills,
`skills`, `skill <name> raise|lower|lock` and GMCP `Char.Skills`. Not yet: any
gains (practice, study, teaching, salvage), the cap's raise and lower at work,
and `skills::attempt`.
Stats and vitals are in `design/player-stats.md`.

---

## Summary

- Skills are how a character grows. There is no level and no experience
  ladder.
- **Every skill is open to everyone from the start.** There are no world locks
  or unlocks and no hard prerequisites. Someone may learn smelting before
  anyone has a smelter, or robotics before anyone can build a robot; that is
  their choice.
- Skills are learned four ways: **practice**, **study**, **salvage and
  tinkering**, and **teaching**. Study takes a skill only to 30. A teacher can
  take a student to 30 below the teacher's own value, a little each day.
  Beyond those, a skill rises only through real practice.
- A **total skill cap** means no one can be good at everything. Players choose
  which skills rise, fall or stay fixed.
- **Crafting is skills.** Every crafting discipline is a skill under the same
  rules and the same cap.
- Commands: `skills`, `skill <name> raise|lower|lock`.

Every number below is a starting proposal, kept in `data/world/skills.json`.

---

## An organic world

The world evolves with its players. What people mostly do shifts over time:
first **survival**, then **building** a society, then **wealth and power**
through industry. Nothing enforces this. It happens because of what players
build and learn.

The skill list below is grouped by the era in which each skill usually
**becomes useful**, not when it becomes available. All of them are visible
and learnable on day one, which gives players long-term goals.

The game must stay playable with only a few players:

- Every chain of making things can be done alone at a basic level.
- A few **bootstrap stations** in Firstfall (a small fab, a field kitchen, a
  medical bay, a workbench) let anyone practise the low end of most crafting
  skills. They are slow and make only basic quality, so better stations are
  worth building, but never required.
- NPCs are fallback teachers and traders when no one else is online.
- No era needs a crowd to reach. A crowd only gets there faster.

---

## Values and ranks

A skill runs from **0.0 to 100.0**, shown to one decimal. Ranks give the
number a name:

| Value | Rank |
|-------|------|
| 0 | Untrained |
| 0.1–19.9 | Novice |
| 20–39.9 | Competent |
| 40–59.9 | Skilled |
| 60–79.9 | Expert |
| 80–94.9 | Master |
| 95–100 | Legendary |

An untrained skill can still be attempted, at a penalty, unless the skill
says otherwise (Surgery, Explosives and Psionics cannot be used untrained).

---

## How skills are learned

### 1. Practice

Using the skill on real tasks. The main path, and the only one that reaches
the top.

- Each use on a task with a **difficulty** may grant a gain of 0.1.
- **Only real challenges count.** No gain when the task is far below the
  skill (difficulty more than 25 below the value). This stops repeating
  trivial actions to grind.
- **Chance:** proposed `0.25 × (1 - value / 120)`, so about 25% near zero and
  about 4% near 100. Failing a hard task still has a chance.
- **Per-skill cooldown:** at most one gain per skill per 30 real seconds, so a
  scripted loop gains no faster than a person.

### 2. Study

Earth knowledge: the PERI archive, data chips and, later, manuals. An
engineer can study robotics long before anyone builds a robot.

Study is instant; earning it takes the time (decided 2026-12-09, so nobody
sits alone in a room for twenty minutes on a quiet server):

- **Insight** is earned by playing: one for every 4 active minutes (a
  minute in which the player did something: moving, handling items,
  talking, searching, studying; `Command::acts`). Looking, lists, settings
  and staff commands count for nothing, nor does a command identical to the
  last one that counted, so a client trigger repeating one command earns
  nothing (decided 2026-12-10). A move counts whenever the player actually
  changes place, repeated or not, and one that goes nowhere counts for
  nothing. Idle time earns nothing. A
  character holds at most 100, shown on `score`, saved with the character.
- **`study <archive|chip> <skill> [insight]`** spends it at once. A data chip
  teaches its own skills at the specialist rate, 1 Insight per 0.1; the
  archive teaches any skill except the body and field (coherence) groups,
  at the general rate, 2 per 0.1. Without an amount, as much as the player
  has goes in. `study` alone shows the bank and what can be studied here.
- **Where:** PERI archive terminals (a fixture, `data/objects/study.json`)
  in the Perihelion's corridor and Firstfall's Records Room; data chips are
  read at a terminal or on a datapad, which every new character's locker
  holds. Each chip lists its skills in its `study` field.
- Study fills only free room under the total cap, and only skills set to
  raise; it does not give way from lowering skills and does not roll stat
  growth. It is the one way to open a skill that cannot be used untrained,
  such as Surgery, short of a teacher.
- Reaching 30 from 0 costs 300 Insight from a chip (about 20 hours of active
  play) or 600 from the archive. All numbers are in `training.study` in
  `data/world/skills.json`.

### 3. Salvage and tinkering

Taking things apart and fixing them is practice too. Stripping a broken drone
trains Robotics; repairing a generator trains Power Engineering. Earth gear,
the Perihelion's shuttle and wreckage are the first material, so the advanced
skills have something to work on before anyone can make anything advanced.

### 4. Teaching

Teaching is practice with someone beside you who knows how (decided
2026-12-09). Nobody stands still for it: a teacher and a student group up
and go about the work together, and the student learns faster by doing.

**Between players (built first):**

- **Group:** teacher and student must be in the same group (`group invite`,
  `group accept`, `group leave`).
- **Session:** `teach <player> <skill>` offers one; the student types
  `teach accept`. The teacher must be more than 30 above the student.
- **The effect:** while the session lasts, each time the student uses the
  skill for real with the teacher in the same place, the gain chance is
  multiplied (3×, `training.teaching.multiplier`). The challenge rule and
  the cooldown still apply, so the student must be doing real work. Any
  skill that gains through use can be taught this way: as combat, crafting
  and the rest arrive, their skills become teachable with no extra work.
- **How far:** the faster gains stop at **30 below the teacher's value**
  (a 60 teacher to 30, a 100 teacher to 70), and after **1.0 point per
  student per skill per real day** (days start at midnight UTC), saved with
  the character. Ordinary
  practice goes on after either.
- **Ends** when either leaves the group or logs out, or either types
  `teach stop` (which also withdraws an offer not yet accepted); a student
  who accepts another teacher in the same skill ends the first lesson, and
  that teacher is told. The lesson also ends when the day's 1.0 is used;
  practice goes on at the ordinary rate.
- **What the teacher gets:** whatever they charge, set by the players.
  Teaching does not raise the teacher's own skill.

**Teachers in the world (planned, not built):** teaching should be organic,
found throughout the world and not only at dedicated teachers.

- One data block that any teacher can carry: NPC templates, creature
  templates and objects (ruins, monuments):
  `"teaches": {"skills": {"medicine": 60}, "needs": {"attunement": "developed"}}`.
  The numbers are the teacher's own values, so the 30-below ceiling applies;
  `needs` gates who can learn at all, so a coherence-native creature or a
  Precursor ruin teaches only the highly attuned.
- A player learns from them with `learn <skill> from <teacher>` (`learn`
  alone lists what is offered here), spending Insight at once like study,
  but up to the teacher's ceiling instead of 30, under the same once-a-day
  limit. An NPC cannot walk the trail with a player, so Insight stands in
  for the shared work.
- Later: prices once the economy exists, travelling NPCs once NPCs move,
  creature teachers once creatures can be approached safely, ruins once
  they are placed.

### Ceilings

- **Study:** to **30** (Competent).
- **Teaching:** faster gains to **30 below the teacher's value**, at most 70.
- **Practice and salvage:** all the way to 100.

Field Sense, Relic Use and Psionics need Attunement (early, developed and
high). Before a character reaches that stage, these skills cannot be
practised, studied or taught at all: they depend on perceiving the field, which
no manual or teacher can give. That is a limit of the character, not of the
world.

Knowledge runs ahead of the means to use it, as it does in the colony: a
settlement full of Earth experts with almost nothing to work with. When
someone finally builds a smelter, the people who studied for it are ready.
And a colony with a master smith can raise journeymen faster than one
without.

### Related skills help

There are no prerequisites. Instead, related skills make learning faster: a
skilled fabricator gains in Machining more readily than a novice does.
Each related skill at 40 or more adds a quarter to the gain chance. Each
skill lists two or three related skills in the data file, so the most is
1.75 times; `related_max` (2.0) caps it should longer lists come later.
Difficulty does the rest; a novice can attempt advanced work and will mostly
fail.

### Stats

Each gain has a small chance to raise the skill's governing stat
(`design/player-stats.md`).

---

## The cap and choosing a path

- **Total cap: 700 points** across all skills. That is seven skills at 100,
  or fourteen at 50, or any mix.
- Each skill has a direction, shown in `skills`:
  - **raise** (▲): may gain. The default.
  - **lower** (▼): loses 0.1 whenever a raising skill gains at the cap,
    freeing room for it.
  - **lock** (●): neither gains nor loses.
- At the cap, a gain needs a skill set to lower; with none, there is no gain
  and the player is told once why.
- Attunement is not a skill and does not count toward the cap. The Coherence
  skills do count.

---

## The skill list

Each skill names the stat (or two) that governs it. **Crafting** marks the
skills that make things. The era is when a skill usually becomes useful; it
is never a restriction.

Each skill also belongs to one of eleven **groups**, which `skills <group>`
and GMCP `Char.Skills` use:

| Group | Skills |
|-------|--------|
| Combat | Melee, Unarmed, Firearms, Bows & Thrown, Tactics |
| Body | Conditioning, Athletics, Hauling |
| Wilderness | Perception, Tracking, Navigation, Foraging, Butchery, Scavenging |
| Land | Mining, Cultivation, Animal Handling |
| Medical | Medicine, Surgery, Pharmacology |
| Crafting | Cooking, Toolmaking, Tailoring, Construction, Carpentry, Smelting, Fabrication, Machining, Chemistry, Resonance Crafting |
| Technical | Repair, Mechanics, Electronics, Explosives, Signals, Power Engineering, Systems, Robotics, Heavy Equipment, Piloting |
| Knowledge | Botany, Xenobiology, Research, Precursor Studies, Appraisal, Investigation |
| Social | Persuasion, Bargaining, Leadership, Law, Administration, Logistics |
| Subterfuge | Stealth, Lockpicking, Streetwise |
| Coherence | Field Sense, Relic Use, Psionics |

### Survival era

Useful from the first day out of the shuttle.

| Skill | Stats | Notes |
|-------|-------|-------|
| Athletics | STR, DEX | Climbing, swimming, jumping |
| Botany | INT, WIS | Alien plants: what is safe, what is useful |
| Bows & Thrown | DEX, STR | Bows, crossbows, slings, thrown spears: what is left when the ammunition runs out |
| Butchery | DEX, WIS | Harvesting hides, meat, organs and field-active tissue from creatures |
| Conditioning | CON | Raises HP and stamina; gains from exertion, not from a command |
| Construction | STR, INT | **Crafting:** camps and shelters at first; buildings, walls and towers later |
| Cooking | WIS, INT | **Crafting:** food and drink with effects |
| Field Sense | WIS | Reading coherence density and change; needs early Attunement |
| Firearms | DEX | Earth guns; ammunition is finite; raises Friction when fired |
| Foraging | WIS | Edible and useful plants |
| Hauling | STR, CON | Carrying capacity, moving heavy loads |
| Lockpicking | DEX | Locks and closed containers |
| Medicine | WIS, INT | Diagnosis and treatment |
| Melee | STR, DEX | Knives, machetes, batons, spears |
| Navigation | WIS, INT | Keeping your bearings in the wild and in dense coherence |
| Perception | WIS | Noticing hidden exits, ambushes, caches |
| Persuasion | CHA | Convincing people: favours, information, a change of mind |
| Repair | INT, DEX | Keeping Earth gear working; restores condition |
| Research | INT | Identifying unknown things; uploads to `kb` |
| Scavenging | WIS, INT | Finding useful salvage |
| Stealth | DEX | Moving unseen and unheard |
| Tactics | INT, WIS | Initiative, fighting in groups |
| Tailoring | DEX | **Crafting:** clothing, packs, hides |
| Toolmaking | DEX, INT | **Crafting:** simple tools and weapons from stone, bone, wood and scrap |
| Tracking | WIS | Following creatures and people |
| Unarmed | STR, DEX | Fighting without a weapon |
| Xenobiology | INT, WIS | Alien creatures: weak points, behaviour, uses |

### Building era

Useful as settlements, farms and workshops appear.

| Skill | Stats | Notes |
|-------|-------|-------|
| Animal Handling | WIS, CHA | Taming, herding and riding |
| Appraisal | INT, WIS | What something is worth |
| Bargaining | CHA, INT | Prices when buying and selling |
| Carpentry | DEX, STR | **Crafting:** alien timber: furniture, frames, bows |
| Cultivation | WIS, CON | Growing food on alien soil |
| Electronics | INT, DEX | **Crafting:** devices, circuits |
| Explosives | INT, DEX | No untrained use |
| Fabrication | INT, STR | **Crafting:** metal goods, tools, weapons, parts |
| Mechanics | INT, STR | **Crafting:** engines, machines |
| Mining | STR, CON | Prospecting and extracting ore and stone |
| Pharmacology | INT | **Crafting:** medicines and compounds from local plants |
| Precursor Studies | INT, WIS | Reading ruins and glyphs; the scholar's way into the Precursors, no Attunement needed |
| Signals | INT | Relay towers, the PERI uplink, comm gear |
| Smelting | CON, INT | **Crafting:** ore into metal |
| Streetwise | CHA, WIS | The informal colony: who sells what, who to avoid |
| Surgery | DEX, INT | Serious wounds; no untrained use |

### Industry and power era

Useful once there is industry to run and wealth to hold.

| Skill | Stats | Notes |
|-------|-------|-------|
| Administration | INT, CHA | Running an organisation; records and permits |
| Chemistry | INT | **Crafting:** fuels, plastics, refined compounds |
| Heavy Equipment | DEX, CON | Operating industrial machines |
| Investigation | INT, WIS | Finding what is hidden in records, places and people |
| Law | INT | Contracts, claims, governance |
| Leadership | CHA, WIS | Leading groups and factions |
| Logistics | INT | Supply chains, caravans, trade networks |
| Machining | INT, DEX | **Crafting:** precision parts |
| Piloting | DEX, INT | Vehicles, and one day the shuttle |
| Power Engineering | INT | Generators and grids (`memory/design_power.md`) |
| Psionics | WIS, CHA | Precursor abilities; needs high Attunement |
| Relic Use | WIS, INT | Precursor relics; needs developed Attunement |
| Resonance Crafting | WIS, INT | **Crafting:** working field-active materials; the planet's answer to enchanting |
| Robotics | INT, DEX | **Crafting:** drones and automation |
| Systems | INT | Software, networks, PERI terminals; hacking |

That is 58 skills: 27, 16 and 15.

The Attunement requirements on Field Sense, Relic Use and Psionics are part
of the character, not the world: they describe what attunement lets a person
perceive.

---

## What trains each skill

Not every action trains a skill: `say`, `look` and `inventory` do not. A skill
is trained in one of three ways.

- **Check:** the skill decides whether an action works (picking a lock,
  crafting, shooting, treating a wound). Every command that needs one calls a
  single shared function, `skills::attempt(player, skill, difficulty)`, which
  rolls the outcome from the skill and its stat modifier and records a
  possible gain. One function means every check follows the same rules: the
  challenge rule, the cooldown, the cap. Checks are written into each command
  as it is built.
- **Exertion:** the skill is trained by doing something, with no roll
  (walking, carrying, fighting). A skills listener on the event core
  (`src/events.rs`) grants gain chances from events that commands already
  report, so commands need no changes. Today the events are Arrive, Leave,
  Login, Logout and Talk; Get, Drop, Open and combat's events are planned
  (`design/events.md`).
- **Study and teaching:** for every skill, up to their ceilings (above),
  except that skills needing Attunement cannot be studied or taught before
  the character reaches that stage.

Until a skill's system is built, study and teaching are the only way to
train it. That is intended: anyone may learn smelting before there is a
smelter, just not past what study gives.

### Moving outdoors: breaking trail

Crossing an outdoor area is the biggest source of training in the survival
era. The skills listener reads, on each Arrive:

- the area's **traffic stage**: Pristine, Marked, Path, Footpath, Trail, Road
  (`EvolutionStage`, `src/world/hex.rs`). Players wear paths in by walking;
- the zone's **coherence density** (`Zone::coherence`) and **biome**
  (`biome_origin`);
- the player's **load** against their carrying capacity.

| Skill | Trained when | Harder, so trains more, when |
|-------|--------------|------------------------------|
| Athletics | Crossing rough ground: climbing, fording, scrambling | Steep or wet areas (needs terrain flags on areas) |
| Conditioning | Every move outdoors | Pristine ground, a heavy load, a harsh biome |
| Field Sense | Moving through dense coherence, once attuned | Higher density, a changing field |
| Foraging | Passing useful plants | Rarer finds, unfamiliar biomes |
| Hauling | Moving with a heavy load | The heavier the load against capacity |
| Navigation | Crossing wild ground | Pristine or Marked areas, dense coherence |
| Perception | Arriving where something is hidden | Better-hidden things; noticing one is the check |
| Stealth | Moving while sneaking | Creatures nearby that could notice |
| Tracking | Moving where creatures or people have passed | Fainter, older trails |

Breaking new ground trains more than walking a road, so explorers grow
tougher and better at finding their way. Each trip also wears the path, so
the next person learns a little less there. Walking a road back and forth
trains almost nothing, by the challenge rule.

### Every skill

**Today** says whether the skill could be wired to what the game already
does, or which later system brings its training.

#### Survival era

| Skill | Trained by | Kind | Today |
|-------|-----------|------|-------|
| Athletics | Crossing steep, wet or broken ground; climbing; swimming | Exertion | Needs terrain flags on areas |
| Botany | Examining unfamiliar plants; foraging; gathering medicinal plants | Check | With foraging and plant objects |
| Bows & Thrown | Shooting and throwing in a fight; hunting | Check | With combat |
| Butchery | Harvesting a creature's body | Check | With combat (corpses) |
| Conditioning | Every outdoor move; fighting | Exertion | **Yes**: traffic stage and biome exist |
| Construction | Building camps, shelters, structures | Check | With building |
| Cooking | Cooking at a fire or the field kitchen | Check | With crafting |
| Field Sense | Moving through dense coherence; sensing a change in the field | Exertion | With Attunement (zone density exists) |
| Firearms | Shooting | Check | With combat |
| Foraging | Searching an area for useful plants; passing them | Check, exertion | With foraging and plant objects |
| Hauling | Moving with a heavy load | Exertion | **Built 2026-12-09** |
| Lockpicking | Picking locks | Check | Needs locks (containers close, but nothing locks yet) |
| Medicine | Treating wounds; using a medical kit, where the skill scales the healing | Check | **Yes**: medical kits already restore health on `use` |
| Melee | Fighting with a melee weapon | Check | With combat |
| Navigation | Crossing wild ground | Exertion | **Yes**: traffic stage and zone density exist |
| Perception | Arriving where something is hidden; searching | Check | **Yes** for searching: `search` finds `HIDDEN` objects; arriving waits |
| Persuasion | Asking favours, better prices, convincing NPCs | Check | With NPC reactions and the economy |
| Repair | Restoring an item's condition | Check | Items have condition; needs a `repair` command |
| Research | Studying unknown things; uploading findings to `kb` | Check | With `kb` |
| Scavenging | Searching wreckage and ruins for salvage | Check | With salvage |
| Stealth | Moving while sneaking | Exertion, check | With sneaking and creature awareness |
| Tactics | Fighting alongside others; initiative | Check | With combat |
| Tailoring | Making clothing and packs | Check | With crafting |
| Toolmaking | Making simple tools and weapons | Check | With crafting |
| Tracking | Following a trail | Check, exertion | With creature and player trails |
| Unarmed | Fighting unarmed | Check | With combat |
| Xenobiology | Examining a creature not yet studied; fighting creatures (finding weak points) | Check | **Yes** for examining: `examine` of creatures exists |

#### Building era

| Skill | Trained by | Kind | Today |
|-------|-----------|------|-------|
| Animal Handling | Taming, herding, riding | Check | With animals |
| Appraisal | Judging what something is worth | Check | With the economy |
| Bargaining | Buying and selling | Check | With shops and trade |
| Carpentry | Working timber | Check | With crafting |
| Cultivation | Planting, tending, harvesting | Check | With farming |
| Electronics | Building and fixing devices; stripping salvaged electronics | Check | With crafting and salvage |
| Explosives | Blasting | Check | With mining |
| Fabrication | Making metal goods, first at the bootstrap fab | Check | With crafting |
| Mechanics | Building and fixing machines | Check | With crafting and salvage |
| Mining | Extracting ore and stone | Check | With resources |
| Pharmacology | Making medicines | Check | With crafting |
| Precursor Studies | Reading glyphs and ruins | Check | With ruins |
| Signals | Building and keeping up relays and comm gear | Check | With relays and power |
| Smelting | Turning ore into metal | Check | With crafting |
| Streetwise | Finding who sells what; hearing rumours | Check | With the economy and NPCs |
| Surgery | Treating serious wounds | Check | With combat injuries |

#### Industry and power era

| Skill | Trained by | Kind | Today |
|-------|-----------|------|-------|
| Administration | Running an organisation; permits and records | Check | With governance |
| Chemistry | Making fuels, plastics, compounds | Check | With crafting |
| Heavy Equipment | Operating industrial machines | Check | With machines |
| Investigation | Searching records and places; questioning | Check | With quests and scripts |
| Law | Contracts, claims, disputes | Check | With claims and governance |
| Leadership | Leading a group | Check, exertion | With groups |
| Logistics | Moving goods; running caravans and supply | Check | With trade networks |
| Machining | Making precision parts | Check | With crafting |
| Piloting | Driving and flying | Check | With vehicles |
| Power Engineering | Building and running generators and grids | Check | With power |
| Psionics | Using Precursor abilities | Check | With high Attunement |
| Relic Use | Using relics | Check | With relics |
| Resonance Crafting | Working field-active materials | Check | With crafting and coherence |
| Robotics | Building drones; stripping salvaged ones | Check | With crafting and salvage |
| Systems | Terminals, networks, PERI; hacking | Check | With terminals |

Four skills could be trained by what exists today: Conditioning and
Navigation (moving outdoors), Medicine (medical kits) and Xenobiology
(examining creatures). Hauling followed with carrying capacity (2026-12-09).

---

## Starting skills by profession

`design/character-creation.md` lists four starting skills per profession, in
the profession's own words. They map onto the list above like this. Each
profession starts with two skills at **30** and two at **20** (all Competent),
100 points of the 700, as the last column shows.

Some professions start with skills from later eras (Electronics, Systems,
Law). That is intended: they arrive knowing things the colony cannot use yet,
and become valuable as the world catches up.

| Profession | Creation wording → skill | Starts with |
|------------|--------------------------|-------------|
| Military / Security | Weapons (rifles) → Firearms; Combat (armed) → Melee; Tactics; Physical Conditioning → Conditioning | Firearms 30, Melee 30, Tactics 20, Conditioning 20 |
| Medical | Medicine; Diagnosis → Medicine (counted once, so Botany takes its place, for medicines from local plants); Field Surgery → Surgery; Pharmacology | Medicine 30, Surgery 30, Pharmacology 20, Botany 20 |
| Engineer / Technical | Fabrication; Electronics; Mechanical Repair → Mechanics; Systems Analysis → Systems | Fabrication 30, Electronics 30, Mechanics 20, Systems 20 |
| Scientist / Researcher | Analysis → Research; Research Methodology → Research (counted once, so Xenobiology takes its place); Field Collection → Botany; Identification → Appraisal | Research 30, Xenobiology 30, Botany 20, Appraisal 20 |
| Agricultural | Cultivation; Botany; Animal Handling; Biology → Xenobiology | Cultivation 30, Botany 30, Animal Handling 20, Xenobiology 20 |
| Extraction | Mining; Geology → Mining (counted once, so Smelting takes its place); Explosives (basic) → Explosives; Heavy Equipment Operation → Heavy Equipment | Mining 30, Explosives 30, Heavy Equipment 20, Smelting 20 |
| Trade / Commerce | Barter → Bargaining; Appraisal; Social (persuasion) → Persuasion; Logistics | Bargaining 30, Appraisal 30, Persuasion 20, Logistics 20 |
| Underworld | Stealth; Lockpicking; Streetwise; Fighting (unarmed/bladed) → Melee | Stealth 30, Lockpicking 30, Streetwise 20, Melee 20 |
| Legal | Law (contract) → Law; Negotiation → Bargaining; Investigation; Social (persuasion) → Persuasion | Law 30, Bargaining 30, Investigation 20, Persuasion 20 |
| Manual / Unskilled Labor | Physical Conditioning → Conditioning; Hauling; Construction (basic) → Construction; Scavenging | Conditioning 30, Hauling 30, Construction 20, Scavenging 20 |
| Civil Servant | Administration; Records → Administration (counted once, so Investigation takes its place); Bureaucracy → Law; Social (etiquette) → Persuasion | Administration 30, Law 30, Persuasion 20, Investigation 20 |

The per-profession skill text in `data/world/creation.json`, which creation
shows players, lists these starting skills and values; a test keeps it in
step with `skills.json`.

---

## Crafting

Crafting uses the same skills; `design/crafting.md` will hold recipes and
stations. What this design fixes for it:

- A craft names a skill, a difficulty, components and a station or tool.
- **Outcome:** skill + governing stat modifier + tool or station quality
  against the difficulty decides failure, normal, fine or exceptional
  quality. Failure loses some components, never the tool.
- **Gains** follow the rules above: crafting things far below your skill
  teaches nothing.
- **Recipes** are learned, not given: from teachers, from data chips and
  terminals, and from Precursor ruins for the rare ones.
- Bootstrap stations allow basic work in most crafting skills; better
  stations, built by players, allow better quality and harder recipes.
- Higher-quality output, rarer recipes and better stations are what make a
  crafter feel advanced, in place of levels.

---

## Commands

```
skills [group|era]
```
Lists skills with value, rank and direction, then the total against the cap.
With a group or era (`skills medical`, `skills survival`), only those. Skills
at 0 are hidden unless a group or era is named, or with `skills all`, which
shows every skill a character could learn.

```
Skill               Value  Rank        Dir
Fabrication          30.0  Competent    ▲
Electronics          30.0  Competent    ▲
Mechanics            20.0  Competent    ▲
Systems              20.0  Competent    ●
-------------------------------------------
Total               100.0 / 700
```

```
skill <name> raise|lower|lock
```
Sets a skill's direction. Name matching works like other commands
("skill fab lock").

GMCP: `Char.Skills.Groups` and `Char.Skills.List` (requests for them already
arrive; today the answer is an empty list, `src/gmcp.rs`).

---

## Data and saving

- `data/world/skills.json`: every skill (id, name, era, group, stats, related
  skills, untrained use, crafting, Attunement stage), the ranks, the cap, the
  profession starting skills, and under `training` every number: the check
  (`check`, including `search` and `search_cooldown_secs`), practice gains
  (`gain`), exertion (`exertion`), study and Insight (`study`), and teaching
  (`teaching`: `multiplier` 3, `below_teacher` 30, `daily_points` 1.0). The
  game refuses to start if a profession, treatment or data chip names an
  unknown skill.
- `CharacterSave` holds `skills: { id: { value, trend } }`, `study` (Insight
  banked and active minutes) and `taught` (points teachers added to each
  skill today), all `#[serde(default)]`. A save from before skills gets the
  profession's starting skills at login. Saved skills that `skills.json` no
  longer defines are kept out of play but written back on every save, so a
  renamed or restored skill keeps its value.

---

## Build order

1. Skill data, saving, `skills`, `skill <name> raise|lower|lock`, starting
   skills from profession, the cap and directions, GMCP.
2. `skills::attempt` and the skills listener, wired into what already
   exists: Conditioning and Navigation when moving outdoors, Medicine with
   medical kits, Xenobiology when examining creatures; Hauling once carrying
   capacity exists. See "What trains each skill". **Built 2026-12-09**, as
   described in "As built" below, Hauling included.
3. Study through `kb` and data chips, with the study ceiling, and teaching
   between players and from NPCs.
4. Each later system brings its skills: combat (weapons, Tactics), crafting
   (the crafting skills, recipes and bootstrap stations), economy
   (Bargaining, Appraisal), coherence (Field Sense, Relic Use, Psionics).

### As built (2026-12-09)

`src/game/training.rs`; every number is in `training` in
`data/world/skills.json`.

- **The check** (`attempt`): success chance in percent is
  `50 + (skill − difficulty) + 5 × modifier`, kept between 5 and 95. A skill
  with two stats uses the mean of their modifiers, rounded down. A skill that
  cannot be used untrained, or that needs an Attunement stage not reached,
  always fails. Each check is also practice.
- **Practice** (`practise`) follows "How skills are learned": the challenge
  rule (no gain from a task more than 25 below the skill), the chance
  `0.25 × (1 − value / 120)`, related skills, and one gain per skill per 30
  real seconds. Cooldowns are kept by character across logins and are not
  saved. Only skills set to raise gain. At the cap the highest lowering
  skill gives way by 0.1; with none, the player is told once, until a gain
  succeeds again.
- **Every gain** is shown to the player ("Your Navigation improves to 12.1.")
  and may raise a governing stat (`design/player-stats.md`, "Growth").
- **Moving outdoors:** arriving in an outdoor area on foot, from another
  area or out of a building (not a teleport or login), trains Conditioning
  against the area's traffic stage before this visit counts (pristine 60,
  marked 50, path 40, footpath 30, trail 20, road 10), and Navigation
  against that plus 0.3 × the zone's coherence density. Leaving a building
  counts because the shipped world has no exits between outdoor areas yet:
  each wild zone is one edge area reached through a Firstfall gate. The
  biome part of the table above waits for biome harshness.
- **Hauling:** the same arrivals train Hauling when the load is at least
  half the carrying limit (`hauling_from` in `carrying`,
  `data/world/stats.json`), against a task of 100 × load / limit.
- **Medicine:** an item with a `treatment` (`{"skill": "medicine",
  "difficulty": 10}`) used on a wound is a check: success heals the full
  `health_restore`, failure half. Used at full health it is neither tested
  nor trained. Food and water have no treatment. Shipped: antiseptic
  supplies and stimulant doses 5, stimpak 10, medical kit 15, personal
  medical kit 20. Startup refuses a treatment naming an unknown skill.
- **Xenobiology:** `examine` of a creature (not `look at`) is practice
  against its food-chain tier: grazer 10, scavenger 20, predator 35,
  coherence 50, apex 55. "Not yet studied" is left to the challenge rule and
  cooldown rather than a per-species record.
- **Perception:** `search` where something is hidden from the player is a
  check against `training.check.search` (20). Success finds every hidden
  object there for that character; failure reads the same as a place with
  nothing hidden, and a search there trains Perception the same way, so a
  gain gives nothing away. One search per place per `search_cooldown_secs`
  (60).
- **Related skills:** every skill lists two or three (2026-12-09), one way:
  Medicine listing Botany means a botanist learns Medicine faster, not the
  reverse. Startup refuses unknown ids and a skill naming itself.

---

## Open questions

- 58 skills against a 700 cap: too wide, or about right?
- One Melee skill, or Bladed and Blunt kept apart so weapon choice matters
  more?
- Sleight of Hand (picking pockets) is left out, because it means stealing
  from other players. Should it exist?
- Should skills decay from long disuse, or only by setting them to lower?
- Is the 30-second cooldown per skill right, or should it scale with the
  skill's value?
- Do Psionics stay one skill, or become a group of their own when designed?
