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
