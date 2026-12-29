# Agent Instructions

agterm is a macOS terminal for coding agents (SwiftPM, AppKit), plus agterm Remote, its iPhone app.

## Layout
| Path | What |
|------|------|
| `Sources/AgTerm/` | The Mac app (AppKit, SwiftTerm) |
| `Sources/AgTermCore/` | Logic shared with the iPhone app: no AppKit, no SwiftTerm imports |
| `Sources/AgTermSessionKit/` | The session helper's server, socket code and entry point (shells live here, not in the app). The helper is the app's own executable run as `agterm --sessions-helper`, so it keeps agterm's code identity and privacy permissions; don't split it back into a separate binary |
| `Sources/agterm-sessions/` | The sessions helper alone, built only on Linux, for cloud sessions (`docs/cloud-sessions-plan.md`). Keep `AgTermCore` and `AgTermSessionKit` building on Linux, and watch descriptors with `FDSource`, never `DispatchSource`: libdispatch there crashes as they hang up |
| `Vendor/SwiftTerm/` | SwiftTerm with local changes; edit in place, keep the comments explaining each change |
| `Mobile/` | agterm Remote (iOS); see `Mobile/README.md` |
| `Tests/AgTermCoreTests/` | XCTest for `AgTermCore` |
| `Tests/AgTermSessionKitTests/` | XCTest for the session helper (runs a server in-process) |
| `site/` | agterm.dev landing page (Vercel) |
| `windows-worker/` | agterm-worker (Rust): the Windows PC side of Settings → Macs & PCs, speaking the same TLS-PSK link and `SessionWire` frames as a Mac worker; built with `scripts/windows-worker.sh` (cross-compiles with mingw-w64) and attached to each release as `agterm-worker.exe`; see `windows-worker/README.md` |
| `windows/` | agterm for Windows (Rust, egui, alacritty_terminal): tabs for PowerShell, cmd and WSL, split panes, agent detection, the Chat view, the agterm MCP server over a named pipe, My machines, signed updates, tasks for Macs; built with `scripts/windows-app.sh` (cross-compiles with mingw-w64); see `windows/README.md` |
| `Resources/mcp/` | The `agterm` MCP server agents in tabs get, on both apps; built from agmux's `sidecar/`. See `docs/agterm-mcp.md` |
| `agl/` | agl, the local-model coding agent (Rust). agterm.app ships it as `Contents/MacOS/agl` and links it into its bin folder, first on PATH in tabs; see `agl/README.md` |
| `teams/` | agterm Teams (teams.agterm.dev, formerly agmux Teams): Worker, D1 and web UI, shared with agmux, which still calls teams.agmux.dev; see `teams/README.md` |
| `cloud/` | agterm Cloud: the machine image (`Dockerfile`, `entrypoint.sh`) and the control plane Worker (`control/`, TypeScript, D1); see `docs/cloud-sessions-plan.md` |

## Commands
| Task | Command |
|------|---------|
| Build | `swift build` |
| One test class | `swift test --filter ChangelogTests` |
| All tests | `swift test` |
| Linux tests (OrbStack/Docker) | `docker run --rm -v "$PWD":/src -v agterm-linux-build:/build -w /src swift:6.4-noble swift test --scratch-path /build` |
| Control plane tests | `cd cloud/control && npm test && npm run typecheck` |
| Cloud image | `docker build -f cloud/Dockerfile .` |
| Publish the cloud image | `cloud/publish.sh`: a dated tag on Fly's builder, set as the control plane's `CLOUD_IMAGE`; stopped machines move to it within the hour, running ones keep their tabs |
| Windows app tests | `cd windows && cargo test && cargo clippy --all-targets`; self-test: `AGTERM_SELFTEST=<dir> cargo run --bin agterm` (screenshots and `report.json`) |
| agl tests | `cd agl && cargo test` |
| Teams tests | `cd teams && npm test && npm run typecheck` |
| Deploy Teams | `cd teams && npx wrangler deploy` (apply any new `migrations/` to D1 `agmux-teams` first; agmux and older agterm builds use the same API) |
| Deploy the control plane | `cd cloud/control && npx wrangler deploy` (secrets: `FLY_API_TOKEN`, `STRIPE_SECRET_KEY`, `STRIPE_WEBHOOK_SECRET`) |
| Cloud machine for development | `scripts/cloud-dev.sh && set -a && . .build/cloud-dev.env && set +a`, then run the app (Shell → New Cloud Tab), or a self-test: `AGTERM_CLOUD_CHECK=1`, `AGTERM_MOVE_CHECK=1` or `AGTERM_RETURN_CHECK=1` with `AGTERM_SELFTEST=<dir>`. `scripts/cloud-dev.sh stop` removes it |
| Off-screen UI self-test | `AGTERM_SELFTEST=<dir> AGTERM_FEATURE_CHECK=1 .build/debug/AgTerm` (without `AGTERM_STATE_DIR` it uses a private temp state folder and sessions helper) |
| Site screenshots | `scripts/site-shots.sh`: renders the hero, Chat view and changes panel shots into `.build/site-shots` with stand-in agents (crop and copy the ones you want into `site/`) |
| Install locally | `./install.sh --adhoc` |
| Release build | `scripts/bundle.sh` |
| Publish a release | `scripts/release.sh` (maintainer only; `--dry-run` writes the appcasts in `dist/release` and publishes nothing) |
| Model prices | Edit `prices.json` (USD per million tokens) and push to main: agterm and agmux download it daily and its rows win over their built-in tables. Copy new rows into `PriceTable.swift` (and agmux `usage_stats::model_pricing`) by the next release, for offline use |
| Analytics allow-lists | `scripts/analytics-sync.sh <agmux/analytics-service>`: deploys the service when it doesn't accept every id in `docs/analytics-allowlist.json` (release.sh runs it; a new agent or feature goes in that file, `AnalyticsTests` checks) |
| Cut a beta | Set `VERSION` to `1.1.0-beta.1` (next: `-beta.2`), add its CHANGELOG section, commit, `scripts/release.sh`: a GitHub prerelease plus the `beta-feed` appcast |
| Make a beta key | `scripts/beta-key.sh [--days N] "<tester name>"` (key pair in 1Password "agterm Beta Key Signing Key"; `--init` made it, once) |

