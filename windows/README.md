# agterm for Windows

A terminal for coding agents on Windows: tabs for PowerShell, Command Prompt and each WSL distro,
with the agent running in each tab, its status, and agterm's MCP server so the agents share memory and
can see and message each other. It is a separate app from the Mac app (Rust, egui), sharing its themes,
its MCP server (`docs/agterm-mcp.md`) and the My machines protocol (`docs/my-machines.md`).

## Install

1. Build it on a Mac with `scripts/windows-app.sh` (below), or take `agterm-windows.zip` from a release.
2. Unzip the `agterm` folder anywhere, for example `%LOCALAPPDATA%\Programs\agterm`, and run
   `agterm.exe`. Keep `agterm-exec.exe` and the `mcp` folder next to it. It isn't signed, so
   SmartScreen may stop it the first time: **More info → Run anyway**.
3. For agterm's tools for agents, install Node.js 22 or later on Windows. Without it agents still
   run, just without the tools; Settings shows which case you are in.
4. For the changes panel and lines changed, install Git for Windows.

1.5.1 and earlier can't update themselves: download the zip once more to get a version that can.

No administrator rights are needed. Settings and tabs are kept in `%APPDATA%\agterm`.

## What it does

- **Tabs.** Ctrl+T opens the default profile; the chevron next to + lists them all: PowerShell
  (PowerShell 7 when installed, else Windows PowerShell), Command Prompt, and one per WSL distro
  (`wsl.exe -l -q`; Docker Desktop's distros are left out). Ctrl+W closes, Ctrl+Tab and
  Ctrl+Shift+Tab switch, Ctrl+1…8 pick a tab and Ctrl+9 the last one. Double-click a tab to rename
  it (Enter keeps, Esc cancels, an empty name goes back to the title). Each tab shows its title,
  then the agent's status (WORKING, NEEDS YOU, DONE, IDLE), the agent, the folder and the git branch.
  Ctrl+Shift+U (or right-click) marks a tab UNREAD to come back to; going to it takes the mark off.
- **Terminal.** alacritty's terminal emulator with 10,000 lines of scrollback. Select with the mouse
  (double-click a word, triple-click a line); Ctrl+C copies when there is a selection and
  interrupts otherwise, Ctrl+Shift+C always copies, Ctrl+V and Ctrl+Shift+V paste, right-click copies
  the selection or pastes. Ctrl+= / Ctrl+- / Ctrl+0 change the font size. JetBrains Mono is bundled.
- **Mouse in programs.** vim, htop, lazygit and others that ask for the mouse get clicks, drags, movement and
  the wheel (`src/term/mouse.rs`). Hold Shift to select text there.
- **Tabs on the left** (Settings → Appearance, or the command palette): a column of tabs with room for longer titles (`src/ui/sidebar.rs`).
- **Split panes.** Alt+Shift+= splits right and Alt+Shift+- splits down; Alt+arrow moves between panes.
- **Find.** Ctrl+Shift+F searches the tab's scrollback.
- **Command palette.** Ctrl+Shift+P lists commands, open tabs, installed agents and profiles.
- **Reopen closed tab.** Ctrl+Shift+T.
- **Tabs keep running.** Each tab's shell belongs to a helper (`agterm.exe --sessions`), so quitting
  or updating agterm leaves agents working and the next launch reconnects to them. "Quit and end all tabs" in the
  palette ends them. The helper exits on its own when no tab is left.
- **Skip permission prompts** (Settings → Agents, off by default, for each agent): it starts with its own flag for that,
  such as `--dangerously-skip-permissions` (`src/permissions.rs`).
- **Closing a tab** asks first when an agent, or any program in a PowerShell or Command Prompt tab, is still running.
- **Keep this PC awake while agents work** (Settings → General, off by default) stops it going to sleep on its own.
- **Notifications.** When an agent in a tab you aren't looking at finishes or needs you. Clicking one opens its tab.
- **Changes panel.** Ctrl+Shift+E lists the files changed in the tab's git repo with their diffs. Tabs show
  lines changed and estimated cost.
- **Chat view.** Ctrl+` shows a Claude Code, Codex, Grok or Pi tab as a conversation: messages, steps with their
  output and diffs, a card to answer permission prompts, and a box to write in, where `/` lists the agent's commands and `@` the folder's files. Nothing is sent while the agent is
  asking something, and a message that couldn't be delivered goes back in the box. Files dropped on it (or on a
  terminal) go in as paths, and so does a pasted image, saved first. The line above the box shows the model (click it to switch model or effort),
  the context used and your plan's limits.
- **Project memory.** "Project memory" in the palette shows what agents saved for the repo of the tab you're in, and
  their latest handoffs (`src/ui/memory_view.rs`).
- **Commit.** The changes panel's Commit button, or "Commit changes" in the palette, stages everything and commits it
  with a message Claude Haiku (or Codex) drafts from the diff and you can edit; Commit & Push also pushes the
  branch, and on a branch of its own "Commit, Push & Open PR" writes and opens a pull request with the GitHub CLI
  (`gh`, signed in). A failed hook or push shows what git said.
- **Worktrees.** Ctrl+Shift+N makes a branch in `~/.agterm/worktrees/<repo>/<branch>`, copies ignored `.env` files and
  opens a tab there with the agent you pick. In WSL tabs `.agterm/worktree-setup.sh` runs first. "Remove this
  worktree" says what would be lost, closes its tabs and deletes the folder; a branch with unmerged commits stays.
- **Write a command.** Ctrl+Shift+K in a shell: describe what you want and Claude Haiku (or Codex) writes the command
  for that shell. Enter puts it at the prompt, Ctrl+Enter runs it. (Ctrl+K deletes to the end of the line in bash.)
- **Usage.** "Usage" in the palette adds up Claude Code's and Codex's conversations over the last 30 days, by day, model
  and project, at API prices (`src/spending.rs`): this PC's, and those in the WSL distros with open tabs.
- **Hand off.** "Hand off to …" in the palette starts another agent in a new tab with this tab's conversation, saved
  in the repo's `.git/agterm/handoffs`.
- **Updates.** agterm looks for a new version after launch and once a day, and installs it when you click.
  The feed (`agterm-windows.json` on the latest release) is signed with the key the Mac app's updates use, and the
  download must match its size and SHA-256.
- **Tasks on other computers.** Paste a Mac's or PC's pairing code in Settings → Computers, and agents get
  `list_computers` and `run_on_computer`; in a shell it's `agterm-remote run -- "<command>"` (`src/remote/`). It
  sends only what differs, without git-ignored files, so a repo needs Git for Windows here, or git in its distro.
- **Tasks from other computers.** Settings → "Let my other computers run tasks on this PC" does what the separate
  `agterm-worker.exe` did (`windows-worker/README.md`), as `agterm.exe --worker`, started when you sign in. It
  keeps the old program's pairing code and removes that program.
- **`agterm <folder>`** opens a tab there. There is one window per user; a second launch goes to it.
- **Themes.** Ink (dark) and Paper (light), the Mac app's colors; switch in Settings (gear, Ctrl+,).
- **Agent detection.** claude, codex, grok, opencode, gemini, cursor-agent, amp and the rest of the
  Mac app's list. Native tabs: the tab shell's process tree, every second. WSL tabs: see below.
  Status: working while the agent printed in the last 3 seconds (Claude's own busy flag when it
  has one), needs you when a permission prompt is on screen (the Mac app's prompt rules), done
  when it finished while you were in another tab, idle otherwise.
- **The agterm MCP server.** In every tab, agterm's folder of agent wrappers comes first on PATH.
  `claude`, `codex`, `opencode`, `kilo` and `amp` run through `agterm-exec.exe`, which starts the
  real program with agterm's MCP server (with project memory when the folder is a git repo) and the
  tab's id (`AGMUX_THREAD_ID`) and socket (`AGTERM_TEAM_SOCK`), the same arguments the Mac app adds.
  Servers you configured yourself win. `AGTERM_MCP=0` turns it off for one run.
- **The local socket.** `\\.\pipe\agterm-team-<user>` answers the MCP server's calls as the Mac app does:
  `sessions.list`, `sessions.send` (types the message into the tab, marked as from a peer agent),
  `board.read/post/update` (a board file in the data folder), `team.status`, and with My machines,
  the other computers' agent tabs and `machine.ask`. The tab, notification and usage calls are in
  `docs/agterm-mcp.md`.
- **agterm Teams and My machines.** Settings → Sign in links the app to your agterm Teams account in
  the browser (the token is kept in Windows Credential Manager). With "Connect my other machines" on,
  it reports this PC's agent tabs every 30 seconds, checks for messages and questions every
  4 seconds, types messages into tabs, and answers questions about a Claude, Codex or Grok
  conversation with the MCP bundle's `--answer-team-ask` (inside the distro for WSL tabs).
  `AGTERM_TEAMS_URL` points it at another server.
- **Team sessions.** Teammates in agterm Teams who turn it on share a board per repo and see each other's
  agent tabs. Settings has a switch for each team, and one for letting teammates' agents message yours.
- **Restore.** Tabs (profile, name, folder) and settings come back on the next launch.

### WSL tabs

A WSL tab runs `wsl.exe -d <distro> --cd ~` through a small start script in the data folder
(`wsl\start.sh`, reached through `WSLENV` path translation), which starts your login shell with
your usual startup files and then puts agterm's wrapper folder first on PATH (bash through
`--rcfile`, zsh through `ZDOTDIR`, other shells through PATH alone).

- **Detection.** Linux processes are invisible to Windows' process list, so every 2 seconds, for
  each distro with open tabs, agterm runs one `sh` inside it that finds processes whose environment
  has the tab's `AGTERM_TAB_ID` (`/proc/*/environ`) and prints their command lines and folders.
  Tabs are matched by that id, so it works for any shell and for agents started from scripts.
- **The MCP server.** A Linux program can't open a Windows named pipe, so the wrappers inside WSL start
  the Windows `node.exe` through WSL interop with the bundle's Windows path; `WSLENV` carries the
  socket and tab id across. That needs Node.js on Windows. Project memory works there too.
- **Usage and conversations** are read through `\\wsl.localhost\<distro>`, from the home folder the
  agent runs with.
- **Answering questions** from other machines needs Node.js 22+ inside the distro; agterm checks
  each distro once when its first tab opens and reports `canAsk: false` for the others.

## Building

From the repo root on a Mac with Rust and mingw-w64 (the script adds the Rust target and installs
mingw-w64 with Homebrew if missing):

```sh
scripts/windows-app.sh   # .build/windows/agterm/ (the app folder), agterm.exe, agterm-windows.zip
```

Development runs on macOS too (the profile list is just your login shell; data in
`~/Library/Application Support/agterm-windows-dev`):

```sh
cd windows
cargo run --bin agterm
cargo test && cargo clippy --all-targets
```

`AGTERM_SELFTEST=<dir>` opens tabs, types a few checks into them (wrapper on PATH, the named pipe
from PowerShell, a stand-in agent), calls the socket, saves screenshots of each screen, writes
`report.json` and quits. It keeps its state in `<dir>\state` unless `AGTERM_STATE_DIR` is set, so it never
touches your tabs. Options:

| Variable | Does |
|----------|------|
| `AGTERM_SELFTEST_PROFILES=powershell,cmd,wsl:Ubuntu-24.04` | Which tabs to open; a WSL distro only when named. The scenes need two (`shell,shell` on macOS) |
| `AGTERM_SELFTEST_SIZE=1280x800` | Window size |
| `AGTERM_MCP_CHECK=<scripts/mcp-check.mjs>` | Also calls the MCP server's tools against this window |
| `AGTERM_CD_CHECK=1` | Types `cd sho` in a new tab and picks from the list; set `HOME` (`USERPROFILE`) to a folder with some projects in it |
| `AGTERM_CHAT_FILE=agy:<file>` | Shows only that conversation in the Chat view, closed and open |
| `AGTERM_PERSIST_CHECK` | Quits and reopens to check that tabs keep running (`ui/selftest_persist.rs`); set `AGTERM_STATE_DIR` too |
| `AGTERM_CHAT_LIVE=<command>`, `AGTERM_CHAT_LIVE_DIR=<folder>` | Starts a real agent and sends it one message from the chat. It uses your account, and never sends while the agent is asking something |

## Not here yet (compared with the Mac app)

- Cloud tabs, the phone app link and switching between several logins. The Usage window shows
  Codex's plan limits but not Claude's.
- In the Chat view: agl conversations.
- No ligatures.
