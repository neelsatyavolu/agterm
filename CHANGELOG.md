# Changelog

## 1.8.9 — 2026-12-30

- Fixed: Agents can ask Gemini models for a second opinion through Antigravity whatever your Antigravity settings are. agterm refused unless they were read-only; now each question is limited to reading instead.
- Fixed: Asking Antigravity with both a model and an effort works when the model's name already has a level in it.
- Added: The list of agents to ask shows Antigravity's models.

## 1.8.8 — 2026-12-30

- Fixed: A tab from another computer fills your Mac window as soon as you open it or come back to the window. Before, it could leave empty space at the bottom until you typed. Typing on the other computer still gives the tab that window's size.

## 1.8.7 — 2026-12-29

- Fixed: Antigravity tabs show their title, model, tokens, cost and lines changed as soon as agterm opens. They stayed empty until you sent a message.
- Fixed: An Antigravity tab that agterm reopens goes back to its own conversation, not the latest one in its folder.

## 1.8.6 — 2026-12-29

- Added: Antigravity tabs show its logo on Mac.
- Fixed: Antigravity tabs show the conversation's name again. Some showed the last message you sent instead.

## 1.8.5 — 2026-12-29

- Added: Chat for Oh My Pi in agterm Remote 1.2.1. Version 1.2.0 showed only the terminal for omp tabs.
- Changed: Oh My Pi tabs leave out the emoji and label omp puts in front of its titles, so "🌐 AGENT: Make the release" shows as "Make the release".

## 1.8.4 — 2026-12-28

- Added: Oh My Pi (omp) works like the other agents on Mac and Windows. Its tabs show its logo (on Mac), status, title, model, tokens, cost and lines changed, and ask for you when it has a question. Chat works on Mac, Windows and in agterm Remote. omp gets agterm's tools and shared memory, and its conversation comes back when agterm reopens your tabs.
- Added: Chat for OpenCode on Windows.
- Fixed: Pi and Oh My Pi tabs show the conversation's name, or your first message until it has one, instead of "π" and the folder.
- Fixed: OpenCode 2 tabs show their model, tokens, cost, lines changed and Chat again. OpenCode 2 moved its conversations to a new place.
- Fixed: Each OpenCode 2 tab gets agterm's tools as itself. Before, tabs shared one OpenCode server and could act as each other.
- Fixed: A new OpenCode tab no longer shows "New session" and a date as its title.

## 1.8.3 — 2026-12-28

- Fixed: A Claude Code tab no longer says Working when its turn is over and only a background shell is still running. It shows Done, then nothing once you've looked. Your computer still stays awake while the shell runs, if you have that turned on.
- Fixed: An Antigravity tab no longer says Needs You because a plan it wrote hasn't been reviewed. It still does when it asks to run a command or asks you a question.

## 1.8.2 — 2026-12-28

- Added: Chat in agterm Remote for Antigravity, Grok, agl, OpenCode, Kilo Code, Gemini CLI, Kimi Code, Droid, Cursor Agent, Cline, Auggie and Aider: replies, and for most of them thinking, commands and edits. The Mac and the iPhone app both need this version.
- Added: The Mac's Chat view works for OpenCode, Kilo Code, Gemini CLI, Kimi Code, Droid, Cursor Agent, Cline, Auggie and Aider too.
- Fixed: Opening Chat in agterm Remote before a tab's first message says there's no conversation yet, instead of loading forever.

## 1.8.1 — 2026-12-27

- Added: Sign in with your Xanom account. It works on Mac and Windows without a team. If its email matches your GitHub or Google sign-in, you keep the same account.
- Added: Connect your computers without copying a code. Sign in on both, click the computer's name at the top left, choose the other one and click Allow on it. Both show the same short code so you can tell it's yours. Pairing codes still work without an account.
- Added: Open another Mac's tabs in your window, as you can with a PC. Read, type, and open or close tabs there. Both Macs need this version.
- Changed: "Let my other computers run tasks on this PC" is now "Let my other computers use this PC", because it also covers tabs. The Mac setting changed the same way.
- Fixed: Scrolling works in a PC's tab as soon as you open it, including in Claude Code. Before, the wheel did nothing until you typed there.
- Fixed: When a PC's tab is shorter or narrower than your Mac window, the space around it matches the window instead of showing your desktop through it.

## 1.8.0 — 2026-12-27

- Added: Use Pi in Chat on Mac, Windows and agterm Remote. Follow the current branch, see commands and edits, and check the model and context usage. Mac tabs can hand off to Pi and reopen the same saved conversation.
- Added: Interactive Pi sessions on Mac, Windows and WSL get agterm’s tools through a temporary extension. Pi can work with tabs, coordinate with agents and use shared project memory without changing your Pi settings.
- Fixed: Watching a PC tab on your Mac keeps the PC’s terminal size. Typing takes control of the size, and both windows fit the full grid so the prompt stays visible.
- Fixed: If Windows blocks the connection to an administrator window, agterm explains how to reconnect. Opening the PC from a Mac no longer tries to start another window in that case.
- Changed: agterm Remote follows your iPhone’s appearance. Search for tabs, filter by status and preview approval requests from the tab list.
- Fixed: Remote keeps drafts when you switch tabs and lets you recover replies the Mac didn’t confirm. It waits for fresh tab information after reconnecting.
- Changed: The sidebar reads the focused agent first and reuses totals for unchanged Claude and Codex conversations.
- Fixed: Codex updates context counts from response records and handles token counter resets and pricing in forked conversations. Grok excludes cache writes and flags missing costs.
- Fixed: Changes handle Windows line endings, filenames such as [id].swift and lines that look like patch headers. Remote counts the whole Codex patch even when the preview is shortened.
- Changed: Use agterm’s memory and handoff tools in agent tabs. Calls to the retired agmux-memory server now report which tools to use on supported launches.
- Fixed: A first task in an empty folder can run on a paired Windows PC.

## 1.7.0 — 2026-12-26

- Added: See and use a paired PC's tabs from your Mac. Click "This Mac" beside the window buttons (or press ⌃⌘M) and pick the PC: the sidebar lists its tabs, and the one you open is live, so you can type in it, open new ones with + and close them. Everything keeps running on the PC when you switch back or lose the connection. The Mac talks straight to the PC, and nothing is sent while you're on This Mac. The PC needs agterm 1.7 with "Let my other computers run tasks on this PC" turned on in Settings → Computers.
- Added: If you aren't signed in to agterm Teams, agterm asks once, on Mac and Windows, and shows what signing in adds and what it shares. On Mac it's also under agterm → Connect Your Computers.

## 1.6.1 — 2026-12-26

- Fixed: agterm Teams no longer counts what a Claude conversation used before you resumed it in an agterm tab.