## Self-tests
- `Sources/AgTerm/SelfTest.swift` holds them; each `AGTERM_*_CHECK=1` picks one check and prints `selftest:` lines. The quit-and-relaunch check (`AGTERM_PERSIST_CHECK=1`, `persist:` lines) is in `SelfTestPersist.swift`; the beta updates row (`AGTERM_BETA_CHECK=1`, optionally with `AGTERM_BETA_KEY=<key>` to check a real key) in `SelfTestBeta.swift`.
- `AGTERM_MACS_CHECK=1` (`SelfTestMacs.swift`) turns on Settings → Macs' worker as a launchd job on port 47998, pairs this Mac with itself and runs `agterm-remote` through it; it turns the worker off and restores your paired Macs when done.
- `scripts/pc-tabs-check.sh <dir>` (`AGTERM_PC_CHECK=<pairing code>`, `SelfTestPc.swift`) shows a PC's tabs in the Mac window, with agterm for Windows' development build standing in for the PC; `AGTERM_PC_CODE=<pairing code>` uses a real one, where it opens and closes one tab. See `docs/pc-tabs.md`.
- `scripts/mac-tabs-check.sh <dir>` (`SelfTestShare.swift`) shows one Mac's tabs on another with two copies of the debug app. `scripts/link-check.sh <dir>` connects computers by clicking Allow, through a local Teams server: Mac to Mac, Mac to PC and PC to Mac. See `docs/my-machines.md`.
- `AGTERM_SIGNIN_CHECK=1` (`SelfTestSignIn.swift`) snapshots the "Connect your computers" window in each state and the sheets for connecting two computers, in Ink and Paper; it sends nothing. Windows: `sign-in-*` in the app's self-test.
- `AGTERM_STATUS_CHECK=1` (`SelfTestStatus.swift`) runs a stand-in Antigravity that reports its state over OSC 7501 (`ProgramStatus`); `AGTERM_STATUS_AGY_DB=<conversation .db>` adds its model and tokens.
- `AGTERM_STATUS_LIVE_CHECK=codex,agy` (or `claude`, `grok`; `SelfTestStatus.swift`) starts the real agents in tabs, sends each one short message and prints the status, title and usage the tab shows; it uses their accounts, and `AGTERM_CHAT_LIVE_DIR` puts them in a folder they already trust. With `AGTERM_STATUS_LIVE_STEPS=1` it instead interrupts an answer, leaves a permission question open, refuses it, and quits the agent mid-answer.
- `AGTERM_RECORDS_CHECK=opencode:<folder>,claude:<session ID>` (or `omp:<session file>`, `kilo`, `pi`, `gemini`, `kimi`, `droid`, `cursor-agent`, `cline`, `auggie`, `aider`; `SelfTestRecords.swift`) prints the model, tokens, cost, lines and Chat rows a tab would show for real conversations on this Mac (`AgentRecords`, `ClaudeEdits`); `=1` checks two stand-in Pi tabs in one folder. Windows: `records.rs`, `lines.rs`, and the ignored test `real_conversations`.
- `AGTERM_LOAD_CHECK=1` (`SelfTestLoad.swift`) prints CPU use with eight tabs, at rest and working; `=20` keeps them working for 20 minutes and prints memory. Measure an optimized build: `swift build -c release -Xswiftc -DDEBUG --scratch-path .build/load`, then run `.build/load/release/AgTerm`. A plain release build has no self-tests and starts as the normal app.
- `AGTERM_WELCOME_CHECK=1` (`SelfTestWelcome.swift`) snapshots the 1.2 welcome window in Ink and Paper.
- `AGTERM_CHAT_CHECK=1` (`SelfTestChat*.swift`) runs the Chat view on fixtures for all five agents (Antigravity's is a SQLite file, `SelfTestChatAgy.swift`). `AGTERM_CHAT_LIVE_CHECK=claude,codex,grok,agy` (`SelfTestChatLive.swift`) runs the real agents, sends two messages through the composer and checks the replies; it uses their accounts, and `AGTERM_CHAT_LIVE_DIR_CODEX=<folder>` puts Codex in a folder it already trusts. It never answers trust or update prompts.
- `scripts/phone-chat-check.sh agy,opencode [folder]` (`AGTERM_PHONE_CHECK=1`, `SelfTestPhone.swift`) stands in for the relay and the phone: opens real agents in tabs, sends each a message and checks its answer comes back as Chat rows. It uses their accounts; give a folder they trust.
- `AGTERM_DELIVER_LIVE_CHECK=claude,codex,grok` (`SelfTestDeliver.swift`) sends real agents a message over a half-written draft and checks the draft comes back (`AgentDelivery`, `InputBox`; Windows: `draft.rs`, `hub.rs`). Run it when an agent changes its input box; it uses their accounts.
- Quitting leaves tab shells running in the sessions helper (`agterm --sessions-helper`), so self-tests end the helper's sessions when they exit.
- PNG snapshots land in the `AGTERM_SELFTEST` directory; look at them after UI changes.
- Add a check there for any UI change you can't cover with a unit test.
- Debug builds keep their own state (`agterm-dev`); `AGTERM_STATE_DIR` overrides it, so tests never touch the installed app's tabs.

## Session helper compatibility
The sessions helper outlives app updates: someone who keeps tabs open keeps the helper from the version they started it with, possibly several releases back, and a helper bug can't be fixed by an update until they choose Quit and End Sessions. So:
- Every app version must keep working with every helper version already shipped, and every helper with newer apps.
- Wire changes (`Sources/AgTermCore/SessionWire.swift`) only add: new tags and new optional JSON fields (`decodeIfPresent` with a default). Never renumber or reuse a tag, rename or retype a field, or change what an existing message means.
- Receivers skip frames with unknown tags, so an old peer ignores a new message: never rely on it being answered without checking the helper's build first. A new message that passes a descriptor goes only to a peer that asked for it.
- Bump `SessionWire.protocolVersion` only together with a fallback that keeps talking to helpers of the old version.
- Test helper changes over long runs (memory, CPU) before shipping; see `HeadlessTerminalTests` and `SessionServerTests`.

## Changelog and releases
- `CHANGELOG.md` holds user-facing release notes. The app shows them in its What's New tab, and `scripts/release.sh` publishes the same text as the GitHub release notes.
- Every user-visible change adds a bullet under the next version's `## <version> — <YYYY-MM-DD>` section, in the same commit as the change.
- Bullets start with `- Added:`, `- Fixed:` or `- Changed:` and describe what the user sees, not the code.
- To release: bump `VERSION`, date the section, commit, then run `scripts/release.sh`. It stops if `CHANGELOG.md` has no section for `VERSION`.
- Betas: `VERSION` and the section heading are `1.1.0-beta.N` (`## 1.1.0-beta.1 — 2026-10-30`); the section lists what changed since the previous beta or stable release. Stable builds hide beta sections, so the `1.1.0` section repeats every change from its betas that shipped. Beta builds show both.
- Beta updates: testers paste a key from `scripts/beta-key.sh` into Settings → General (`BetaChannel`), and Sparkle then reads the `beta-feed` release's appcast, which lists the newest beta and the newest stable build. Stable apps read the latest release's appcast, which never has betas. `bundle.sh` writes a beta's CFBundleVersion as `1.1.0b1`, because Sparkle ignores everything after a "-" (`ReleaseVersion`). The beta download link is `https://github.com/neelsatyavolu/agterm/releases/download/beta-feed/agterm.zip`.

## Conventions
- Match the existing style: short doc comments on types and non-obvious functions, small files, no speculative abstractions.
- Colors come from `Theme` / `ThemePalette`; never hard-code RGB in views. Every UI change must read well in the light Paper theme as well as Ink.
- User-facing copy is plain and specific; no hype words.
- Commits: `<type>: <description>` with type feat, fix, refactor, docs, test, chore or perf.

## External References
| Need | File |
|------|------|
| Features, shortcuts, build from source | `README.md` |
| Phone relay protocol | `Mobile/README.md`, `Sources/AgTermCore/Remote/AgTermWire.swift` |
| Signing setup | `scripts/maintainer.local.example` |
