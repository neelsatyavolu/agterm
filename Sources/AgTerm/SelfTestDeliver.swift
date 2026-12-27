#if DEBUG
import AgTermCore
import AppKit

extension SelfTest {
    /// A message from another agent must not disturb what you're writing, with real agents:
    /// `AGTERM_DELIVER_LIVE_CHECK=claude,codex,grok AGTERM_SELFTEST=<dir>`, all at once. Each gets a
    /// message with its box empty, then one over a two-line draft while more is being typed. Uses
    /// each agent's account for two one-word turns in `AGTERM_CHAT_LIVE_DIR` (default: the current folder).
    static func deliverLiveCheck(_ controller: MainWindowController, agents names: String) {
        // Keep what was reported when a run is cut short.
        setbuf(stdout, nil)
        let agents = names.split(separator: ",").map(String.init)
        let dir = ProcessInfo.processInfo.environment["AGTERM_CHAT_LIVE_DIR"] ?? FileManager.default.currentDirectoryPath
        let commands = ["claude": "command claude --no-chrome --model haiku",
                        "codex": "codex --disable hooks -c check_for_update_on_startup=false -c model_reasoning_effort=low"]
        controller.window?.setContentSize(NSSize(width: 1180, height: 780))
        controller.showWindow(nil)
        for _ in agents.dropFirst() { controller.newTab() }
        Task { @MainActor in
            try? await Task.sleep(for: .seconds(1.5))
            let checks = zip(agents, controller.sessions).map { agent, tab in
                Task { @MainActor in await check(agent, tab, start: "cd '\(dir)' && \(commands[agent] ?? agent)\r") }
            }
            var passed = true
            for check in checks where await !check.value { passed = false }
            exit(passed ? 0 : 1)
        }
    }

    @MainActor
    private static func check(_ agent: String, _ tab: TerminalSession, start: String) async -> Bool {
        var passed = true
        func report(_ name: String, _ ok: Bool) {
            print("selftest: deliver: \(agent) \(name):", ok ? "ok" : "FAIL")
            if !ok { print(tab.screenText()) }
            passed = passed && ok
        }
        func until(_ limit: Double, _ done: () -> Bool) async -> Bool {
            for _ in 0..<Int(limit * 5) {
                if done() { return true }
                try? await Task.sleep(for: .seconds(0.2))
            }
            return false
        }
        @Sendable @MainActor func deliver(_ text: String) async -> AgentDelivery.Outcome {
            await AgentDelivery(tab: tab, agent: agent, stillThere: { tab.pollProcess(); return tab.agentName == agent }).send(text)
        }
        tab.view.send(txt: start)
        // Agents show their box before they are ready to read it.
        _ = await until(30) { tab.pollProcess(); return tab.agentName == agent && [.empty, .draft].contains(tab.inputBox()) }
        try? await Task.sleep(for: .seconds(4))
        // Part of a terminal reply can land in the box while an agent starts.
        tab.view.send(txt: "\u{15}")
        guard await until(5, { tab.inputBox() == .empty }) else {
            report("starts with an empty box", false)
            return false
        }
        let first = await deliver("First message:\nreply with only the word ok, no tools, don't read @README.md")
        let sent = await until(3) { tab.inputBox() == .empty && tab.screenText().contains("First message:") }
        report("message to an empty box", first == .delivered && sent)
        try? await Task.sleep(for: .seconds(8))

        tab.view.send(txt: DropText.wrap("draft one\ndraft two", bracketed: true))
        _ = await until(3) { tab.inputBox() == .draft }
        tab.view.send(txt: "\u{1b}[D\u{1b}[D\u{1b}[D")
        async let outcome = deliver("Second message:\nreply with only the word ok, no tools")
        try? await Task.sleep(for: .seconds(0.5))
        tab.view.send(txt: "XY")
        let second = await outcome
        report("message over a draft", second == .delivered)
        let back = await until(5) {
            let lines = tab.screenText().components(separatedBy: "\n")
            guard let at = lines.lastIndex(where: { $0.contains("draft one") }), at + 1 < lines.count else { return false }
            return lines[at + 1].contains("draft twoXY") || lines[at + 1].contains("draft XYtwo")
        }
        report("draft and later keys are back", back && tab.inputBox() == .draft)
        // Sent, and without the draft: it is on screen exactly once, in the box.
        let text = tab.screenText()
        report("only the message was sent", text.contains("Second message:") && text.components(separatedBy: "draft one").count == 2)
        return passed
    }
}
#endif
