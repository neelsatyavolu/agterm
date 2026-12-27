#if DEBUG
import AgTermCore
import AppKit

extension SelfTest {
    /// Chat view: `AGTERM_CHAT_CHECK=1 AGTERM_SELFTEST=<dir>`. Opens six tabs as Claude Code,
    /// Codex, Grok, agl, Antigravity and Pi chats fed from fixture transcripts written to
    /// `<dir>/chat-fixtures`, takes `chat-<agent>-ink.png` and `-paper.png`, then checks finished
    /// turns folding (and opening), a live turn, streaming appends, a half-written last line,
    /// Antigravity steps arriving and finishing, the approval card, the composer typing into the
    /// terminal, its model and effort menu and send button, ⌃` and back, split panes each with
    /// their own view, the composer's `/` and `@` menus and image paste, and a 12,000-row
    /// transcript opening in time.
    static func chatCheck(_ controller: MainWindowController, outDir: String) {
        guard let window = controller.window else { exit(1) }
        let wasLeft = controller.tabsOnLeft
        let theme = Preferences.shared.appearance.themeID
        UserDefaults.standard.set(true, forKey: MainWindowController.tabsOnLeftKey)
        controller.applyTabPlacement()
        window.setContentSize(NSSize(width: 1180, height: 780))
        for _ in chatAgents.dropFirst() { controller.newTab() }
        controller.showWindow(nil)
        // The first shots are named "ink": start in Ink whatever the saved theme is.
        Preferences.shared.update { $0.themeID = "ink" }
        let dir = (outDir as NSString).appendingPathComponent("chat-fixtures")
        try? FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
        let files = ChatFixtures.write(to: dir)
        var failed = false
        func report(_ name: String, _ ok: Bool, _ detail: String = "") {
            print("selftest: chat: \(name):", ok ? "ok" : "FAIL", detail)
            if !ok { failed = true }
        }
        func finish() {
            Preferences.shared.update { $0.themeID = theme }
            UserDefaults.standard.set(wasLeft, forKey: MainWindowController.tabsOnLeftKey)
            after(0.5) { exit(failed ? 1 : 0) }
        }

        after(1.0) {
            let agents = Self.chatAgents
            for (index, agent) in agents.enumerated() {
                let session = controller.sessions[index]
                controller.focus(session.tabID)
                controller.setChat(true, for: session, fixture: .init(agent: agent, cwd: dir, fixed: files[agent]))
            }
            after(1.5) {
                for (index, agent) in agents.enumerated() {
                    let session = controller.sessions[index]
                    guard let chat = controller.chats[session.tabID] else { report("\(agent) chat open", false); continue }
                    let kinds = Set(flat(chat.transcript.rows).map(\.kindName))
                    report("\(agent) rows", kinds.isSuperset(of: ChatFixtures.expectedKinds[agent]!),
                           flat(chat.transcript.rows).map(\.kindName).joined(separator: ","))
                    report("\(agent) finished turns fold", chat.transcript.rows.contains { $0.kindName == "worked" },
                           chat.transcript.rows.map(\.kindName).joined(separator: ","))
                }
                let claude = controller.sessions[0]
                controller.focus(claude.tabID)
                report("terminal hidden under chat", claude.view.isHidden && controller.chats[claude.tabID]?.isHidden == false)
                report("composer has focus", window.firstResponder === controller.chats[claude.tabID]?.responder)
                report("title strip shows Chat control", controller.titleStrip.chatMode == true && controller.titleStrip.chatInfo != nil
                       && controller.titleStrip.logo != nil)
                let info = controller.chats[claude.tabID]?.composer.info
                report("status line shows the context window", info?.context?.text == "184k / 1M", info?.context?.text ?? "none")
                report("status line shows the model", info?.model == "Opus 5.5", info?.model ?? "none")
                if let transcript = controller.chats[claude.tabID]?.transcript {
                    let scrolls = transcript.scrolls
                    after(1.0) {
                        report("idle transcript doesn't keep scrolling", transcript.scrolls - scrolls < 3, "\(transcript.scrolls - scrolls) in 1s")
                        let space = transcript.spaceBelowText
                        report("no blank space under the last row", space >= 0 && space <= 12, "\(space)pt")
                    }
                }
                snapshots(controller, window, outDir, "ink") {
                    Preferences.shared.update { $0.themeID = "paper" }
                    after(0.6) {
                        snapshots(controller, window, outDir, "paper") {
                            Preferences.shared.update { $0.themeID = "ink" }
                            liveChecks(controller, window, outDir, files, report: report, done: finish)
                        }
                    }
                }
            }
        }
    }

