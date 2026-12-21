# agterm for Windows

A terminal for coding agents on Windows: tabs for PowerShell, Command Prompt and each WSL distro,
with the agent running in each tab, its status, and agterm's consult tools so the agents can see
and message each other. It is a separate app from the Mac app (Rust, egui), sharing its themes,
its consult server and the My machines protocol (`docs/my-machines.md`).

## Install

1. Build it on a Mac with `scripts/windows-app.sh` (below), or take `agterm-windows.zip` from a release.
2. Unzip the `agterm` folder anywhere, for example `%LOCALAPPDATA%\Programs\agterm`, and run
   `agterm.exe`. Keep `agterm-exec.exe` and the `mcp` folder next to it. It isn't signed, so
   SmartScreen may stop it the first time: **More info → Run anyway**.
3. For consult (agents reaching each other), install Node.js 22 or later on Windows. Without it
   agents still run, just without the consult tools; Settings shows which case you are in.

No administrator rights are needed. Settings and tabs are kept in `%APPDATA%\agterm`.

## What it does

- **Tabs.** Ctrl+T opens the default profile; the chevron next to + lists them all: PowerShell
  (PowerShell 7 when installed, else Windows PowerShell), Command Prompt, and one per WSL distro
  (`wsl.exe -l -q`; Docker Desktop's distros are left out). Ctrl+W closes, Ctrl+Tab and
  Ctrl+Shift+Tab switch, Ctrl+1…8 pick a tab and Ctrl+9 the last one. Double-click a tab to rename
  it (Enter keeps, Esc cancels, an empty name goes back to the title). Each tab shows its title,
  then the agent's status (WORKING, NEEDS YOU, DONE, IDLE), the agent, the folder and the git branch.
- **Terminal.** alacritty's terminal emulator with 10,000 lines of scrollback. Select with the mouse
  (double-click a word, triple-click a line); Ctrl+C copies when there is a selection and
  interrupts otherwise, Ctrl+Shift+C always copies, Ctrl+V and Ctrl+Shift+V paste, right-click copies
  the selection or pastes. Ctrl+= / Ctrl+- / Ctrl+0 change the font size. JetBrains Mono is bundled.
- **Themes.** Ink (dark) and Paper (light), the Mac app's colors; switch in Settings (gear, Ctrl+,).
- **Agent detection.** claude, codex, grok, opencode, gemini, cursor-agent, amp and the rest of the
  Mac app's list. Native tabs: the tab shell's process tree, every second. WSL tabs: see below.
  Status: working while the agent printed in the last 3 seconds (Claude's own busy flag when it
  has one), needs you when a permission prompt is on screen (the Mac app's prompt rules), done
  when it finished while you were in another tab, idle otherwise.
- **consult and memory.** In every tab, agterm's folder of agent wrappers comes first on PATH.
  `claude`, `codex`, `opencode`, `kilo` and `amp` run through `agterm-exec.exe`, which starts the
  real program with agterm's consult server (and project memory when the folder is a git repo) and the
  tab's id (`AGMUX_THREAD_ID`) and socket (`AGTERM_TEAM_SOCK`), the same arguments the Mac app adds.
  Servers you configured yourself win. `AGTERM_MCP=0` turns it off for one run.
- **The local socket.** `\\.\pipe\agterm-team-<user>` answers consult's calls as the Mac app does:
  `sessions.list`, `sessions.send` (types the message into the tab, marked as from a peer agent),
  `board.read/post/update` (a board file in the data folder), `team.status`, and with My machines,
  the other computers' agent tabs and `machine.ask`.
- **agterm Teams and My machines.** Settings → Sign in links the app to your agterm Teams account in
  the browser (the token is kept in Windows Credential Manager). With "Connect my other machines" on,
  it reports this PC's agent tabs every 30 seconds, checks for messages and questions every
  4 seconds, types messages into tabs, and answers questions about a Claude, Codex or Grok
  conversation with the consult bundle's `--answer-team-ask` (inside the distro for WSL tabs).
  `AGTERM_TEAMS_URL` points it at another server.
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
- **consult.** A Linux program can't open a Windows named pipe, so the wrappers inside WSL start
  the Windows `node.exe` through WSL interop with the bundle's Windows path; `WSLENV` carries the
  socket and tab id across. That needs Node.js on Windows.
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
from PowerShell, a stand-in agent), calls the socket, saves screenshots of every tab in Ink and the
first in Paper, writes `report.json` and quits. `AGTERM_SELFTEST_PROFILES=powershell,cmd,wsl:Ubuntu-24.04`
picks the tabs and `AGTERM_SELFTEST_SIZE=1280x800` the window size. It keeps its state in
`<dir>\state` unless `AGTERM_STATE_DIR` is set, so it never touches your tabs.

## Not here yet (compared with the Mac app)

- Team sessions with teammates (`team.list/ask/send` answer that they aren't available), the Chat
  view, the changes panel, split panes, search in scrollback, notifications, the phone app link,
  cloud tabs, Macs & PCs task running, auto-update.
- Tabs end when the app quits: there is no sessions helper keeping shells alive. Restored tabs
  start new shells in the folder they were last seen in.
- Only Claude conversations are found on Windows (`~/.claude/sessions`), so other machines can ask
  Claude tabs but not Codex or Grok ones yet, and `fork` in `sessions.list` is only offered for
  native Claude tabs.
- Inside WSL agents get consult only, not project memory; cursor-agent gets no consult wiring.
- No mouse reporting to programs (mouse selection always selects), no ligatures, no IME composing
  window position.
- The named pipe uses Windows' default security (your user and administrators; other users can read
  but not write); the Mac app's socket is owner-only.
