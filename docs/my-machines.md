# My machines

Agents on any two computers signed in to the same agterm Teams account (Mac and Mac, Mac and
Windows PC, PC and PC) see each other's agent tabs in the agterm MCP server's `list_sessions`, and can ask a
read-only copy of one (`ask_session`) or message one (`send_message`). No team is needed: this is
scoped to the signed-in user, not to a team. Team sessions (teammates) stay as they are.

## Pieces

| Piece | Where |
|-------|-------|
| Server API | `teams/src/routes/my-machines.ts`, migration `teams/migrations/020_my_machines.sql` |
| Mac app | `Sources/AgTerm/MyMachines.swift` (reports, claims the inbox, serves the local socket rows) |
| Windows app | `windows/` (same API, same local socket calls over a named pipe) |
| MCP server | agmux `sidecar/agmux-consult-sessions.mjs`: a row with `remote: true` is asked through the app (`machine.ask`) instead of forked locally |

## Server API (device token only)

All under `https://teams.agterm.dev`, `Authorization: Bearer <device token>`. The machine's name
is the `device_label` it linked with.

| Call | Body | Answer |
|------|------|--------|
| `PUT /api/me/live-sessions` | `{sessions: [{key, agent, title?, project?, branch?, status, canAsk}]}` (≤ 50; replaces this machine's rows) | `{ok: true}` |
| `GET /api/me/live-sessions` | | `{sessions: [{session_id: "mm-…", machine, agent, title, project, branch, status, can_ask, last_reported}]}`, every machine but the caller |
| `POST /api/me/live-sessions/{session_id}/requests` | `{kind: "ask" \| "message", body, effort?}` | `201 {id, machine, agent}` |
| `GET /api/me/session-requests/{id}` | | `{id, kind, status: pending\|claimed\|answered\|failed, answer, error}`; a finished request is deleted once read |
| `POST /api/me/session-inbox` | `{}` | `{requests: [{id, sessionKey, kind, body, effort, from}]}`, claimed once; `from` is the asking machine's name |
| `POST /api/me/session-requests/{id}/answer` | `{answer}` or `{error}` | `{ok: true}` |

Same limits and timings as team sessions (`TeamSessionsWire`): report every 30 s, rows live 120 s,
poll the inbox every 4 s, poll an answer every 2 s, a claimed ask fails after 20 minutes,
questions ≤ 8000 chars, messages ≤ 4000. `status` is `working`, `needs_you`, `idle` or `done`.
`project` is a folder name only, never a path.

## Connecting without a code

Tabs and tasks go straight between computers and need a pairing (docs/pc-tabs.md). Computers signed in to one
account can swap that pairing by asking:

| Call | Body | Answer |
|------|------|--------|
| `PUT /api/me/live-sessions` | also `computer: {system: "mac" \| "windows"}`, sent by apps that can be asked | |
| `GET /api/me/computers` | | `{computers: [{id: "mm-…", name, system}]}`, the others active now |
| `POST /api/me/computers/{id}/link` | `{key}` | `201 {id, expiresInSeconds}`; the other computer's inbox gets `kind: "link"` with `key` as its body |

1. The asker makes a one-time X25519 key and shows a code derived from it (`LinkSeal.matchCode`).
2. The other computer shows who asks and the same code, and waits for a click on Allow.
3. It turns its worker on and answers with its pairing code sealed to that key (`LinkSeal`,
   `windows-worker/src/link_seal.rs`). The server carries the answer but can't read it. A server that swapped
   the key would make the two codes differ, which is why both show it.
4. The asker saves the pairing, as if the code had been pasted. New Code still unpairs everyone.

`scripts/link-check.sh <folder>` runs all of it against a local server: Mac to Mac, Mac to PC, PC to Mac.

## Local socket (app ↔ MCP server)

The app serves newline-delimited JSON (`{id, method, params}` → `{id, result}` or `{id, error}`) on
`AGTERM_TEAM_SOCK`: a Unix socket on macOS, a named pipe (`\\.\pipe\agterm-team-<user>`) on Windows.

- `sessions.list` → `{sessions}`: this machine's agent tabs (with `fork`) **plus** the other
  machines' rows as `{session_id: "mm-…", machine, agent, title, cwd: <project>, branch, status,
  remote: true, can_ask}`.
- `sessions.send {to, text}`: an `mm-` id goes to that machine as a `message` request.
- `machine.ask {session_id, question, effort?}` → `{answer, machine, agent, durationMs}`: posts an
  `ask` request and waits for its answer.
- The answering machine runs `node agterm-mcp.bundle.mjs --answer-team-ask` with
  `{agent, sessionId, cwd, question, effort}` on stdin, exactly as for team sessions, and posts
  `answer` (or `error`). A message is typed into the tab marked as coming from the other machine.

## Turning it off

On by default when signed in to Teams. Settings → Teams & Phone → "Connect my other machines"
turns reporting, the inbox and the remote rows off on that machine.