    static let chatAgents: [TimelineFeed.Agent] = [.claude, .codex, .grok, .agl, .agy, .pi]

    /// Rows with every finished turn's steps in line, for checks about what a transcript holds.
    static func flat(_ rows: [ChatRow]) -> [ChatRow] {
        rows.flatMap { row -> [ChatRow] in
            if case .worked(_, let steps, _) = row { return flat(steps) }
            return [row]
        }
    }

    private static func snapshots(_ controller: MainWindowController, _ window: NSWindow, _ outDir: String, _ theme: String,
                                  done: @escaping () -> Void) {
        let names = chatAgents.map(\.rawValue)
        func shoot(_ index: Int) {
            guard index < names.count else { return done() }
            controller.focus(controller.sessions[index].tabID)
            after(0.4) {
                snapshot(window, "\(outDir)/chat-\(names[index])-\(theme).png")
                shoot(index + 1)
            }
        }
        shoot(0)
    }

    private static func liveChecks(_ controller: MainWindowController, _ window: NSWindow, _ outDir: String,
                                   _ files: [TimelineFeed.Agent: URL], report: @escaping (String, Bool, String) -> Void,
                                   done: @escaping () -> Void) {
        let claude = controller.sessions[0]
        controller.focus(claude.tabID)
        guard let chat = controller.chats[claude.tabID], let file = files[.claude] else { return done() }
        // Replies stream in while the agent works, when its turn is still open.
        chat.liveOverride = true
        after(1.0) { streamChecks(controller, window, outDir, chat, claude, file, files, report: report, done: done) }
    }

    /// Rows that count as steps, without the per-turn changes lists.
    private static func steps(_ rows: [ChatRow]) -> Int { flat(rows).filter { $0.kindName != "changes" }.count }

    private static func streamChecks(_ controller: MainWindowController, _ window: NSWindow, _ outDir: String, _ chat: ChatPaneView,
                                     _ claude: TerminalSession, _ file: URL, _ files: [TimelineFeed.Agent: URL],
                                     report: @escaping (String, Bool, String) -> Void,
                                     done: @escaping () -> Void) {
        let before = steps(chat.transcript.rows)
        let first = chat.transcript.first
        let length = chat.transcript.textLength
        ChatFixtures.append(file, ChatFixtures.claudeReply("s1", "Streamed in after the chat opened."))
        ChatFixtures.append(file, "{\"type\":\"assistant\",\"uuid\":\"half", newline: false)
        after(1.2) {
            let after1 = steps(chat.transcript.rows)
            report("appended reply shows", after1 == before + 1, "\(before) → \(after1)")
            report("half-written line waits", after1 == before + 1, "")
            report("update kept the loaded rows", chat.transcript.first == first, "")
            // The new reply lands before the queued message, so only the last row or two are redone.
            let replaced = chat.transcript.lastReplaced
            report("only the tail re-laid out", replaced.location > length * 3 / 4 && replaced.location < length,
                   "replaced \(replaced.location)..<\(length) of \(length)")
            ChatFixtures.append(file, "\",\"timestamp\":\"2026-11-08T12:10:00Z\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\"Finished the line.\"}]}}")
            claude.view.send(txt: "clear; printf ' Bash command\\n\\n   swift build\\n   Build the project\\n\\n Do you want to proceed?\\n ❯ 1. Yes\\n   2. No\\n\\n Esc to cancel\\n'\r")
            after(1.5) {
                report("finished line shows", steps(chat.transcript.rows) == before + 2, "")
                chat.liveOverride = nil
                report("approval card from the screen", chat.card.isApproval && !chat.card.isHidden, "")
                snapshot(window, "\(outDir)/chat-approval-ink.png")
                chat.card.show(.screen(["Select model", "❯ Default (recommended)", "  Opus 5.5", "  Sonnet 5", "Enter to confirm · Esc to exit"]))
                window.displayIfNeeded()
                snapshot(window, "\(outDir)/chat-screen-card-ink.png")
                chat.composer.input.string = "echo chat-typed-\("ok")"
                chat.composer.send()
                after(1.2) {
                    report("composer typed into the terminal", screenLine(claude, containing: "chat-typed-ok") != nil, "")
                    composerCheck(chat, claude, report: report)
                    controller.toggleChat()
                    report("⌃` shows the terminal", controller.chats[claude.tabID] == nil && !claude.view.isHidden
                           && window.firstResponder === claude.view, "")
                    // A real agent tab comes back with ⌃`; the fixture tab has no agent, so it's reopened directly.
                    controller.setChat(true, for: claude, fixture: .init(agent: .claude, cwd: outDir, fixed: file))
                    report("chat shows again", controller.chats[claude.tabID] != nil, "")
                    otherPrompts(controller, window, outDir, report: report) {
                    turnCheck(controller, window, outDir, report: report) {
                    agyLiveCheck(controller, files, report: report) {
                    slashCheck(controller, window, outDir, report: report) {
                    splitCheck(controller, window, outDir, report: report) {
                        foldCheck(controller, window, outDir, report: report)
                        largeCheck(controller, outDir, report: report)
                        rewriteCheck(outDir, report: report)
                        scrollCheck(report: report, done: done)
                    }
                    }
                    }
                    }
                    }
                }
            }
        }
    }

