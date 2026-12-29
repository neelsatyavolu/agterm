#if DEBUG
import AgTermCore
import AgTermSessionKit
import AppKit
import SQLite3

extension SelfTest {
    /// Agents reporting their own state (OSC 7501): `AGTERM_STATUS_CHECK=1`. A stand-in `agy` asks
    /// whether agterm supports it, reports a turn with a question, and quits. With
    /// `AGTERM_STATUS_AGY_DB=<a conversation's .db>` it holds a copy of that open, for its model and tokens.
    static func statusCheck(_ controller: MainWindowController, outDir: String) {
        let folder = outDir + "/status/antigravity-cli/conversations"
        try? FileManager.default.createDirectory(atPath: folder, withIntermediateDirectories: true)
        let database = folder + "/check.db", lock = outDir + "/status/antigravity-cli/presence/check.lock"
        try? FileManager.default.createDirectory(atPath: (lock as NSString).deletingLastPathComponent, withIntermediateDirectories: true)
        FileManager.default.createFile(atPath: lock, contents: nil)
        if let source = ProcessInfo.processInfo.environment["AGTERM_STATUS_AGY_DB"] {
            try? FileManager.default.removeItem(atPath: database)
            try? FileManager.default.copyItem(atPath: source, toPath: database)
            // The name Antigravity gave it, read through agterm's own read-only connection.
            if let name = AgyConversations.title(URL(fileURLWithPath: source)) {
                var db: OpaquePointer?
                sqlite3_open(outDir + "/status/antigravity-cli/conversation_summaries.db", &db)
                sqlite3_exec(db, "CREATE TABLE IF NOT EXISTS conversation_summaries (conversation_id TEXT PRIMARY KEY, title TEXT)", nil, nil, nil)
                sqlite3_exec(db, "INSERT OR REPLACE INTO conversation_summaries VALUES ('check', '\(name.replacingOccurrences(of: "'", with: "''"))')", nil, nil, nil)
                sqlite3_close(db)
            }
        }
        let source = outDir + "/status/agy.c", fake = outDir + "/status/agy"
        try? standIn.write(toFile: source, atomically: true, encoding: .utf8)
        let cc = Process()
        cc.executableURL = URL(fileURLWithPath: "/usr/bin/cc")
        cc.arguments = ["-o", fake, source]
        try? cc.run()
        cc.waitUntilExit()

        controller.newTab()
        let tab = controller.sessions[controller.sessions.count - 1]
        controller.focus(controller.sessions[0].tabID)
        Task { @MainActor in
            func check(_ what: String, _ passed: Bool) { print("status: \(passed ? "ok" : "FAIL") \(what)") }
            func until(_ seconds: Double, _ done: () -> Bool) async -> Bool {
                let end = Date().addingTimeInterval(seconds)
                while Date() < end {
                    if done() { return true }
                    try? await Task.sleep(for: .milliseconds(50))
                }
                return done()
            }
            controller.toggleTabsOnLeft()
            try? await Task.sleep(for: .seconds(2))
            tab.view.send(txt: "clear; \(fake) \(database) \(lock)\r")
            check("working, with its title", await until(6) { tab.status == .working && tab.topic == "Plan the café trip" })
            check("agterm answered its question about support", tab.screenText().contains("ANSWERED"))
            check("needs you, with what it asked", await until(6) { tab.status == .waiting && tab.waitingFor == "Tea or coffee?" })
            check("it stays that way", await !until(1.5) { tab.status != .waiting })
            // Both themes, in the sidebar, which has room for the question.
            guard let window = controller.window else { exit(1) }
            let theme = Preferences.shared.appearance.themeID
            for id in ["ink", "paper"] {
                Preferences.shared.update { $0.themeID = id }
                try? await Task.sleep(for: .milliseconds(500))
                snapshot(window, outDir + "/status-waiting-\(id).png")
            }
            check("done, with a plan to review", await until(6) { tab.status == .done })
            if FileManager.default.fileExists(atPath: database) {
                check("model and tokens", await until(8) { tab.agentUsage?.model != nil && tab.agentUsage?.tokens ?? 0 > 0 })
                check("the conversation's name, not what it reports", await until(3) { tab.agentUsage?.transcriptTitle.map { $0 == tab.topic } ?? false })
                print("status: title", tab.topic)
                print("status: read", tab.agentUsage.map { "\($0)" } ?? "nothing")
                snapshot(window, outDir + "/status-done-paper.png")
                // At rest it closes the database, and only its lock says which conversation it's in.
                check("the conversation of one at rest", await until(6) {
                    guard let group = tab.foregroundGroup, ProcInfo.openFiles(group: group, matching: { $0.hasSuffix("check.db") }).isEmpty else { return false }
                    return AgyConversations.open(group: group)?.lastPathComponent == "check.db"
                })
            }
            check("nothing left after it quits", await until(12) { tab.agentName == nil && tab.topic != "Plan the café trip" && tab.signals.program.records.isEmpty })
            Preferences.shared.update { $0.themeID = theme }
            controller.toggleTabsOnLeft()
            exit(0)
        }
    }

