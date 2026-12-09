# mudplay

An MCP server that lets an agent play RustMud. Each session is a telnet
connection to the gateway held open in the background, so what arrives
between turns (tells, other players, lessons) waits until the agent reads it.
GMCP is accepted, and its latest values are kept as structured state.

## Tools

| Tool | What it does |
|------|--------------|
| `connect(session, account, password, character)` | Logs a character in on a new connection named `session` |
| `send(session, command, wait)` | Types a command; returns the reply once the game has been quiet for `wait` seconds |
| `read(session, wait)` | Returns what arrived since the last call, waiting up to `wait` seconds for something |
| `state(session)` | The latest GMCP values (vitals, room, items, players) and recent events, as JSON |
| `disconnect(session)` | Types `quit` and closes the connection |
| `sessions_open()` | Lists open sessions |

Several sessions can be open at once, one per character, which is how two
characters can group up and teach each other.

## Running

The project's `.mcp.json` registers it for Claude Code. It needs `uv`, which
fetches the `mcp` library on first run. By hand:

    uv run --script tools/mudplay/server.py

It connects to `127.0.0.1:4000`; set `MUDPLAY_HOST` and `MUDPLAY_PORT` for
another gateway. Use test accounts: passwords pass through the agent's tools.