    /// Codex's approval prompt as a card, and Grok's (which agterm can't parse) as the screen card, in Paper.
    private static func otherPrompts(_ controller: MainWindowController, _ window: NSWindow, _ outDir: String,
                                     report: @escaping (String, Bool, String) -> Void, done: @escaping () -> Void) {
        let codex = controller.sessions[1], grok = controller.sessions[2]
        Preferences.shared.update { $0.themeID = "paper" }
        controller.focus(codex.tabID)
        codex.view.send(txt: "clear; printf '  Would you like to run the following command?\\n\\n  $ npm test\\n\\n› 1. Yes, proceed (y)\\n"
                        + "  2. Yes, and do not ask again for this command (a)\\n  3. No, and tell Codex what to do differently (esc)\\n\\n"
                        + "  Press enter to confirm or esc to cancel\\n'\r")
        after(1.5) {
            let chat = controller.chats[codex.tabID]
            report("codex approval card", chat?.card.isApproval == true && chat?.card.isHidden == false, "")
            snapshot(window, "\(outDir)/chat-approval-codex-paper.png")
            controller.focus(grok.tabID)
            after(0.5) {
                let lines = ["Choose a model", "› grok-4.7-build-fast", "  grok-4.7-reasoning", "↑↓ to move · enter to select"]
                controller.chats[grok.tabID]?.card.show(.screen(ChatRows.screenExcerpt(lines)))
                window.displayIfNeeded()
                snapshot(window, "\(outDir)/chat-screen-card-grok-paper.png")
                report("grok screen card", controller.chats[grok.tabID]?.card.isHidden == false, "")
                Preferences.shared.update { $0.themeID = "ink" }
                controller.focus(controller.sessions[0].tabID)
                after(0.5, done)
            }
        }
    }

    /// A chat pane beside a terminal pane: each keeps its own view.
    private static func splitCheck(_ controller: MainWindowController, _ window: NSWindow, _ outDir: String,
                                   report: @escaping (String, Bool, String) -> Void, done: @escaping () -> Void) {
        let claude = controller.sessions[0]
        controller.focus(claude.tabID)
        controller.splitRight()
        controller.fillPicker(with: nil)
        after(1.0) {
            guard let shell = controller.focusedSession, shell !== claude, let chat = controller.chats[claude.tabID] else {
                report("split", false, "")
                return done()
            }
            report("split keeps the chat pane", !chat.isHidden && chat.frame.maxX < shell.view.frame.minX && !shell.view.isHidden, "")
            report("terminal under the chat takes its size", claude.view.frame.size == chat.frame.size, "")
            report("new pane has no chat", controller.chats[shell.tabID] == nil && controller.titleStrip.chatMode == nil, "")
            window.setContentSize(NSSize(width: 980, height: 700))
            after(0.5) {
                report("resize follows", claude.view.frame.size == chat.frame.size, "")
                // Shell output has pushed the approval's question off the part of the screen that's read.
                report("an approval without its question keeps its answers", chat.card.isHidden || chat.card.frame.height > 50,
                       "\(chat.card.frame.height)pt")
                snapshot(window, "\(outDir)/chat-split-ink.png")
                done()
            }
        }
    }