## 1.6.0 — 2026-12-26
- Changed: Agents in agterm tabs get one MCP server, `agterm`, in place of `consult` and `agmux-memory`. It has a name of its own, so it no longer clashes with a consult or memory server you set up. Saved memory stays where it is. The tool names changed, so agents ask again for permissions you had saved for the old ones.
- Added: Agents can open a tab with a shell, a dev server or another agent, read any tab's output, and wait for another agent to finish. They can only type into and close tabs they opened. They can also send you a notification, check usage, and run commands on your paired computers as a tool.
- Added: Mark a tab unread to come back to it later: right-click it, or press ⌥⌘U (Ctrl+Shift+U on Windows). It shows UNREAD until you next go to it, and keeps the mark after agterm restarts.
- Fixed: Pinned tabs stay pinned when agterm restarts.
- Added: agterm for Windows updates itself. It checks once a day and installs when you click. 1.5.1 can't do this, so download agterm-windows.zip one more time.
- Added: On Windows, tabs keep running when agterm quits or updates, and the next launch reconnects to them.
- Added: On Windows, a Chat view (Ctrl+`) for Claude Code, Codex and Grok tabs, with steps, diffs, permission prompts and a message box that lists commands after `/` and files after `@`. It takes dropped files and pasted images, shows the context used and your plan's limits, and has a menu to switch model or effort.
- Added: On Windows, hand a tab's conversation to another agent: "Hand off to…" in the command palette.
- Added: On Windows, split panes, find in scrollback, a command palette (Ctrl+Shift+P), reopening closed tabs, notifications, and a new Settings window.
- Added: On Windows, programs that use the mouse, such as vim, htop and lazygit, get drags, movement and right clicks too. Hold Shift to select text in them.
- Added: On Windows, text you're composing with a Chinese, Japanese or Korean input method shows at the cursor.
- Fixed: On Windows, Chinese, Japanese and Korean text shows instead of empty boxes.
- Fixed: On Windows, slow touchpad scrolling moves the terminal.
- Added: On Windows, a changes panel (Ctrl+Shift+E) with diffs, and lines changed and estimated cost in each tab.
- Added: On Windows, a Usage window (Claude Code and Codex over the last 30 days, by day, model and project) and a Project Memory window. Open them from the command palette.
- Added: On Windows, commit from the changes panel with a drafted message you can edit, push the branch, and open a pull request (needs the GitHub CLI).
- Added: On Windows, worktree tabs (Ctrl+Shift+N): a new branch in its own folder with the agent you pick and, if you like, its first task. Remove them from the command palette.
- Added: On Windows, Ctrl+Shift+K writes a shell command from your description.
- Added: On Windows, Settings → Agents can start each agent without permission prompts. Off by default.
- Added: On Windows, tabs can go down the left side: Settings → Appearance. Each agent there shows its model, its question while it waits for you, its folder and branch, the lines it changed and its cost.
- Added: On Windows, closing a tab asks first when an agent or program is still running in it.
- Added: On Windows, Settings → General can keep the PC awake while agents work.
- Added: On Windows, Cursor Agent gets agterm's MCP server.
- Added: On Windows, the Usage window shows Codex's plan limits.
- Added: On Windows, team sessions, project memory inside WSL tabs, and questions from your other computers to Codex and Grok tabs.
- Added: agterm for Windows can run tasks for your other computers itself: Settings → "Let my other computers run tasks on this PC". It replaces agterm-worker.exe and keeps its pairing.
- Fixed: Commands run on a PC with Windows PowerShell 5.1 no longer print XML (`#< CLIXML`) around errors and progress.
- Added: Agents on a Windows PC can send builds and tests to your Mac or another PC with `agterm-remote`. Paste the other computer's pairing code in Settings → Computers. It works in PowerShell, Command Prompt and WSL tabs. The copy is the git repo without ignored files, so repos outside WSL need Git for Windows.
- Fixed: A message from another agent, or from the Chat view's message box, no longer answers a permission prompt the agent is showing. The sender is told to try again, and your draft stays in the box.
- Fixed: agterm no longer uses a full CPU core while a forked Claude Code conversation is open in a tab. It was reading the original conversation's subagent transcripts again every few seconds.
- Fixed: Long messages between agents no longer arrive split into pieces.
- Fixed: Messages to Codex no longer wait in its box for you to press Return. It happened with long messages, and with ones ending in a `$skill` or `@file`.
- Fixed: A message from another agent no longer sends or erases what you're writing in a Claude Code, Codex or Grok tab. Your draft is put away, the message goes on its own, and the draft comes back with anything you typed meanwhile. If agterm can't put a draft away safely, the message isn't sent and the other agent is told to try again.
- Fixed: Costs in Teams, Usage and tabs cover Claude Opus 5.6, Claude Sonnet 5.6 and GPT-6.3 Astra, and GPT-5.6 Sol is counted at its current price. When prices change, recorded usage is priced again (for older hours sent to Teams before this version, the first time only the last 28 days).
- Fixed: Costs count fast mode, US-only Claude requests, Claude's web searches, and the higher price of very long prompts for models agterm learns about between updates.
- Fixed: Past days in Teams no longer shrink when Claude Code deletes conversations older than 30 days.
- Fixed: Starting OpenCode, or another agent that doesn't report what it's doing, in a tab you then left could notify you that it had finished.
- Fixed: The terminal's automatic answers to a program's questions no longer count as you typing, which could make a tab look busy.
- Changed: agterm for Windows does less in the background while your tabs are quiet, most of all with WSL tabs open.
- Fixed: A shell or connection closing on a cloud machine can no longer end every tab there.
- Fixed: Two messages sent quickly from your phone to a cloud tab both arrive.
- Fixed: An Antigravity tab's cost could miss a call that finished after a later one.
- Fixed: OpenCode tabs say NEEDS YOU, and what for, when OpenCode asks for permission or asks a question.
- Fixed: A model that got its price after a conversation began stayed unpriced in that conversation.
- Fixed: On Windows, Codex costs match the Mac's: forked conversations don't count their parent's requests, and requests reported together aren't billed as one long prompt.
- Fixed: On Windows, a tab's cost includes Claude's workflow agents and counts a request copied into a subagent's conversation once.
- Added: Claude Code, Codex, Grok and Antigravity tell agterm themselves when they're working, finished or waiting for you, so tab status is quicker and no longer guessed from their screens. It works over ssh too.
- Added: A tab that needs you shows the agent's question in the sidebar (on Windows, in the tab) and in the notification.
- Added: Antigravity tabs show the conversation's name, model, tokens, cost and lines changed.
- Fixed: Two Codex tabs in one folder showed the same title, cost and lines changed. A resumed Codex conversation, or one still running after agterm restarted, showed none.
- Added: OpenCode, Kilo Code, Pi, Gemini CLI, Kimi Code and Droid tabs show their model, tokens and estimated cost. A model without a known price shows tokens only.
- Fixed: Lines changed in Claude Code tabs come from the diffs Claude records. They now include files changed by shell commands and lines lost when a file is overwritten, and leave out failed edits and the unchanged lines around an edit.
- Added: On Windows, Antigravity, OpenCode, Kilo Code, Pi, Gemini CLI, Kimi Code and Droid tabs show their model, tokens and estimated cost. Antigravity, OpenCode and Kilo Code inside WSL don't yet.
- Added: Prices for Gemini 4 Carbon, Neon and Hydrogen, Gemini Helium and Gemini 3.5 Flash-Lite.
- Fixed: On Windows, lines changed in Claude Code, Codex and Grok tabs come from what the agent recorded, so another tab's work in the same folder no longer counts.
- Fixed: Two agents without their own line counts in one repository could stop each other's lines changed from updating.
- Fixed: Quitting an agent and starting it again right away kept the old conversation's figures on the tab.
- Fixed: Pressing Esc in an agent that kept working left its tab showing as idle.
- Fixed: A tab could show as working and then finished again just after its agent quit, and a new Grok tab was titled with its program's file name.
- Fixed: agterm reads conversations with many screenshots about ten times faster and in a small fraction of the memory. A very long one could take gigabytes.
- Changed: agterm does less work while agents run: it looks at a tab's screen, Codex's folders and your Teams sign-in only when they may have changed.
- Fixed: Removing a worktree stops if a file you hadn't committed changed again after you confirmed.
- Fixed: Commit no longer includes files with unresolved merge conflicts.
- Fixed: After `/new` in Codex, the tab drops the old conversation's title and cost.
- Fixed: Costs and lines of Codex subagents count for conversations that are more than a month old or run past midnight.
- Added: On Windows, a tab shows the status of an agent running over SSH, when that agent reports it.
- Fixed: Messages from your phone, and the "continue" agterm sends after a lost connection, leave a draft you were writing in place.
- Fixed: Long messages from your phone to a cloud tab are sent instead of waiting in the agent's box.
- Fixed: Other agents can message an Antigravity tab; agterm took its empty box for a draft you were writing.
- Fixed: Codex no longer shows as done when it has only just started, and its tab title no longer repeats the folder.
- Fixed: On Windows, tab titles leave out the agent's spinner symbol.
- Fixed: Moving tabs to or from the cloud no longer hangs at the end when a lot was copied.
- Fixed: A Codex tab waiting for your approval shows what Codex wants to run, and its title no longer flickers.
- Fixed: Messages sent from your phone to a cloud tab while your Mac is offline leave a draft in that tab alone.
- Fixed: Two messages arriving at once are typed one after the other, and a question is noticed while you're scrolled up.
- Changed: On Windows, output in tabs you're not looking at no longer redraws the window, so busy agents in the background use less power.
- Fixed: Antigravity's edits count in the lines changed again, from the diff it records, and show as diffs in the Chat view. Its newer edit tool wasn't recognized.
- Fixed: Two tabs running the same agent in folders with similar names, or started seconds apart, don't show each other's cost.
- Fixed: Antigravity, Grok, OpenCode, Kilo Code, Pi, Kimi and Droid tabs reopen their own conversation. Two tabs with the same agent in one folder used to reopen the same one.
- Fixed: Lines changed in OpenCode, Kilo Code, Pi and Droid tabs come from the edits those agents record, so another tab's work in the same folder no longer counts.
- Added: On Windows, the Chat view shows Antigravity conversations.
- Added: On Windows, folder suggestions while you type `cd`: Tab picks one, the arrow keys move, Esc hides them.
- Fixed: On Windows, PowerShell tabs follow you when you `cd`. The folder, branch, changes panel and new tabs used to stay on the folder the tab started in.
- Fixed: The Pi, Cline and Kimi logos show in light themes.
- Added: On Windows, OpenCode, Kilo Code and Antigravity tabs in WSL show their cost, and Antigravity tabs show the lines it changed.
- Added: agterm Teams counts Grok and Antigravity sessions too: tokens, cost, turns, tools and lines changed. Only conversations in agterm tabs count, from this version on.

## 1.5.1 — 2026-12-20
- Fixed: agterm for Windows showed a WSL tab running Claude Code as Codex when Claude had started Codex in the background. A tab now shows the agent in its terminal's foreground, so other computers see it as Claude and can ask it questions.

## 1.5.0 — 2026-12-20
- Added: Agents on your other computers. Signed in to agterm Teams, agents in this Mac's tabs see the agent tabs on your other Macs and Windows PCs signed in to the same account in consult's list_sessions, marked with the computer's name. They can ask a read-only copy of one a question, which runs on the computer that has the tab, or send it a message. No team is needed. Settings → Teams & Phone → Connect my other machines turns it off.
- Added: agterm for Windows, a first version. Download agterm-windows.zip from this release, unzip it (for example to %LOCALAPPDATA%\Programs\agterm) and run agterm.exe. It has tabs for PowerShell, Command Prompt and each WSL distro, shows which agent runs in each tab and whether it is working, and gives agents consult (with Node.js 22 or later installed), so they reach the other agents on the PC and, signed in to agterm Teams, the ones on your Macs. Not there yet compared with the Mac app: team sessions, split panes, the Chat view, tabs that keep running after you quit, and automatic updates.
- Fixed: Asking a copy of a Claude Code tab that hasn't had a message yet no longer fails with "No conversation found". Such a tab isn't offered for asking until its conversation starts; you can still message it.

## 1.4.3 — 2026-12-18
- Fixed: An idle Codex tab no longer sends a new "Finished" notification minutes after its turn ended. agterm now reads whether Codex is in a turn from Codex's own session file, so a screen redraw no longer looks like work that just finished.

## 1.4.2 — 2026-12-09
- Fixed: ⌘V pastes a copied image or screenshot into a Codex tab. agterm saves the image and pastes its path, the same as dropping it on the tab, so Codex attaches it. Before, Codex got an empty paste and showed nothing.

## 1.4.1 — 2026-12-08
- Changed: Grok tabs show their model as "Grok 4.7 Build Fast" instead of the raw ID "grok-4.7-build-fast".
- Fixed: A Claude Code tab no longer shows "needs you" while it works on a message you sent that starts with a numbered list, such as "1. …" in reply to a question.

## 1.4.0 — 2026-11-25
- Added: Agents can send builds and tests to a Windows PC. Download agterm-worker.exe from Settings → Macs & PCs and open it on the PC, then paste the pairing code it copies into Settings on your Mac. `agterm-remote run --mac <PC> -- "<command>"` copies the repo over and runs the command in PowerShell there, with its output in the tab.
- Added: When you pair a Mac or PC, agents already running in your tabs get a short note saying it's there and how to use it. Before, only agents started afterwards knew.
- Fixed: When agterm reopens a Claude Code tab, the instructions agterm gives Claude no longer show up as text in Claude's prompt box, and Claude gets them as they are now, with the latest project memory, instead of the ones from when the tab first started. Codex, Grok and agl tabs reopened with multi-line options were affected the same way.
- Added: The Chat view works for Antigravity (`agy`) tabs: its replies, thinking, reads, searches, edits with their diffs and commands with their output, as it works.
- Added: The Chat view's message box has controls for the agent's model and effort, its permission mode, slash commands and files. Each one types the agent's own command (`/model`, `/effort`, ⇧⇥), and where an agent's command takes no choice, it opens the agent's own picker.
- Added: A status line under the Chat view's message box shows the model, how full the context window is, tokens, cost, effort and your plan's usage limits.
- Changed: The Chat view reads more like a chat. Your messages are bubbles on the right, replies are in the system font with code still in the terminal font, and each finished turn folds its steps into one line ("Worked 1m 12s · read 3 · edited 2 · ran 4") that opens to show them, followed by the files the turn changed, each opening to its diff. The turn the agent is working on keeps every step in view.
- Changed: While an agent works, the Chat view's send button turns into a stop button, which interrupts it like Esc.
- Fixed: In the Chat view, an approval whose question had scrolled out of view showed an empty card. It now shows its answers.
- Changed: Settings → Macs is now Settings → Macs & PCs, and `agterm-remote list` shows whether each one is a Mac or a PC, and which PowerShell a PC has.

## 1.3.4 — 2026-11-17
- Fixed: Grok tabs that were already running when agterm restarted or updated show their model, tokens, cost and lines changed, and their conversation in the Chat view. Before, those stayed empty until you started Grok again.

## 1.3.3 — 2026-11-17
- Added: Grok tabs show their model, tokens, estimated cost and lines changed, like Claude Code and Codex tabs. They fill in when Grok's first turn ends.

## 1.3.2 — 2026-11-16
- Fixed: agterm Remote shows every answer to a Claude question that has a description under each answer, such as a multi-select question. Before, it showed only the first one.

## 1.3.1 — 2026-11-12
- Fixed: agterm uses much less memory while it reads your Claude Code and Codex transcripts for Usage. Before, the first read after an update could briefly take over 10 GB and leave the app holding gigabytes afterwards.

## 1.3.0 — 2026-11-12
- Fixed: Project memory works in repos agmux doesn't know. Before, every save and session handoff failed there, so agents never kept anything.
- Changed: Agents see what's saved for the repo, and the latest session handoffs, as soon as they start, and are told more clearly when to save something and when to write a handoff.
- Changed: For repos agmux doesn't know, the memory's Markdown copies stay in agterm's own folder instead of an `.agmux` folder in the repo.
- Fixed: Settings panes taller than the screen scroll instead of running off the bottom.
- Added: Shell → Reopen Closed Tab (⇧⌘T) brings back the tab you closed last, with its history, and resumes the Claude Code, Codex or other agent conversation it was running.
- Changed: If you had set the new-agent-tab shortcut to ⇧⌘T, it goes back to ⌥⌘T, since ⇧⌘T now reopens closed tabs. You can record another one in Settings → Agents.
- Added: Shell → Recently Closed lists the last 10 tabs you closed, by agent and folder, to bring back any of them.
- Added: Window → Project Memory shows what agents saved for the repo of the tab you're in, and their latest session handoffs.
- Fixed: The Usage window opens with its numbers in a second or two instead of reading every transcript from the last 30 days again; agterm reads them in the background after launch and keeps what it read between launches.
- Fixed: While the Usage window reads transcripts for the first time, it says so instead of showing $0.00 and empty lists.
- Fixed: An account signed in both in your own config and as an agterm account shows once under Usage → Limits, not twice.
- Changed: The Usage chart shows its busiest day, the daily average and the date range.
- Fixed: The tab sidebar no longer shows a scroll bar when macOS is set to always show them.

## 1.2.13 — 2026-11-12
- Added: With Perch installed, every agent agterm starts can use the Perch browser, where you're signed in to your sites. Each agent works in its own Perch tab group, named after the agent and the folder, and its tabs close when it quits. Perch still asks you before anything is sent, posted, bought or deleted.
- Added: A tab whose agent has Perch tabs open shows a globe with the number of tabs, in the tab bar and the sidebar. Click it to bring those tabs forward in Perch.
- Added: Right-click a tab to show or close its agent's Perch tabs.
- Added: The `perch` command works in every tab, in that tab's own Perch tab group.
- Added: Web links you click in a terminal open in Perch when it is installed.
- Added: Settings → Agents → Perch turns the browser for agents and opening links in Perch on or off.

## 1.2.12 — 2026-11-11
- Fixed: A Codex tab is named after its conversation (Codex's thread name, or your first prompt) instead of its folder.
- Fixed: GPT model names read "GPT-5.1 Codex Max" instead of "gpt-5.1-codex-max".

## 1.2.11 — 2026-11-09
- Fixed: A Codex tab's tokens, cost and changed lines in the sidebar and the Chat view's title strip now include its subagents and auto-review threads.
- Fixed: When Codex starts a subagent, the tab's Chat view and totals stay on the tab's own session instead of switching to the subagent's.
- Fixed: Teams counts a Codex subagent's usage as part of the session that started it, on that session's login, not as another session.

## 1.2.10 — 2026-11-09
- Fixed: Claude Fable 5.2 turns now have a cost in the sidebar, the Chat view, Usage and Teams. Before, they showed tokens only.
- Added: agterm downloads model prices daily, so a new model's cost shows without waiting for an agterm update.
- Fixed: When a Claude Code or Codex login runs out of usage, the tab moves to your next login within a few seconds, instead of sitting at the limit message for about 20 seconds first.

## 1.2.9 — 2026-11-09
- Fixed: A Claude Code tab's tokens, cost and changed lines in the sidebar and the Chat view's title strip now include its subagents and workflows.
- Fixed: Usage counts the agents a Claude Code workflow runs, and Teams counts Claude Code subagents and workflows. Neither counts them as extra sessions.

## 1.2.8 — 2026-11-09
- Fixed: In the Chat view, the title strip's context window, tokens, cost and changed lines no longer all disappear when they don't fit. The tokens and cost go first, then the changed lines; the context window stays.
- Added: The Chat view's title strip shows the tab's name after the agent's.

## 1.2.7 — 2026-11-09
- Added: In the Chat view, the title strip shows how full the agent's context window is (`184k / 1M`), for Claude Code, Codex and Grok.
- Added: The Chat view shows files an agent wrote or edited through its shell as diffs, like its other edits: `cat > file <<'EOF'` writes, and Python scripts that replace text in a file.
- Changed: The Chat view folds finished commands that ran one after another into one line (`Ran 3 shell commands`). Click it to see the commands, and a command to see its output. Running and failed commands still show in full.
- Fixed: The Chat view stops following new messages when you scroll away with the scroller or the keyboard, not only the wheel, and stays at the end when the text finishes laying out or the view gets shorter. Opening a row at the end keeps that row in place.

## 1.2.6 — 2026-11-08
- Fixed: agterm Remote's Chat view no longer leaves blank gaps between tool rows and before replies.
- Fixed: The Chat view no longer leaves a band of empty space between the last message and the status line above the message box.
- Fixed: An open Chat view no longer keeps scrolling itself to the end in the background, which used CPU while nothing changed.

## 1.2.5 — 2026-11-08
- Fixed: agterm Remote's Chat view no longer runs paragraphs together, or shows `**` around bold text, when a reply has a stray backtick (such as the one in the ⌃ backtick shortcut). Each paragraph and list item now keeps its own formatting.

## 1.2.4 — 2026-11-08
- Added: When the tabs kept from before an update still run in a session helper the update replaced, agterm says at launch that they've lost Full Disk Access (agents there get "Operation not permitted" in Documents) and offers Quit and End Sessions. Helpers started by 1.2.1 or later aren't affected.
- Added: Typing `/` in the Chat view's message box lists the agent's commands with what each does, and narrows the list as you type, as Claude Code, Codex, Grok and agl do in the terminal. The list includes your skills, custom commands, Codex prompts and Claude Code plugin commands for the tab's folder. ↑↓ move, ⇥ fills the name in, ⏎ runs it and Esc closes the list.
- Added: Typing `@` in the Chat view's message box lists the files and folders in the tab's folder, for Claude Code, Codex and Grok. Keep typing to narrow the list; ⇥ or ⏎ fills the path in.
- Added: Paste or drop an image into the Chat view's message box to send it to Claude Code, Codex or Grok. It shows as `[Image #1]` until you send.
- Added: ↑ in the Chat view's empty message box brings back messages you sent earlier, and ↓ goes forward again.
- Fixed: When an agent shows a picker or a question in the Chat view (`/model`, `/resume`), you can answer it there: ↑↓←→, ⏎ and ⇥ from the empty message box go to the agent. Before, you had to switch to the terminal.

## 1.2.3 — 2026-11-08
- Changed: agl looks cleaner. A new conversation opens with a short welcome showing the model, where it runs and the folder. Tool calls read as Read, Edit (with the lines changed), Write and Run (with the first lines of output). A spinner line shows what's running and for how long, and the footer shows how much of the model's context is used. Typing `/` lists every command with what it does.
- Fixed: Closing an agl tab, or switching models in agl, unloads the model agl made Ollama or LM Studio load, so it stops using memory. Models you loaded yourself, or that another agl tab is using, stay loaded. agl's own model server also stops when its tab closes, even if agl is killed.

## 1.2.2 — 2026-11-08
- Added: The Chat view shows subagents and Claude Code workflows as rows of their own: what each was asked to do, its kind of agent or workflow name, and whether it's still running. Background agents and workflows stay running until they finish, then show how long they took; click the row to read what they came back with. Works for Claude Code's agents and workflows, Codex's spawned agents and Grok's subagents, and agterm Remote shows background ones as running too.
- Added: agterm now comes with agl, the coding agent for local models. Type `agl` in any tab, or pick it in Shell → New Tab With Agent; it uses models from Ollama, LM Studio or its own library (`agl models`).
- Fixed: The Usage window opens in seconds instead of a minute or more on a Mac with a lot of Claude Code history. It now reads transcripts on every core and skips the tool output lines, which never hold token counts.
- Fixed: The buttons at the top right (worktrees, hand off, commit, usage, changes, session timeline) and the tab bar's buttons show their tooltips when you hover over them.

## 1.2.1 — 2026-11-08
- Fixed: Tabs kept running across an update or reinstall no longer lose Full Disk Access and agterm's other privacy permissions. The sessions helper now runs from its own copy of agterm, which updates don't replace. Tabs started before this version still need agterm → Quit and End Sessions once.

## 1.2.0 — 2026-11-08
- Added: The first launch after updating to 1.2 opens a welcome window: what's new since 1.1.7 by group, with switches for keeping the Mac awake while agents run, letting agents coordinate, and anonymous usage counts, a Set Up… button for your other Macs, and each feature's shortcut. Reopen it any time from agterm → Welcome to agterm 1.2….
- Added: Run agents' heavy commands on another Mac. On the Mac that should do the work, turn on Settings → Macs → "Let my other Macs run tasks on this Mac" and copy its pairing code; paste it in Settings → Macs on your main Mac. Agents in agterm tabs are then told to run builds, test suites and other heavy commands there with `agterm-remote run -- <command>`: it copies the project over (git-ignored files such as node_modules and .env stay put), runs the command there, shows its output in the tab as it runs and exits with its status. Add `--back` to copy the results back. Ctrl-C stops it on the other Mac too. The connection is encrypted with a key from the pairing code, and the other Mac keeps accepting tasks after agterm quits there.
- Added: agl, the local-model coding agent, is a known agent. Start it from Shell → New Tab With Agent, read its conversation in the Chat view and on agterm Remote, and a tab running agl comes back with its conversation after a restart.

## 1.1.8 — 2026-11-08
- Added: Pin tabs. Right-click a tab and choose Pin Tab: it moves to the top of the sidebar (or the start of the tab bar), shows a pin, and stays above the other tabs when you drag or open new ones, including after a relaunch. Unpin Tab puts it back below the pinned ones.
- Added: Claude Code and Codex agents started in agterm are told that the consult tools let them see every other agent running in agterm on this Mac, ask one about its work and leave it a message, and are encouraged to check before editing, committing or switching branches in a repo another agent is using. A Codex config that sets its own `developer_instructions` is left alone.
- Added: Chat view for Claude Code, Codex and Grok tabs. Press ⌃` (View → Chat), or click Chat in the strip above the tab, to read the conversation as a transcript: replies with formatting, folded file reads, edits as diffs, commands with their results and errors. Type in the box at the bottom to message the agent; Esc interrupts it. Approval prompts show as buttons; menus Chat can't read show the bottom of the screen, and ⌃` takes you back to the terminal. The agent keeps running in its terminal either way, and each pane of a split keeps its own view.
- Changed: agterm Remote reads Claude Code and Codex transcripts only as far as they grew since the last read.
- Changed: agterm uses much less memory with many agents running. Teams usage sync and tab titles read only what was added to each transcript instead of whole files, and agterm Remote forgets a conversation once you close it on your phone.
- Changed: Git status for busy tabs that aren't on screen is checked every 15 seconds instead of every 3, so agterm starts far fewer git processes. Tabs you can see still update every 3 seconds.
- Added: agterm sends anonymous usage counts so we can see how many people use it and which features matter: a random ID made on your Mac, agterm's and macOS's versions, the processor type, which agents start in your tabs, and how often you split a tab, open the command bar, open a cloud tab, pair a phone or install an update. Never files, folders, commands, what you type, repository names or account details. Turn it off in Settings → General → Privacy.
- Added: Window → Team Dashboard shows your agterm Teams team without agmux: tokens, estimated cost, active time and sessions over 7 to 90 days, daily usage, the monthly budget, providers and models, every member's usage and spend, and projects. Click a member to see their numbers and which Claude or Codex login did the work. Employees see their own numbers. It loads when you open it or press Refresh, and shows the last numbers it got while you're offline. Settings → Teams & Phone has a Team Dashboard… button too.
- Added: Team owners, and managers for the logins they added, can rename, pause and remove the team's shared Codex and Grok logins in the Team Dashboard.
- Added: Session Timeline (View → Session Timeline, ⇧⌘L, or the list button at the top right). It lists every prompt you sent in the tab with Claude Code, Codex or Grok, newest first, with whether it's running, done, failed or cancelled and how long ago. Click one to scroll the terminal to where that turn starts; it flashes briefly. In a plain shell tab it lists the commands you ran.
- Added: Install agterm with Homebrew: `brew install --cask neel-xanom/agmux/agterm`.
- Added: View → Command Palette (⇧⌘P). Type a few letters of any menu command or open tab, then press Return to run it or switch to that tab. Each command shows its menu and shortcut.
- Added: Keep Mac Awake While Agents Run, in the agterm menu and Settings → Agents. While an agent tab is working, your Mac doesn't sleep on its own; it sleeps normally again once no agent is working. Turn on "Also when the lid is closed" to keep it awake with the lid shut too. That asks for an administrator's password once, to install a small helper, and agterm shows a notification when it's keeping the Mac awake on battery.
- Changed: agterm runs its own project memory and consult servers for every agent, even with agmux installed, so you can uninstall agmux without losing memory. Repos agmux knows keep reading and writing agmux's memory where it is; nothing is copied or moved.
- Added: OpenCode, Kilo Code, Cursor Agent and Amp started in agterm get project memory and consult too, for that run only, without changes to their settings files. OpenCode, Kilo Code and Cursor Agent are also told how to use the memory.
- Changed: Git repos agmux doesn't know get their own memory even when agmux is installed.
- Added: Shell → Search Conversations… (⇧⌘F) finds past Claude Code, Codex and Grok conversations by what you or the agent wrote in them, across every login agterm manages. Each result shows the agent, the conversation's title, its folder, when it last ran and the text around the match. Pick one with the arrow keys and press Return to reopen it in a new tab in its folder.
- Changed: agmux Teams is now agterm Teams, at teams.agterm.dev. You stay signed in, your team, usage history and shared logins are unchanged, and agmux keeps working with the same team. Links to teams.agmux.dev open the new address.
- Added: Buttons at the top right of the window, each explained in its tooltip: show changes, commit, worktrees, hand off, usage, and the branch's pull request once there is one.
- Added: Show Changes (⇧⌘E) opens a panel beside the terminal with every changed file and its diff. Pick Agent (what the agent in the tab changed since it started), Uncommitted, or Branch (everything since the branch left main). It updates as the agent edits and reads nothing while it's closed. Drag its edge to resize it.
- Added: Commit (⌥⌘C) drafts a commit message with the same fast model as ⌘K, then commits, commits and pushes, or commits, pushes and opens a pull request with a written title and description, in one step. On main, opening a pull request first moves your work to a new branch and leaves main as it was. Pull requests need the GitHub CLI (gh).
- Added: New Worktree Tab (⇧⌘N) starts an agent on a new branch in a folder of its own under ~/.agterm/worktrees, with your .env files copied in and an optional first task. A repo can add .agterm/worktree-setup.sh to install dependencies first. Remove This Worktree asks before deleting anything and says what would be lost.
- Added: Hand Off continues an agent's conversation in Claude Code, Codex, Grok or Gemini CLI, in a new tab beside it.
- Added: Usage (⇧⌘U) shows tokens and estimated cost by day, model and project for Claude Code and Codex on this Mac, and how much of each login's limits is left.

## 1.1.7 — 2026-11-08
- Fixed: Starting claude in a folder that was deleted or that macOS blocks agterm from reading no longer hangs and uses up tens of gigabytes of memory; claude starts normally.
- Changed: agterm uses far less CPU while Claude Code and Codex run. It reads only the new part of each session's transcript, not the whole file every few seconds, checks git only in folders where something happened, and agterm Remote loads a conversation only while you have it open on your phone.

## 1.1.6 — 2026-11-07
- Changed: Split Right (⌘D) and Split Down (⇧⌘D) open an empty pane that lists your other tabs. Pick one, or click a tab in the tab bar or sidebar, to show it there, or choose New Shell. Every tab in a split keeps its own place in the tabs and is highlighted while the split is on screen; the one you're typing in has the accent bar.
- Added: Right-click a tab that isn't on screen and choose Show to the Right or Show Below to put it beside the current tab. Shell → Unsplit, or Unsplit on a split tab's menu, puts every pane back in a tab of its own; Move to Own Tab does it for one. Nothing closes.
- Changed: ⌘W closes the tab you're typing in, including one in a split; Close Pane and ⇧⌘W are gone.
- Added: The sidebar and the title above the terminal show each agent's logo.
- Changed: With more tabs than fit, sidebar tabs drop the spend and run time line, then the agent line, so more fit on screen.
- Changed: The sidebar is the terminal's color and its first tab sits right under the window buttons.
- Fixed: In a see-through window, a strip between the sidebar and the terminal showed what was behind the window.
- Fixed: An agent's run time counts from when it started, not from when agterm last opened.
- Fixed: Tabs in your home folder show ~ in the sidebar.

## 1.1.5 — 2026-11-07
- Added: Split a tab into panes, as in Warp. Shell → Split Right (⌘D) or Split Down (⇧⌘D) opens a new shell beside or below the one you're typing in, in the same folder. Drag the line between panes to resize them, and move between panes with ⌘[ and ⌘] or ⌥⌘ and the arrow keys. Panes you aren't typing in are dimmed. ⌘W closes the pane you're in and ⇧⌘W closes the whole tab. Your panes and their sizes come back the next time you open agterm.
- Added: View → Tabs on the Left (⌃⌘S) moves your tabs to a sidebar with more room for each one. A Claude Code or Codex tab shows its model (such as Opus 4.5), what it has spent so far in dollars and tokens, and how long it has been running, next to its status, folder and lines changed. A tab split into panes shows how many it has, and its dot shows whichever pane most needs you.

## 1.1.4 — 2026-11-06
- Added: When Claude Code stops because it couldn't reach Anthropic (no internet, Wi-Fi changing, the Mac sleeping mid-response), agterm types "Continue where you left off." as soon as the connection is back, unless you've typed in the tab since. Turn it off in Settings → Agents.
- Added: Click in the command you're typing at a zsh prompt to move the cursor there, instead of using the arrow keys.
- Fixed: cd suggestions find folders four levels inside your home folder, such as ~/Downloads/InFocus/Show Resources/InFocus 2026 Package. They used to stop at three.

## 1.1.3 — 2026-11-06
- Added: agmux Teams can split your usage by login. agterm now notes which Claude Code or Codex login each session runs on, including after an automatic account switch, and sends that with the hourly totals, so the Teams dashboard shows how many tokens went through each login. Logins appear as an opaque ID; a Claude login's email is sent only when your team's owner turns on Shared Claude accounts. Sessions started before this update stay unsplit.

## 1.1.2 — 2026-11-06
- Fixed: Teams cost estimates price Claude Haiku 5.5, including its higher rate for prompts over 100,000 tokens, which were left out before. Claude Sonnet 5.5 cache reads are counted at $0.10 per million tokens, not $0.20.

## 1.1.1 — 2026-11-04
- Added: Agents in agterm tabs coordinate with each other. consult tells every Claude Code, Codex and Grok agent how: a board per repo where they claim what they take on (a migration number, a file, a branch), ask everyone ("is anyone changing auth.ts?"), reply, and record decisions, and direct messages to one agent. They check the board when they start, before taking anything shared, and before finishing; claims expire after 4 hours unless renewed. With team sessions on, the board and the agents are shared with your teammates' agents; otherwise it covers the agents on this Mac.
- Added: A teammate's agent can ask a Codex or Grok tab a question, as well as a Claude Code one. The read-only copy that answers has no tools, so it answers from the conversation alone.
- Changed: Settings → Teams & Phone → Team Sessions is now "Let my agents coordinate with my team's agents".
- Fixed: consult's list_sessions and send_message work in agterm tabs without agmux running. They list this Mac's agent tabs and type the message into the agent, marked as coming from another agent.

## 1.1.0 — 2026-11-04
- Added: Team sessions. In Settings → Teams & Phone, members of an agmux team can share their agent tabs with teammates who also turn it on. Their agents then see your tabs' titles, folders, branches and status, and can ask a read-only copy of a Claude Code tab a question; the copy runs on your Mac and reads only that tab's conversation and the files in its folder. If you also allow messages, a teammate's agent can type a short note into your agent, marked as coming from them. Your agents get the same tools: list_team_sessions, ask_team_session and message_team_session in consult.
- Added: In Settings → Accounts, Use for New Sessions in an account's ⋯ menu makes new Claude Code, Codex or Grok sessions start on that account instead of your own login. Tabs already running stay where they are, and automatic switching still moves off it when it runs out.
- Added: Beta updates. Paste a beta key in Settings → General → Updates and agterm installs beta builds as well as stable releases, whichever is newer. Leave Beta goes back to stable releases.
- Fixed: An agent asking a copy of another Claude Code session with consult gets an answer when that session was started without permission prompts. It used to get an error.
- Fixed: A Grok tab that finishes while you're in another tab shows done instead of needs you. It shows needs you when Grok is waiting for your answer.
- Fixed: A Grok tab keeps showing working while Grok runs a long command or waits on a subagent, including right after agterm reopens. Before, it could look finished while Grok was still going.
- Fixed: A Grok tab no longer flips back to working after Grok finishes, such as when Grok names the conversation a few seconds later or while you type your next message. Its title also drops the trailing "- grok".
- Fixed: Opening agterm from inside one of its tabs no longer stops Claude from saving conversations, and tab status no longer flips between working and done afterwards.
- Fixed: Dropping a dragged tab leaves it where you dropped it, instead of the tabs appearing to swap a second time.
- Fixed: While you drag a tab, the tabs it passes over no longer light up as if the mouse were over them.

## 1.1.0-beta.9 — 2026-11-04
- Fixed: A Claude Code or Codex tab moved to the cloud opens its agent there again. The cloud machine didn't have them installed, so the tab was left at a shell prompt.
- Changed: A tab moved to the cloud shows its agent right away, and installs the project's dependencies in the background (logs in ~/.agterm/setup on the cloud machine). An agent stopped mid-turn is told the install may still be running.
- Changed: The cloud machine has Node 24 instead of Node 18, which many current packages no longer install on, and the 1Password CLI (op).
- Added: Settings → Cloud → 1Password takes a 1Password service account token and saves it only on your cloud machine, so agents in cloud tabs can use op.
- Added: Team sessions. In Settings → Teams & Phone, members of an agmux team can share their agent tabs with teammates who also turn it on. Their agents then see your tabs' titles, folders, branches and status, and can ask a read-only copy of a Claude Code tab a question; the copy runs on your Mac and reads only that tab's conversation and the files in its folder. If you also allow messages, a teammate's agent can type a short note into your agent, marked as coming from them. Your agents get the same tools: list_team_sessions, ask_team_session and message_team_session in consult.
- Fixed: An agent asking a copy of another Claude Code session with consult gets an answer when that session was started without permission prompts. It used to get an error.

## 1.1.0-beta.8 — 2026-10-31
- Fixed: A Grok tab that finishes while you're in another tab shows done instead of needs you. It shows needs you when Grok is waiting for your answer.
- Fixed: A Grok tab keeps showing working while Grok runs a long command or waits on a subagent, including right after agterm reopens. Before, it could look finished while Grok was still going.

## 1.1.0-beta.7 — 2026-10-31
- Added: agterm Remote keeps working while your Mac is off. Tabs you moved to the cloud stay on your phone with the same pairing: you can watch them, read the agent's conversation, type, answer its prompts, and get notified when it finishes or needs you. Once your Mac is back, it takes the phone over again. New tabs still open only from the Mac. This needs the phone remote turned on in Settings.
- Added: In Settings → Accounts, Use for New Sessions in an account's ⋯ menu makes new Claude Code, Codex or Grok sessions start on that account instead of your own login. Tabs already running stay where they are, and automatic switching still moves off it when it runs out.

## 1.1.0-beta.6 — 2026-10-30
- Added: A tab moved to the cloud installs its project's dependencies there before the agent continues (npm, pnpm, yarn, bun, or pip with requirements.txt), and skips that on later moves until the lockfile changes. A repo can give its own steps in .agterm/cloud-setup.sh.
- Added: Moving more than 1 GB to the cloud asks first, with how long the copy will take, before any agent stops.
- Changed: If a repo changes on this Mac while its tab is in the cloud, Bring Back keeps this Mac's files and saves the cloud's changes as a patch in the repo's .git folder, with a notification saying where, instead of mixing the two.

## 1.1.0-beta.5 — 2026-10-30
- Changed: Move to Cloud copies only what git keeps track of, plus new files git doesn't ignore. Build output, caches and anything else your .gitignore lists stay on this Mac, so a repo with gigabytes of build files moves in seconds. Ignored .env files stay here too, and Bring Back leaves the cloud's own build files behind.

## 1.1.0-beta.4 — 2026-10-30
- Fixed: Installing an update while agents are working no longer asks whether to move them to the cloud; they keep running through the relaunch.

## 1.1.0-beta.3 — 2026-10-30
- Added: A tab moving to or from the cloud says so on the tab, with a bar showing how much of its folder has been copied.
- Changed: Move to Cloud copies much faster, and leaves out build caches (.next, .turbo, .nuxt, .svelte-kit, __pycache__) as well as node_modules.
- Fixed: Moving a tab no longer stops partway through when the copy finishes reading its input.
- Fixed: In Settings → Cloud, the hours limit field no longer has a squeezed "hours" label beside it.

## 1.1.0-beta.2 — 2026-10-30
- Added: Right-click a tab and choose Move to Cloud to move just that tab, or Bring Back from Cloud to bring it home. Tabs in the cloud show a cloud next to their folder.
- Fixed: Opening agterm from inside one of its tabs no longer stops Claude from saving conversations, and tab status no longer flips between working and done afterwards.

## 1.1.0-beta.1 — 2026-10-30
- Added: agterm Cloud (beta). The cloud button beside + moves every tab to a cloud machine, so agents keep working while this Mac is off, and brings them back when you return. Set it up in Settings → Cloud ($12 a month for 100 hours).
- Added: Beta updates. Paste a beta key in Settings → General → Updates and agterm installs beta builds as well as stable releases, whichever is newer. Leave Beta goes back to stable releases.
- Fixed: A Grok tab no longer flips back to working after Grok finishes, such as when Grok names the conversation a few seconds later or while you type your next message. Its title also drops the trailing "- grok".
- Fixed: Dropping a dragged tab leaves it where you dropped it, instead of the tabs appearing to swap a second time.
- Fixed: While you drag a tab, the tabs it passes over no longer light up as if the mouse were over them.

## 1.0.9 — 2026-10-30
- Fixed: Grok tabs show only the conversation's topic, without Grok's status ("- Thinking -", "- Waiting for response... -") in front of it.

## 1.0.8 — 2026-10-29
- Added: Right-click a tab (or Control-click it) to rename it, open a new tab in its folder, copy the folder's path, show the folder in Finder, or close the tab. Shell → Rename Tab… renames the current tab.
- Added: A renamed tab keeps its name after agterm quits and reopens. Clear the name to go back to the program's own title.

## 1.0.7 — 2026-10-26
- Fixed: Force quitting a browser or other app that an agent opened from a tab no longer ends every tab's shell. Force quitting agterm itself leaves them running too. Tabs already open keep the old behavior until you choose agterm → Quit and End Sessions.

## 1.0.6 — 2026-10-26
- Fixed: A tab shows "needs you" when Claude Code asks you a question with choices (such as a list of questions to answer), instead of "done" or no status.
- Fixed: The tab bar stays visible when the window is in full screen.

## 1.0.5 — 2026-10-26
- Added: agmux Teams cost estimates price GPT-6.1 Terra at OpenAI's list rates.

## 1.0.4 — 2026-10-26
- Fixed: Text stays readable in light themes such as Paper when a program colors it for a dark background. Claude Code's default theme wrote white and pale gray text that was hard to see.
- Added: Programs that follow the terminal's light or dark mode, like Claude Code with its theme set to Auto (`/theme`), switch along with agterm's theme.
- Added: Grok accounts in Settings → Accounts, with their weekly usage and automatic switching. While Grok runs, agterm checks its usage every minute; when the account runs out, the same conversation continues on the account with the most left.
- Added: Grok logins shared in agmux Teams are borrowed once all of yours are out, like Codex ones.
- Added: Team owners and managers can add Codex and Grok accounts to their agmux Teams pool from Settings → Accounts → Add Team Account….

## 1.0.3 — 2026-10-26
- Changed: ⌘K sends the model the tab's last 150 lines, scrollback included, so requests like "fix that error" or "run that again" work on commands that have scrolled off the screen.
- Fixed: The cd folder list also shows up for names of several words, like `cd show resources` for a folder named Show Resources.

## 1.0.2 — 2026-10-26
- Added: Tabs keep running when agterm quits (⌘Q), updates or crashes, and come back live next time. Closing the window ends its tabs, and agterm → Quit and End Sessions ends them all and quits. Tabs stay running through updates from this version on; this update still restarts them.
- Added: After an update, a new tab shows what changed since your last version; agterm → What's New… shows every release.
- Added: The New Agent Tab shortcut can be changed in Settings → Agents.
- Fixed: The Settings toolbar now fits all seven panes.
- Fixed: Picking a theme such as Paper applies right away.
- Fixed: The cd folder list shows Tab to pick and takes clicks.
- Fixed: ⌘K opens under the line you're typing on and no longer shrinks the window.
- Fixed: Tabs restored after a quit keep their emoji and the spacing of text drawn with gaps.

## 1.0.1 — 2026-10-25
- Added: Memory and consult work without agmux installed.

## 1.0.0 — 2026-10-25
- Added: agterm Remote, an iPhone app made for agterm.
- Added: Folder suggestions while you type cd.
- Fixed: Claude tabs get their name from the transcript when the session started with a slash command.
- Changed: Faster bulk output, and one notification when a command with pauses finishes.

## 0.6.0 — 2026-10-25
- Added: Borrow Codex logins from agmux Teams when yours are out.
- Added: Codex and other agent CLIs are restored on relaunch.
- Fixed: Tabs drag without moving the window.

## 0.5.0 — 2026-10-25
- Added: Automatic account switching for Claude Code and Codex.
- Added: Status shows when Claude is busy.

## 0.4.0 — 2026-10-25
- Added: Settings panes, agent quick launch, permission bypass, and a ⌘K command bar.
- Added: Quick launch for 20 agent CLIs.
- Added: On-screen permission prompts.