    /// The same with real agents, one message each: `AGTERM_STATUS_LIVE_CHECK=codex,agy`, all at once in
    /// `AGTERM_CHAT_LIVE_DIR`. Prints each change to what their tabs show. Uses your accounts.
    static func statusLiveCheck(_ controller: MainWindowController, agents names: String, outDir: String) {
        setbuf(stdout, nil)
        let agents = names.split(separator: ",").map(String.init)
        let dir = ProcessInfo.processInfo.environment["AGTERM_CHAT_LIVE_DIR"] ?? FileManager.default.currentDirectoryPath
        // `AGTERM_STATUS_LIVE_STEPS=1` instead interrupts an answer, leaves a permission question
        // unanswered, and quits the agent while it works.
        let steps = ProcessInfo.processInfo.environment["AGTERM_STATUS_LIVE_STEPS"] != nil
        let commands = ["claude": "command claude --no-chrome --model haiku --permission-mode default",
                        "codex": "codex --disable hooks -c check_for_update_on_startup=false -c model_reasoning_effort=low"
                            + (steps ? " -s read-only -a on-request -c approvals_reviewer=user" : "")]
        let ask = ["agy": "agy --mode accept-edits --settings '{\"toolPermission\":\"request-review\"}'",
                   "omp": "omp --approval-mode always-ask",
                   "opencode": "OPENCODE_CONFIG_CONTENT='{\"permission\":{\"bash\":\"ask\",\"shell\":\"ask\"}}' opencode"]
        let long = "Without using any tools, write 300 numbered lines, each a different animal."
        let script: [(at: Double, what: String, keys: String?)] = steps
            ? [(14, long, nil), (23, "interrupt", "\u{1b}"), (28, "Run this exact shell command: touch /private/tmp/agterm-status-check", nil),
               (43, "refuse", "\u{1b}"), (47, long, nil), (54, "quit", nil)]
            : [(16, "Reply with exactly: ok", nil)]
        for _ in agents { controller.newTab() }
        controller.toggleTabsOnLeft()
        let tabs = Array(controller.sessions.suffix(agents.count)), start = Date()
        controller.focus(controller.sessions[0].tabID)
        Task { @MainActor in
            try? await Task.sleep(for: .seconds(1.5))
            for (agent, tab) in zip(agents, tabs) { tab.view.send(txt: "cd '\(dir)' && \(commands[agent] ?? (steps ? ask[agent] : nil) ?? agent)\r") }
            var last = agents.map { _ in "" }, next = 0
            while Date().timeIntervalSince(start) < (steps ? 58 : 50) {
                for (i, tab) in tabs.enumerated() {
                    let usage = tab.agentUsage.map { "\($0.model ?? "?") \($0.tokens) $\($0.costUSD)" } ?? "-"
                    let now = "\(tab.agentName ?? "-") \(tab.status) need=\(tab.waitingFor ?? "-") title=\(tab.topic) usage=\(usage)"
                    guard now != last[i] else { continue }
                    last[i] = now
                    print(String(format: "live %5.1f", Date().timeIntervalSince(start)), agents[i], now)
                }
                if next < script.count, Date().timeIntervalSince(start) > script[next].at {
                    let step = script[next]
                    next += 1
                    print("live step:", step.what)
                    for (agent, tab) in zip(agents, tabs) { liveStep(agent, tab, step.what, keys: step.keys) }
                }
                try? await Task.sleep(for: .milliseconds(100))
            }
            if let window = controller.window { snapshot(window, outDir + "/status-live.png") }
            controller.toggleTabsOnLeft()
            // The other place for tabs, in both themes.
            let chosen = Preferences.shared.appearance.themeID
            for theme in ["ink", "paper"] {
                Preferences.shared.update { $0.themeID = theme }
                try? await Task.sleep(for: .milliseconds(500))
                if let window = controller.window { snapshot(window, outDir + "/status-live-\(theme).png") }
            }
            Preferences.shared.update { $0.themeID = chosen }
            exit(0)
        }
    }

