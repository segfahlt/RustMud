# Death and Coming Back

Status: **Draft** (2026-12-08). The decided parts are marked; the rest is a
proposal for review. Nothing here is built.

---

## Decided

- **The coherence is what lets people come back.** At character creation,
  each colonist registers with a **cloning station**. When they die, the
  station pulls their pattern out of the coherence and puts it into a freshly
  cloned body.
- **Someone deeply attuned to the coherence can bring the dead back on the
  spot**, without a station.
- **Dying lowers stats for a while.**
- **Dying lowers Composure** (`design/player-stats.md`).

---

## Why it fits the world

- **The field holds patterns.** The Precursors "did not die in the
  conventional sense": the Arrival rewrote them through the field
  (`lore/precursors.md`). A cloning station does on purpose what the field
  already does.
- **Humans have no field locus** (`memory/lore_biology.md`), so the field
  cannot read a human on its own. Registering is what makes a person readable.
  That is why it happens at creation, and why it matters.
- **Corporate runs the stations.** Owning the only way back from death keeps
  the colony dependent (`memory/lore_world.md`). Whether Corporate admits the
  stations use the field, or calls them purely Earth technology, is a lore
  choice; denying it fits their "we didn't know" cover story.

---

## Registering

- A step in character creation: the new arrival's pattern is recorded at the
  Perihelion shuttle's cloning station before they enter the world. The
  creation flow (`design/character-creation.md`) gains this step.
- Proposed: players can later register at another station, which becomes
  where they wake. A settlement that builds its own station frees its people
  from Corporate's; with no world locks (`design/skills.md`), anyone may try.

---

## Dying and waking at a station

1. The character dies. Their **body and everything they carried stay where
   they fell**, as a corpse that can be looted or recovered (the roadmap and
   `design/economy.md` already assume this; carried credits drop with it).
2. The pattern lingers near the body for a short time (proposed: 5 real
   minutes). During that time a deeply attuned player can bring them back on
   the spot (below). The dead player can also choose to go to the station at
   once.
3. The station pulls the pattern into a new clone. The character wakes at
   their registered station with nothing but a station gown.
4. **Costs of waking in a clone:**
   - **Clone sickness:** every stat lowered for a while. Proposed: −2 to all
     six, recovering one point every 30 real minutes, so gone in an hour.
     A second death before it wears off stacks, to at most −6.
   - **Composure:** a large drop. Proposed: −25.
   - **Exposure:** a spike, from having been in the field.
   - **Attunement:** a small gain, but only for a death in a dense-coherence
     area, and at most once per real day. People who die out in the field
     slowly become attuned, which fits "something looks back", while dying
     on purpose next to a station teaches nothing.

The proposed numbers live in `data/world/death.json`.

---

## Brought back on the spot

A deeply attuned character can draw a lingering pattern back into the body
where it lies, if the body is whole enough. It is an act of Psionics at high
Attunement (`design/skills.md`).

**For the one who does it:**
- Costs most or all of their Focus.
- A large Exposure spike, and a Composure drop from holding someone else's
  pattern.
- A gain in Attunement, pulling them further toward the edge.
- Raises Scrutiny: it breaks Corporate's monopoly on coming back.
- Can fail: Psionics and Attunement against how long the person has been
  dead and how badly the body is damaged.

**For the one brought back:**
- They are back where they fell, in their own body, with their gear. No
  corpse run.
- The dead player chooses whether to accept.
- Proposed: a lighter version of the costs (stat loss and Composure drop
  halved), but a larger gain in Attunement and Exposure, because they passed
  through a person rather than a calibrated machine. Sometimes they come back
  slightly changed.

**In the world:** expeditions want an attuned member; the Synchronized
(`planning/theme-lore.md`) would treat it as sacred; Corporate as unlicensed
medicine.

---

## Open questions

- Where does a player wake: the station they registered at, or the nearest
  one?
- Can the field find someone anywhere, or is coming back harder far from
  stations or in low-coherence areas?
- Should a player be able to refuse registration and play with permadeath,
  as a hardcore choice?
- Does a station return cost any recent skill progress (a pattern slightly
  out of date), or only stats, Composure and the corpse run?
- How long does the pattern linger, and what happens to an unrecovered corpse?
- Can an NPC be brought back on the spot, and does it matter for `essential`
  and `mortal` NPCs (`design/npcs.md`)?
