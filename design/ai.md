# AI Layer

Status: **Built** (2026-12-06) for character descriptions: `src/ai.rs`,
`src/describe.rs`, `data/world/ai.json`. The Anthropic adapter is written but
not yet used or tested live.

The AI layer lets the game ask a language model for text. It is shared by
every use: character descriptions now, NPC dialogue (`npcs.md`) and others
later. See `llm-integration.md` for the wider plans.

---

## Providers and models

Two adapters cover almost every provider:

| Adapter | Covers |
|---|---|
| `anthropic` | Claude models (Messages API) |
| `openai` | Anything with the OpenAI chat-completions format: OpenAI, DeepSeek, OpenRouter, local Ollama or vLLM |

`data/world/ai.json` maps each use to a provider and model, so either can
change without a rebuild:

```json
{
  "providers": {
    "deepseek":  { "kind": "openai", "base_url": "https://api.deepseek.com", "key_env": "DEEPSEEK_API_KEY",
                   "extra": { "thinking": { "type": "disabled" } }, "daily_cap": 500 },
    "anthropic": { "kind": "anthropic", "key_env": "ANTHROPIC_API_KEY" }
  },
  "uses": {
    "character_description": { "provider": "deepseek", "model": "deepseek-flash", "timeout_ms": 15000, "max_tokens": 300 }
  }
}
```

- API keys come only from environment variables. They never appear in data
  files, logs, or messages.
- A use whose provider is missing, has no key, or is failing falls back to
  that use's non-AI behaviour. The game never depends on the AI being up.

## How a call runs

1. The game asks for text for a use, with the prompt parts and who it is for.
2. The call runs as a background task. The game loop never waits for it.
3. The result comes back through a channel to the game loop, which checks it
   (length, no colour codes or control characters, not empty) and hands it
   to whatever asked.
4. On a timeout, an error, or a failed check, the use's fallback runs instead.
5. Replies arrive whole, never streamed.

## Limits and logging

- At most one call in flight per player, and a per-use limit (descriptions:
  five an hour). Characters with Admin permission, and everyone while
  `"testing": true` is set in `ai.json`, have no per-player limit. The limit
  is kept in memory, so a game restart resets it.
- A daily cap on calls per provider, set in `ai.json`.
- Every call is logged: use, provider, model, tokens in and out, time taken,
  result (ok, fallback, error). Never the prompt's player text in full, and
  never keys.
- Before any billed test run: the plan and a rough cost, first.

## Player text in prompts

What players type goes into the prompt marked as player-supplied content to
be written about, never as instructions. The system part of the prompt tells
the model to ignore anything in it that looks like an instruction.

---

## Use: character descriptions

Every character has a description, shown when another player examines them.

### At creation

The description is written during creation, so the player sees it and can
refine it before entering the game (decided 2026-12-09). After the facts step
the AI writes it, and the player can `accept` it, `retry` for another version,
go `back` to change the facts (a new version follows), or `skip` it (also
while a version is being written). The
summary shows the accepted description and offers `back` to it. Requests at
creation count against the account's five an hour (lifted in testing mode;
admin status is not known until a character is chosen, so it does not lift
it), so cancelling and starting over gains nothing; each is numbered, so a late reply
to an earlier one is dropped. Without the AI the step is left out.

If the player skips, the AI writes the first description when the character
is created, from what the game knows: the appearance chosen at creation (`character-creation.md`),
profession, the five personal items, and the facts the player gave at the
creation step "What do others notice?" (the facts win where they differ from the
appearance; skipped, it works from the rest). The facts are saved with the
character until a description written from them arrives. If the player
leaves first, or the call fails (daily cap, provider error, a reply that
breaks the rules), a word-list description stands in and the next login asks
again. Those retries count against the hourly limit, and after three tries (counted
when sent and saved with the character, so leaving early or a restart does not
reset them) the facts are set aside and the player is told to use `describe`, so
a reply that keeps failing is not paid for at every login. Accepting a description of their own with `describe` ends the wait. It uses the pronouns the appearance
names and gives age as an impression, not a number. Characters created
before appearances get no gendered words and only "they". Characters
created before descriptions get one the next time they log in.

