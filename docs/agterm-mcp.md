# The agterm MCP server

Agents started in an agterm tab get one MCP server, `agterm`. It replaces the two agterm used to add
(`consult` and `agmux-memory`) and adds tools for the terminal itself. The Mac app and agterm for
Windows run the same file, `Resources/mcp/agterm-mcp.bundle.mjs`.

## Names

- The server is called `agterm`. If you already have a server with that name, agterm's is called
  `agterm-app` for that run and yours is left alone.
- Your separate consult servers keep working. Where the launcher can override a configured
  `agmux-memory` by name, it substitutes a server with no tools. Direct calls return an error naming
  the replacement. Existing processes need a new launch. Cursor namespaces plugins and cannot override
  a user server this way. The launcher leaves your config files alone.
- agterm adds the server for one run and edits no config files. `AGTERM_MCP=0` skips it once.
- The tool names changed with the server, so permission rules saved for `mcp__consult__*` or
  `mcp__agmux-memory__*` don't apply to it. `mcp__agterm__*` is the new form.

## Pi

agterm launches interactive Pi with `--extension` pointing to `Resources/mcp/pi-extension.mjs`.
It starts the same local server over stdio and registers each tool in Pi with an `agterm_` prefix,
including `agterm_list_sessions` and `agterm_memory_search`. The extension reports the active
session file, model, context and turn state. It shuts down its server on session changes and exit.
In WSL, the Linux extension talks to the Windows server through Node.js interop.

Use `AGTERM_MCP=0 pi` for an unmodified launch. Print, RPC and restricted-tool invocations
also skip the extension. Run `node scripts/pi-check.mjs` with Pi on PATH to check tool calls
against a loopback model using a disposable memory store.

## Oh My Pi and OpenCode 2

omp has no option for a server, but it loads a Claude Code plugin from `--plugin-dir`, so each tab
gets a small one with the server in its `.mcp.json`. The instructions go in with
`--append-system-prompt <file>`, unless you pass your own. Print, RPC and no-tools runs get neither.

OpenCode 2 starts one background server that every later run shares, with the config and tab ID of
the run that started it. agterm adds `--standalone`, so a tab's tools know which tab they are in.
It leaves out the flag when you pass `--server` or `--standalone`, and for OpenCode 1.

## Tools

| Group | Tools |
|-------|-------|
| This app | `agterm_status`, `notify_user`, `get_usage` |
| Tabs | `open_tab`, `read_tab`, `type_in_tab`, `close_tab` |
| Other agents | `list_sessions`, `ask_session`, `send_message`, `wait_for_session` |
| This repo's board | `read_broadcasts`, `broadcast`, `update_broadcast` |
| Teammates' agents | `list_team_sessions`, `ask_team_session`, `message_team_session` |
| Second opinions | `list_agents`, `ask_agent`, `ask_agents`, `review_changes` |
| Memory | `memory_search`, `memory_health`, `memory_list`, `memory_get`, `memory_add`, `memory_update`, `memory_supersede`, `memory_set_state` |
| Handoffs | `handoff_write`, `handoff_list`, `handoff_get`, `handoff_excerpt` |
| Other computers | `list_computers`, `run_on_computer` (only when a computer is paired; not in WSL tabs) |

A group is left out when it can't work: memory outside a git repo, computers when none is paired, tab
tools when the app doesn't have them.

## What an agent may do to a tab

An agent can read any tab on its computer. It can only type into and close tabs that were opened
from its own tab with `open_tab`, so it can't answer another agent's permission prompt. Agents can have at
most 12 opened tabs at a time. A message from `send_message` isn't typed while the receiving agent is asking its
user something, because Enter would pick an answer; the sender gets an error and can try again.

That rule keeps well-behaved agents out of each other's way. It isn't a security boundary: the socket trusts the
tab id a caller gives, and any program running as you can reach it, or your terminals, without this server.

## How it reaches the app

The server connects to `AGTERM_TEAM_SOCK` (a Unix socket on macOS, a named pipe on Windows) and sends
newline-delimited JSON: `{id, method, params}`, answered with `{id, result}` or `{id, error}`.
`docs/my-machines.md` has the `sessions.*` and `machine.ask` calls. The ones for this server:

| Call | Does |
|------|------|
| `app.status` | The app, its version and features, and the caller's tab. The server asks this first and registers only the tools the app supports |
| `tabs.list`, `tabs.read` | Tabs, and the last lines of one (2,000 at most) |
| `tabs.open`, `tabs.type`, `tabs.close` | Open a tab; type into or close one the caller opened |
| `user.notify` | A system notification from the caller's tab |
| `usage.get` | Tokens, estimated cost, and plan limits where the app knows them |

The app identifies the caller by `AGTERM_TAB_ID`, then by process id.

## Code

| Piece | Where |
|-------|-------|
| Server | agmux `sidecar/agterm-mcp.mjs`, `agterm-tabs.mjs`, `agterm-memory-tools.mjs`; see `Resources/mcp/README.md` to update the copy here |
| Mac: name and instructions | `Sources/AgTermCore/AgtermMCP.swift` |
| Mac: calls | `Sources/AgTerm/TeamSessions+Tabs.swift` |
| Windows: name and instructions | `windows/src/agterm_mcp.rs` (keep in step with the Swift file) |
| Windows: calls | `windows/src/tabs_api.rs` |
| Check against a running app | `scripts/mcp-check.mjs`; the Windows self-test runs it with `AGTERM_MCP_CHECK=<path to it>` |

Memory stores are the ones agterm and agmux already used, in the same place and format. Nothing is
copied or moved.