    @MainActor private static func liveStep(_ agent: String, _ tab: TerminalSession, _ what: String, keys: String?) {
        if let keys {
            tab.view.send(txt: keys)
            // OpenCode asks for a second Esc.
            if agent == "opencode", what == "interrupt" { after(0.4) { tab.view.send(txt: keys) } }
            return
        }
        if what == "quit" { return tab.foregroundGroup.map { _ = killpg($0, SIGTERM) } ?? print("live", agent, "has no process") }
        guard let delivery = AgentDelivery(to: tab) else { return print("live", agent, "isn't running") }
        Task { @MainActor in
            let outcome = await delivery.send(what)
            print("live", agent, "message:", outcome)
            guard outcome != .delivered else { return }
            print("live", agent, "cursor", tab.view.getTerminal().getCursorLocation())
            for (i, line) in tab.screenText().components(separatedBy: "\n").enumerated() where !line.isEmpty { print("live", agent, i, line) }
        }
    }

    private static let standIn = #"""
    #include <stdio.h>
    #include <fcntl.h>
    #include <string.h>
    #include <termios.h>
    #include <unistd.h>
    static void say(const char *s) { printf("\033]7501;%s\033\\", s); fflush(stdout); }
    int main(int argc, char **argv) {
        struct termios was, raw;
        int database = argc > 1 ? open(argv[1], O_RDONLY) : -1;
        if (argc > 2) open(argv[2], O_RDONLY);
        tcgetattr(0, &was); raw = was; cfmakeraw(&raw); raw.c_cc[VMIN] = 0; raw.c_cc[VTIME] = 20; tcsetattr(0, TCSANOW, &raw);
        say("?");
        char reply[256] = {0}; read(0, reply, 255);
        if (strstr(reply, "7501;?:states=")) { printf("ANSWERED\r\n"); fflush(stdout); }
        say("state=idle:app=antigravity");
        sleep(1);
        say("state=working:app=antigravity:title=UGxhbiB0aGUgY2Fmw6kgdHJpcA==");
        sleep(2);
        say("state=blocked:app=antigravity:kind=question:title=UGxhbiB0aGUgY2Fmw6kgdHJpcA==:msg=VGVhIG9yIGNvZmZlZT8=");
        sleep(4);
        say("state=working:app=antigravity");
        usleep(200000);
        // What it reports after a turn that wrote a plan: "Approve plan".
        say("state=blocked:kind=permission:app=antigravity:title=UGxhbiB0aGUgY2Fmw6kgdHJpcA==:msg=QXBwcm92ZSBwbGFu");
        sleep(6);
        close(database);
        sleep(5);
        tcsetattr(0, TCSANOW, &was);
        return 0;
    }
    """#
}
#endif
