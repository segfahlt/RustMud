# Adding Commands

The command system has three layers. Adding a command touches all three.

---

## 1. Add the `Command` variant (`src/commands/mod.rs`)

```rust
pub enum Command {
    // ... existing ...
    Say(String),        // example: say <message>
}
```

Variants carry typed, parsed arguments. No raw strings past this point.

---

## 2. Register it (`src/commands/registry.rs`)

Add a `CommandDef` to the `vec!` in `Registry::build()`:

```rust
CommandDef {
    name: "say", priority: 15, aliases: &[], full_word_only: false,
    category: Category::Communication,
    usage: "say <message>",
    description: "Say something to everyone in your location.",
    details: "",
    parse: parse_say,
},
```

### Priority tiers

| Value | Used for |
|-------|----------|
| 5 | Cardinal directions and `up`/`down` — always win a single-letter prefix |
| 6 | Diagonal directions (`northeast`, ...) |
| 9 | `ooc` (so `o` is ooc) |
| 10 | Core commands (`look`, `examine`, `go`, `enter`, `help`, `inventory`, `quit`, ...) |
| 15 | Item and chat commands (`get`, `drop`, `read`, `say`, `tell`, `yell`, ...), and `skills` (so `sk` is skills) |
| 16 | `remove` (so `r`/`re` is read; `rem` reaches remove) |
| 20 | Rarely abbreviated and admin commands (`drink`, `open`, `close`, `talk`, `ask`, `teleport`, `shutdown`, `reboot`) |
| 30 | Utility & diagnostic commands (`time`, `pref`, `stat`, `skill`, `pointbuy`, `describe`, `areainfo`, `eventlog`) |
| 99 | Internal/fallback forms (`getfrom`) |

Lower number = higher priority. When a prefix matches multiple commands, the lowest priority number wins. If the best two matches share a priority, the player gets `AmbiguousCommand`; the `no_prefix_is_ambiguous` test in `registry.rs` fails if any prefix of any command name is ambiguous, so pick priorities that avoid ties.

### Disruptive commands

Set `full_word_only: true` for anything that must never run by accident (`shutdown`, `reboot`). Such a command is reached only by its exact name or an alias, never by a prefix.

### Aliases

Use aliases for shortcuts that can't be expressed as name prefixes — special characters (`?` for help) or full alternative words (`take` for get, `goto` for teleport). Do **not** use aliases as abbreviations; the prefix matcher handles those automatically.

### Categories

`Movement`, `Items`, `Info`, `Communication`, `Admin`. Add new categories to the `Category` enum and the `label()` match, then include in the `order` array in `help_text()`.

### Arguments

`parse()` lowercases the arguments before your `parse` function sees them, except for `Communication` commands
and `describe`, which receive the player's text as typed. Any player text shown to other players must go through
`escape_player_text()` (`src/color.rs`) so it cannot inject colour codes or control characters.

---

## 3. Handle it (`src/game/`)

Write the handler in the `src/game/` file for its topic (`items.rs`, `comms.rs`, ...), or a new file
if no topic fits, and add a match arm in `run()` in `src/game/mod.rs` (`execute()` calls it, then
adds any notes for the player):

```rust
fn run(cmd: Command, client_id: u32, state: &mut GameState) -> (String, bool) {
    match cmd {
        // ... existing ...
        Command::Say(msg) => (say_message(msg, client_id, state), true),
    }
}
```

Return `(output_text, keep_playing)`. `false` for keep_playing ends the session (used only by `Quit`).
Test it through `execute()`.

---

## Staff commands

Staff commands are gated by permissions (`design/roles.md`), never by a role name. Use an existing
`Perm` in `src/roles.rs`, or add one there with its name and description (and to the starting roles
in `data/world/roles.json` if they should have it). Label the help description with the permission,
e.g. `[build]`.

Most staff commands go through `run()` like any other, and check there, so they are tested through
`execute()`: either inside the handler (`if !state.can(client_id, Perm::Build) { return
"Permission denied.\n".into() }`, as `builder_report()` in `src/game/admin.rs` does) or with
`guarded(state, client_id, Perm::Teleport, ...)` at the match arm.

Only commands that control the server need the main loop, because they talk to the gateway
(broadcast, disconnect all) or end the process. Give each one its permission in
`server_command_perm()` in `src/game/mod.rs` (a command missing there is refused to everyone), and
handle it in `on_command()` in `src/bin/rustmud/playing.rs` **before** the `Ok(cmd) =>` catch-all:

```rust
Ok(Command::NewServerThing) => {
    if !allowed {
        "Permission denied.\n\n{c}>{/} ".to_string()
    } else {
        // send gateway messages, fire signal, etc.
        let _ = signal_tx.send(Signal::SomeSignal).await;
        "Done.\n\n{c}>{/} ".to_string()
    }
}
```

If you need a new signal type, add it to the `Signal` enum in `src/bin/rustmud/server.rs` and handle it in the `signal_rx.recv()` arm of the main select loop.

---

## Checklist

- [ ] `Command` variant in `mod.rs`
- [ ] `CommandDef` in `registry.rs`
- [ ] Match arm in `execute()` (or `on_command()` for admin commands)
- [ ] Test in `commands/mod.rs` tests block (`parse_*` tests)
- [ ] Test in the tests block of the `src/game/` file that holds the handler (behavior tests)
- [ ] Update `agent_actions/` log