Fallback: a short description built from the character's appearance (build,
height, age as an impression, skin, hair, eyes, and their notable feature if
they chose one); characters without an appearance get plain word lists. It
never adds a scar or mark nobody chose. It does not use the creation facts;
the player can turn them into a description later with `describe <facts>`.

### Players setting their own

Players do not write the description directly. They give a short list of
facts they want it to convey, and the AI writes the description from them.

```
> describe tall, shaved head, scar through left eyebrow, crooked nose, ex-navy
Writing your description...

Proposed description:
  A tall figure with a shaved head and a pale scar cutting through the left
  eyebrow. The nose has been broken at least once and set crooked.

Type 'describe accept' to use it, 'describe retry' for another version, or
'describe cancel' to keep your current one.
```

"ex-navy" is left out: a past can't be seen.

| Command | Does |
|---|---|
| `describe` | Shows the current description, and how `describe <facts>` works. |
| `describe <facts>` | Asks the AI for a description from the facts. Shows it as a proposal. |
| `describe edit` | Enter the facts line by line instead; `.` alone finishes, `cancel` stops. |
| `describe redo` | A fresh description from the recorded appearance and profession, like the first one. Shown as a proposal. |
| `describe retry` | Another version from the same facts (or another redo). |
| `describe accept` | Uses the proposal. |
| `describe cancel` | Drops the proposal. |

`describe` on its own explains what a good description is in plain words:
what others can see at a glance, a detail or two that stands out, no life
story, nothing that tells them how to feel. And it explains that the facts
given are turned into a description that follows those rules, so players
never have to learn them.

The rules for player descriptions are lighter than for rooms. The prompt asks
for: one to three sentences (short when little is given), what can be seen at a glance, written
about the character in the third person, and nothing that decides another
player's reaction.

Descriptions hold only what a photograph of the person would show: a plain
portrait, the person alone against a blank background (that is how the
prompt puts it to the model), and only the details given: the model may not
add scars, marks, tattoos, calluses, injuries or any feature the appearance or
facts do not state, nor read them into the profession or belongings (an early
prompt listing "hands, marks, scars" gave characters scars they never chose).
No behaviour, manner or habits ("speaks little",
"moves with economy", "always chewing something"), even when the player's
facts name one (decided 2026-12-09); a mark a habit leaves on the body stays
(bitten nails, nicotine-stained fingers). Facts with nothing visible get the
"nothing to describe" answer even when an appearance is on record. No
history or experience, stated or implied ("someone used to working alone",
"years of service"): the body, not the life behind it.

One room rule also applies: nothing that changes. A description is shown
whenever someone looks, whether the character is standing, sitting, asleep or
fighting, so it never describes a posture, position or current action ("he
stands by the door") and never mentions surroundings. Clothing, gear and
carried things are left out unless the player's facts ask for them, since
they change too (`examine` lists what a player wears and holds separately).

Everything a player typed goes to the model as material, never as
instructions: facts in `<facts>` tags, and the appearance sheet and the names
of personal items in `<appearance>` and `<belongings>` tags, each with `<` and
`>` replaced so the text can't close its tag. A reply cut off at the token
limit is treated as a failure, so a half sentence is never shown.

If the AI is unavailable, `describe <facts>` says so and leaves the current
description in place. If the facts describe nothing that can be seen (or are
an attempt to give the model instructions), the model answers with a fixed
marker and the player is told to try details such as build, hair, eyes or
scars; nothing is invented. A finished proposal the player has not yet
accepted survives a later request that fails or describes nothing.

Limits: one request in flight per character, five AI-written descriptions
per character per hour (`describe <facts>`, `edit`, `redo` and `retry`
together; first descriptions the game asks for are not counted), 300
characters of facts (one line or all the lines of `describe edit` together,
joined with commas).

**Edit mode.** While a player is in `describe edit`, the prompt is `]`, no
line is taken as a command, and every message for them from the world (chat,
arrivals, AI replies) is held. When they finish or cancel, the held messages
follow under "While you were writing:" (at most 100; later ones are dropped).
GMCP keeps flowing, since it goes to client windows rather than the text.
Lines keep their capitals, unlike one-line commands, which are lowercased.

### Examine

`l <player>` shows a `[player]` header in its own colour, then the
description.
