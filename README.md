# agterm

A small macOS terminal for running AI coding agents. It works like Terminal.app, but each tab shows what the agent in it is doing. This page covers the Mac app; there is also [agterm for Windows](windows/README.md).

Each tab has two lines:

```
● Fix login redirect loop
  WORKING  agmux  main                  +75 −12
```

- **Topic.** Claude Code names the task in the terminal title; agterm shows it. Other programs show their name.
- **Status.** `WORKING` while the agent runs, `DONE` when it finished while you were in another tab, `NEEDS YOU` when it rang the bell (usually a permission prompt), `EXITED` when the shell ended.
- **Folder, diff and branch.** For an agent tab, the lines it changed since it started (from a `git stash create` snapshot taken at launch, plus files it created). For other tabs, the folder's uncommitted changes.

It is a real terminal (the [SwiftTerm](https://github.com/migueldeicaza/SwiftTerm) emulator in a native AppKit window), not a wrapper around agent APIs. Nothing is installed into your agents.

## Install

Download the latest `agterm.zip` from [Releases](https://github.com/neelsatyavolu/agterm/releases/latest) or [agterm.dev](https://agterm.dev), unzip it and move `agterm.app` to Applications. It is signed and notarized, and updates itself through [Sparkle](https://sparkle-project.org) (Settings → General).

Or with Homebrew:

```sh
brew install --cask neel-xanom/agmux/agterm
```

agterm keeps updating itself after a Homebrew install, so `brew upgrade` skips it unless you pass `--greedy`. `brew uninstall --zap --cask agterm` also removes its settings and saved tabs.

macOS 14 or later.

On first launch agterm asks for Full Disk Access. Programs you run in a terminal get the terminal's permissions, so without it macOS blocks agents from Desktop, Documents, Mail and other apps' data, or keeps asking.

## Tools for agents: the agterm MCP server

Claude Code, Codex, OpenCode, Kilo Code, Cursor Agent, Amp, Pi and Oh My Pi (omp) started in an agterm tab get one MCP server, `agterm` ([`docs/agterm-mcp.md`](docs/agterm-mcp.md)):

- **Project memory** every agent in a repo reads and adds to. For folders [agmux](https://agmux.dev) knows (its `~/.agmux/agmux.db`, read even after agmux is uninstalled), agterm uses agmux's project ids and stores in `~/.agmux/projects` in place, so both apps share one memory and nothing is copied or moved. Every other git repo gets its own memory in agterm's Application Support folder. Either way the repo's `.agmux/MEMORY.md` is kept up to date. If a repo has both stores (agterm ran without agmux for a while), the one written to last is used.
- **Other agents.** See the agents in your other tabs and on your other computers, ask a read-only copy of one a question, message it, or wait for it to finish.
- **Tabs.** Open a tab with a shell, a dev server or another agent, and read any tab's output. An agent can only type into and close tabs it opened.
- **Second opinions** and diff reviews from other agents on your Mac.
- **Your other computers.** Run a command on a paired Mac or PC.
- **Notifications and usage.** Tell you something while you're elsewhere, and check tokens, cost and plan limits.

agterm puts small wrappers for these agents (and `grok`, for account switching) first on PATH in its own shells (zsh through `ZDOTDIR`, which still loads your startup files). They add the servers for this run only and edit no config files: `--mcp-config` for Claude Code (with its instructions in `--append-system-prompt`), `-c mcp_servers.…` for Codex, `OPENCODE_CONFIG_CONTENT` / `KILO_CONFIG_CONTENT` for OpenCode and Kilo (with the instructions as an instructions file), a local plugin in `--plugin-dir` for Cursor Agent (its server shows as `plugin-agterm-…`, with the instructions as an always-on rule), `--mcp-config` for Amp, a per-session `--extension` for Pi, and a plugin in `--plugin-dir` for Oh My Pi (with the instructions in `--append-system-prompt`). OpenCode 2 also gets `--standalone`, so each tab has a server of its own. If you already have a server called `agterm`, this one is called `agterm-app`; your other servers are left alone, except for the retired `agmux-memory` registration on supported launches. Grok, Gemini CLI, Factory Droid, Kimi Code and Cline don't get them: none has a way to add a server for one run without changing your settings. Start an agent with `AGTERM_MCP=0` to skip them once, or turn them off in Settings → Agents. Needs Node 22 or later on PATH. agterm's copy of the server is in `Resources/mcp`, under agmux's license.

## Starting agents and ⌘K

- **About 20 agent CLIs.** Claude Code, Codex, Grok, Gemini CLI, Antigravity, Cursor Agent, OpenCode, Kimi Code, Aider, Amp, Qwen Code, Crush, GitHub Copilot CLI, Factory Droid, Kilo Code, Cline, Goose, Auggie, Qodo, Kiro CLI, Continue, Pi and Oh My Pi all get tab status, "needs you" and lines changed.
- **New agent tab.** ⌥⌘T opens a tab in the current folder and starts your usual agent (Settings → Agents). ⌥⌘1, ⌥⌘2 and ⌥⌘3 start Claude Code, Codex and Grok; Shell → New Tab With Agent and right-clicking + list every agent you have installed. The agent is typed at the new shell's prompt, so the shell stays when the agent quits and the tab restores like any other.
- **Skip permission prompts.** Settings → Permissions can start each installed agent with its own bypass flag, such as `--dangerously-skip-permissions` (Claude Code, Antigravity), `--dangerously-bypass-approvals-and-sandbox` (Codex, which also turns off its sandbox), `--permission-mode bypassPermissions` (Grok), `--yolo` (Gemini, Kimi, Qwen, Crush), `--force` (Cursor), `--auto` (OpenCode) or `--yes-always` (Aider). Off by default. Runs where you pass a permission flag yourself, and subcommands like `mcp` or `login`, are left alone.
- **⇧⌘P command palette.** Type a few letters of any menu command or open tab and press ⏎ to run it or switch to it. Each command shows its menu and shortcut.
- **Keep Mac awake while agents run.** In the agterm menu and Settings → Agents. While an agent tab is working, agterm holds a power assertion so the Mac doesn't idle to sleep, and lets go when none is. "Also when the lid is closed" installs a root-owned helper once (an administrator's password) at `/Library/PrivilegedHelperTools/co.xanom.agterm.closed-lid`, with a sudoers rule in `/etc/sudoers.d/agterm-closed-lid` that lets you run only that file. It sets `pmset disablesleep 1` while agents work and clears it when they stop or agterm quits or crashes. It coexists with agmux's own helper. Remove it from the same place in Settings.
- **⌘K writes a command.** Describe what you want; ⏎ puts the command at your prompt to check, ⌘⏎ runs it. It goes through the CLI you're already signed in to, at its fastest setting: Claude Haiku (about 2.5 s), Codex's Luna model at its lowest effort (about 4 s) or Grok at low effort (about 5 s). Automatic uses the first one installed. The model gets your request, the tab's folder, your shell and the tab's last 150 lines (scrollback included, up to 8,000 characters), so "fix that error" or "run that again" works. It has no tools, and the run isn't kept in the CLI's history.

## Reviewing and shipping changes

The buttons at the top right of the window work on the tab you're typing in; hover one to see what it does and its shortcut.

- **Changes (⇧⌘E).** A panel beside the terminal lists each changed file with its diff. *Agent* shows what the agent in the tab changed since it started (from the same `git stash create` snapshot as the tab's line counts), *Uncommitted* everything not committed, and *Branch* everything since the branch left `main` (or the branch a worktree was made from). It reads git only while open, and again only when the tab's files change.
- **Commit (⌥⌘C).** Drafts a message with ⌘K's fast model, then Commit, Commit & Push, or Commit, Push & Open PR. The pull request gets a written title and description and opens in your browser; the toolbar then shows its number. On the default branch, a pull request first moves the work to a new `agterm/…` branch. Needs the [GitHub CLI](https://cli.github.com) for pull requests.
- **Worktrees (⇧⌘N).** A new branch in its own folder, `~/.agterm/worktrees/<repo>/<branch>`, with ignored `.env`, `.env.*` and `.envrc` files copied in, opened in a new tab running the agent you pick and, optionally, its first task. If the repo has `.agterm/worktree-setup.sh`, the tab runs it first. Remove This Worktree deletes the folder (and, if you tick it, the branch) after saying what would be lost.
- **Hand off.** Writes the conversation so far to a file in the repo's `.git/agterm/handoffs` and starts Claude Code, Codex, Grok, Pi or Gemini CLI in a new tab, told to read it and carry on.
- **Usage (⇧⌘U).** Tokens and estimated cost by day, model and project, read from Claude Code and Codex transcripts on this Mac (estimates at API prices, not your bill), and each login's limits.
- **Project memory.** Agents started in agterm share one memory per repo: each starts with what earlier agents saved and their latest handoffs, and saves what the next one should know. Window → Project Memory shows it.
- **Reopen closed tabs.** ⇧⌘T brings back the tab you closed last and resumes its agent conversation; Shell → Recently Closed lists the last 10.

## Switching accounts when an agent runs out

Add more Claude Code, Codex or Grok logins in Settings → Accounts. Each one signs in through the CLI's own login, in a tab, into its own folder (`CLAUDE_CONFIG_DIR` / `CODEX_HOME` / `GROK_HOME`; Grok also gets its own leader socket there). Conversations, settings, skills and MCP servers are shared with your own login through symlinks, so any login can resume any conversation.

- **Sees the limit at once.** Claude Code writes a 429 record into the conversation when it stops at a limit, and Codex logs a usage-limit event. agterm follows each agent tab's transcript and reacts within a second, instead of waiting for a usage poll. Grok records no such thing, so while Grok runs on a login agterm manages, that login's usage is checked every minute.
- **Picks a login that has room.** It checks every login's usage through its own CLI (Claude Code's `get_usage`, Codex's app-server `account/rateLimits/read`; no Keychain reads, no model calls). Grok's CLI has no usage request, so agterm asks grok.com's billing endpoint, the one Grok's own usage view reads, with that login's token and takes the one with the most left.
- **Resumes the same conversation.** It stops the agent, runs `claude --resume <id>`, `codex resume <id>` or `grok --resume <id>` with your original options on the new login in the same tab, and tells it to continue, so the turn that hit the limit finishes. You get a notification saying which account it moved to.
- **New sessions** start on your own login while it has usage, and on the login with the most left while it doesn't. At most 3 switches per tab in 30 minutes, so two empty logins can't loop.
- **Team accounts.** If you're signed in to agterm Teams and your team shares Codex or Grok logins there, agterm borrows one once every login of yours for that agent is out, for a running session or a new one. It works like agmux: the login is lent to one tab at a time, renewed every minute with the tokens the CLI refreshed, and handed back (tokens included) as soon as the agent exits, or when you quit. Quitting stops the agent on a borrowed login even in a tab that keeps running; an update's relaunch leaves it running. A login that runs out is reported to the team so nobody else gets it, and the tab moves to another. The borrowed copy lives only in its own folder and is deleted on return. Settings → Accounts lists the team's logins with their usage and who is using them. A team's owners and managers can add a login there with Add Team Account…: it signs in in a tab, goes to agterm Teams, and agterm deletes its own copy, so only the team holds its tokens. Owners, and managers for the logins they added, rename, pause and remove them in Window → Team Dashboard. Claude logins can't be shared, as in agmux.

## agterm Teams and the phone app

Neither needs agmux installed: agterm Teams is a hosted service at teams.agterm.dev (code in `teams/`) that agmux uses too, and the phone connects through agmux's hosted relay.


- **Teams.** Settings → Teams & Phone links agterm as its own device (a browser sign-in, like agmux) and reports hourly totals for Claude Code and Codex sessions started in agterm: tokens, estimated cost, active time, turns, tool calls by kind, and lines changed as counts. Never prompts, replies, code, diffs, paths or terminal output, and never sessions started elsewhere. Codex sessions are marked with `originator: agterm`; Claude sessions are the ones agterm saw in its tabs. The counting is a port of agmux's own, with its tests. Window → Team Dashboard shows the team's numbers the way agmux's team dashboard does: usage and estimated spend over time, per member and per Claude or Codex login, the budget and the shared logins. It fetches when opened or refreshed, never in the background, and keeps the last reply for offline use.
- **Phone.** agterm Remote, agterm's own iPhone app ([`Mobile/`](Mobile/README.md); on TestFlight for now), pairs from Settings → Teams & Phone with a QR code. Your tabs show up as agterm draws them; open one to see its live screen in your theme's colors, answer an agent's prompt with a tap, type a reply, press keys a phone keyboard lacks (Esc, arrows, Tab, ^C) or stop it. Claude Code, Codex, Grok, agl, Antigravity, Pi, Oh My Pi, OpenCode, Kilo Code, Gemini CLI, Kimi Code, Droid, Cursor Agent, Cline, Auggie and Aider tabs also read as a conversation. The + button opens a new tab on the Mac running any agent you have installed, in one of your folders. "Needs you" and "finished" arrive as notifications while the app is closed. The agmux phone app still works with agterm too, but keeps one paired Mac, so pairing agterm replaces agmux on that phone. Traffic goes through the agmux relay over TLS.

## Running tasks on your other Macs and Windows PCs

Agents can send heavy work, such as full builds, test suites and renders, to another Mac or a Windows PC you own while they keep working on this one.

- **Set up.** On the Mac that will do the work, turn on Settings → Macs & PCs → "Let my other Macs use this Mac" and click Copy Pairing Code. On your main Mac, paste the code in Settings → Macs & PCs. Signed in to the same account on both (Xanom, GitHub or Google; no team needed), you can skip the code: click the computer's name beside the window buttons, pick Connect to…, and click Allow on the other one. The worker runs as its own launchd job (agterm run as `agterm --sessions-helper --mac-listen`), so it keeps serving after agterm quits there, until you turn it off. It is found with Bonjour on the local network, or at its `.local` name and port 47821 (a Tailscale address works too).
- **Use.** `agterm-remote run -- "npm ci && npm test"` from a project folder copies its git repo to the other Mac with rsync, into `~/agterm-tasks/<this Mac>/…` there, runs the command in that Mac's login shell, prints its output as it comes and exits with its status. Git-ignored files (node_modules, build output, `.env`) aren't sent, and what the other Mac builds stays for the next run. `--back` copies back the files the command made or changed, `--mac <name>` picks a Mac, `--no-sync` reuses the last copy, and `agterm-remote list` shows which Macs answer. Ctrl-C stops the command there too. Claude Code, Codex and the other agents agterm gives instructions to are told about the paired Macs and when to use them.
- **Another computer's tabs.** With a PC or another Mac paired, click the computer's name beside the window buttons (or press ⌃⌘M) to show its tabs in the window instead of this Mac's; see [`docs/pc-tabs.md`](docs/pc-tabs.md).
- **Windows PCs.** In [agterm for Windows](windows/README.md), turn on Settings → "Let my other computers use this PC", copy the pairing code and paste it into Settings → Macs & PCs on your Mac. It starts when you sign in to Windows, runs with agterm closed and listens on port 47821. For a PC without agterm, each release also has [`agterm-worker.exe`](windows-worker/README.md), which does the same. Commands run in PowerShell (PowerShell 7 if installed, else Windows PowerShell 5.1) under `%USERPROFILE%\agterm-tasks\<this Mac>\…`. There's no rsync on Windows, so the worker lists its copy, the Mac sends the files that differ in size or time as a tar and names the ones to remove; git-ignored files the PC made are left alone. Agents are told which computers are PCs and to write PowerShell for them. Turn the setting off to stop it (`agterm-worker uninstall` for the separate program).
- **Agents already running.** When you add a Mac or PC, agterm types a short note into every agent tab already running, marked as coming from agterm rather than you, saying it's there and how to use it.
- **Security.** The pairing code holds a random 256-bit secret. The link is TLS keyed from it (a pre-shared key, so there are no certificates), and the worker also checks a token derived from it. A PC's code works the same way. Anyone with the code can run commands as you on the worker, so treat it like a password; New Code unpairs every Mac that has the old one.

## Tabs come back

Quit with tabs open and the next launch reopens them: folder, history with colors, and the selected tab. A tab that was running Claude Code or Codex types `claude --resume <its session>` or `codex resume <its session>` with the original flags, so you're back in the same conversation. Pi and Oh My Pi reopen the exact session file when available. Other agents come back on their latest conversation in that folder, with each CLI's own option (`grok --continue`, `gemini --resume latest`, `opencode --continue`, and so on for Antigravity, Cursor, Kimi, Aider, Droid, Kilo, Auggie, Copilot and Goose). Other programs aren't rerun. Saved state lives in `~/Library/Application Support/co.xanom.agterm/workspace.json`, readable only by you.

Tabs also keep running when agterm quits (⌘Q), updates, crashes or is force quit. Each tab's shell runs in a small helper (agterm itself, run as `agterm --sessions-helper` as its own launchd job, so force quitting agterm or an app an agent opened doesn't end it), and the next launch reconnects to it: an agent that was mid-task is still working, on the same screen. A tab whose shell ended while agterm was closed reopens from its saved history as above. Closing a tab or the window ends its shells; agterm → Quit and End Sessions ends every tab's shell and quits. Tabs kept across updates start with updates from 1.0.2; the update to 1.0.2 itself restarts them as before. The helper shows up as a second `agterm` process in Activity Monitor, so `killall agterm` also ends kept tabs. Before going back to an older version of agterm, choose agterm → Quit and End Sessions, or its tabs keep running out of sight.

## How status works

agterm reads signals the terminal already has, so it needs no hooks or plugins:

| Signal | Source |
|---|---|
| Working / idle | Claude Code's title prefix: `◐`/`◑` while working, `✳` when idle (braille spinners also count). Programs without one count as working while they print output that isn't an echo of your typing. |
| Needs you | An agent's permission prompt on screen (a numbered choice under a `❯` or `›` cursor, as Claude Code and Codex draw them), in any tab including the one you're looking at; or the bell, while the tab is in the background |
| Folder | The foreground process's working directory (`proc_pidinfo`) |
| Diff | `git status --porcelain -b` and `git diff HEAD --shortstat`, every 3 seconds, off the main thread |

## Shortcuts

| Keys | Action |
|---|---|
| ⌘T / ⌘W | New tab (in the current tab's folder) / close the tab you're typing in |
| ⇧⌘T | Reopen the tab you closed last, with its history, resuming the agent conversation it was running |
| ⌘D / ⇧⌘D | Split right / down: an empty pane opens, then pick another tab (or click one in the tabs) or a new shell to show there. Drag the line between panes to resize. Shell → Unsplit puts each back in its own tab |
| ⌘[ ⌘], ⌥⌘ + arrows | Move between the panes of a split |
| ⌃⌘S | View → Tabs on the Left: a sidebar showing each tab's agent and logo, model, spend and run time; with many tabs it shows less so they fit |
| ⌥⌘T, ⌥⌘1–3 | New tab running your usual agent, or Claude Code, Codex, Grok |
| ⌘K | Describe a command and have a fast model write it |
| ⇧⌘E / ⌥⌘C | Show changes / commit, push or open a pull request |
| ⇧⌘N | New worktree tab |
| ⇧⌘U | Usage |
| ⌘Q | Quit, leaving tabs running for next time (agterm → Quit and End Sessions ends them instead) |
| ⌘1–⌘9, ⌘⇧[ ⌘⇧], ⌃Tab | Switch tabs |
| Drag a tab, ⌘⇧← ⌘⇧→ | Reorder tabs |
| Right-click a tab | Rename it (also Shell → Rename Tab…), pin it, mark it unread to come back to (⌥⌘U), open a new tab in its folder, split it or show it beside the current tab, unsplit, copy its folder path, show it in Finder, or close it |
| ⌘= ⌘- ⌘0 | Font size |
| ⌘, | Settings: General, Appearance, Agents, Permissions, Accounts, Command (⌘K), Teams & Phone |
| Drag onto a tab | Files and folders type their escaped paths, as in Terminal.app. Images from a browser or screenshot tool are saved to a temp file first, so Claude Code can attach them. |

Closing a tab or the window, or Quit and End Sessions, asks first if a program is still running. ⌘Q asks only when a Codex agent on a team login will stop, since team logins aren't kept between runs. While you type `cd <name>`, a list of matching folders (from your home folder and folders your tabs have been in) shows under the cursor; ⇥ or a click picks one. When an agent finishes or needs you in a tab you aren't looking at, agterm can post a notification and play a sound; clicking it opens that tab.

A see-through background blurs what's behind it, more strongly the more transparent it is, so text in other windows doesn't show through sharp. Full screen is always solid.

## Build from source

Needs Xcode 16 or later (Swift 6) and the Metal toolchain (`xcodebuild -downloadComponent MetalToolchain`).

```sh
swift test               # unit tests for the status, title, git and settings logic
./install.sh --adhoc     # build, sign ad hoc and install to /Applications
```

`swift run AgTerm` also works for quick checks. `AGTERM_SELFTEST=<dir> .build/debug/AgTerm` renders the window off screen into PNGs and checks that closed tabs leave no processes behind.

Maintainers: `./install.sh` and `scripts/release.sh` sign with a Developer ID certificate and notarize; copy `scripts/maintainer.local.example` to `scripts/maintainer.local` first.

## License

[MIT](LICENSE)