    /// A run of finished commands is one line that opens to the commands, each of which opens to its
    /// output; file writes made through the shell are edit cards.
    private static func foldCheck(_ controller: MainWindowController, _ window: NSWindow, _ outDir: String,
                                  report: (String, Bool, String) -> Void) {
        guard let transcript = controller.chats[controller.sessions[0].tabID]?.transcript else { return report("folded commands", false, "") }
        // The runs are inside finished turns: open them first.
        for worked in transcript.rows where worked.kindName == "worked" { transcript.toggle(worked.id) }
        let runs = flat(transcript.rows).compactMap { row -> (String, [ChatCommand])? in
            if case let .commands(id, commands, _) = row { return (id, commands) }
            return nil
        }
        let edits = flat(transcript.rows).compactMap { row -> ChatEdit? in
            if case let .edit(edit) = row, edit.id.contains("#edit") { return edit }
            return nil
        }
        report("finished commands fold into one row", runs.first?.1.map(\.command) == ["swift build", "git status --short"],
               "\(runs.map { $0.1.map(\.command) })")
        report("shell writes show as edits", edits.map { "\($0.verb) \($0.path) +\($0.additions) −\($0.deletions)" }
               == ["Write notes/dot.md +3 −0", "Edit Sources/AgTerm/Theme.swift +1 −0"], "\(edits.map { "\($0.verb) \($0.path)" })")
        guard let run = runs.first else { return }
        let folded = transcript.textLength
        transcript.toggle(run.0)
        let opened = transcript.textLength
        transcript.toggle(run.1[0].id)
        report("a folded run opens, then its command", opened > folded && transcript.textLength > opened,
               "\(folded) → \(opened) → \(transcript.textLength)")
        transcript.contentView.scroll(to: .zero)
        transcript.reflectScrolledClipView(transcript.contentView)
        window.displayIfNeeded()
        snapshot(window, "\(outDir)/chat-folded-ink.png")
        report("scrolling up stops following", !transcript.following, "")
        transcript.scrollToBottom()
    }

    /// New rows scroll into view only while the end is in view, however you scrolled away from it.
    private static func scrollCheck(report: @escaping (String, Bool, String) -> Void, done: @escaping () -> Void) {
        func reply(_ index: Int) -> ChatRow { .assistant(id: "a\(index)", text: "Reply \(index)\n\nwith a second paragraph.", streaming: false) }
        let output = (1...50).map { "line \($0)" }.joined(separator: "\n")
        let last = ChatRow.command(ChatCommand(id: "c", command: "seq 50", status: .ok, output: output, durationMs: 10))
        var rows = (0..<80).map(reply)
        let view = ChatTranscriptView(frame: NSRect(x: 0, y: 0, width: 900, height: 700))
        let clip = view.contentView
        func scroll(to y: CGFloat) {
            clip.scroll(to: NSPoint(x: 0, y: y))
            view.reflectScrolledClipView(clip)
        }
        view.update(rows)
        report("opens at the end", view.following && abs(view.spaceBelowText) <= 12, "\(view.spaceBelowText)pt")
        scroll(to: 200)
        rows.append(reply(80))
        view.update(rows)
        report("scrolled up: new rows don't move the view", !view.following && clip.bounds.minY == 200, "y \(clip.bounds.minY)")
        scroll(to: (view.documentView?.frame.height ?? 0) - clip.bounds.height)
        rows.append(last)
        view.update(rows)
        report("back at the end: follows again", view.following && abs(view.spaceBelowText) <= 12, "\(view.spaceBelowText)pt")
        let before = clip.bounds.minY
        view.toggle("c")
        report("opening the last row keeps it in place", clip.bounds.minY == before && !view.following,
               "y \(before) → \(clip.bounds.minY), following \(view.following)")
        view.toggle("c")
        report("closing it follows again", view.following, "")
        view.setFrameSize(NSSize(width: 900, height: 400))
        after(0.3) {
            report("a shorter view stays at the end", view.following && abs(view.spaceBelowText) <= 12, "\(view.spaceBelowText)pt")
            done()
        }
    }

    /// 12,000 rows: read, build and lay out the newest window, timed.
    private static func largeCheck(_ controller: MainWindowController, _ outDir: String, report: (String, Bool, String) -> Void) {
        let url = URL(fileURLWithPath: outDir).appendingPathComponent("chat-fixtures/large.jsonl")
        ChatFixtures.writeLarge(url, turns: 4_000)
        let start = Date()
        let follower = TranscriptFollower()
        follower.refresh(.init(agent: .claude, cwd: outDir, fixed: url))
        let read = Date()
        let rows = ChatRows.build(follower.entries, working: false)
        let built = Date()
        let view = ChatTranscriptView(frame: NSRect(x: 0, y: 0, width: 900, height: 700))
        view.update(rows)
        let shown = Date()
        let elapsed = shown.timeIntervalSince(start)
        // Debug builds run the parser several times slower than release; the view's part is what this pins.
        report("12k-row transcript opens", rows.count >= 12_000 && shown.timeIntervalSince(built) < 0.3
               && view.first == rows.count - ChatTranscriptView.window,
               String(format: "%d rows: read %.0f ms, rows %.0f ms, view %.0f ms, total %.0f ms", rows.count,
                      read.timeIntervalSince(start) * 1000, built.timeIntervalSince(read) * 1000, shown.timeIntervalSince(built) * 1000, elapsed * 1000))
    }
}
#endif
