#if DEBUG
import AgTermCore
import Foundation

/// `AGTERM_RECORDS_CHECK=<list>` separated by commas: reads this Mac's own agent records the way a
/// tab does and prints the figures, to compare with the agent's. `opencode:/some/folder` (or `kilo`,
/// `pi`, `omp` with a session file for the folder, `gemini`, `kimi`, `droid`, `cursor-agent`, `cline`, `auggie`, `aider`) reads the newest
/// conversation there and counts its Chat rows by kind, `claude:<session ID>` one of
/// Claude Code's. `=1` instead runs two stand-in Pis in one folder and checks that each tab shows
/// its own figures in the sidebar; they write to a folder of their own in `~/.pi`, removed after.
extension SelfTest {
    static func recordsCheck(_ controller: MainWindowController, _ list: String, outDir: String) {
        setbuf(stdout, nil)
        if list == "sidebar" { return sidebarCheck(outDir) }
        if list == "1" { return recordsTabCheck(controller, outDir: outDir) }
        let transcripts = TranscriptDiff()
        let wanted = list.split(separator: ",").map { $0.split(separator: ":", maxSplits: 1).map(String.init) }.filter { $0.count == 2 }
        var left = wanted.count
        func show(_ name: [String], _ usage: AgentUsage?) {
            let figures = usage.map { "\($0.model ?? "-") \($0.tokens) tokens $\($0.costUSD)\($0.costIncomplete ? "+" : "") +\($0.added) -\($0.removed)" }
            print("records:", name[0], name[1], figures ?? "nothing", usage?.transcriptTitle ?? "")
            left -= 1
            if left == 0 { exit(0) }
        }
        for name in wanted {
            if name[0] == "claude" {
                transcripts.claude(sessionID: name[1]) { show(name, $0) }
            } else {
                var target = AgentConversation.Target(agent: name[0], cwd: name[1], since: .distantPast)
                if name[0] == "omp" { target.piSessionFile = name[1] }
                transcripts.other(tabID: name.joined(), target) { read in
                    if let read { showChat(name, id: read.id, file: read.file) }
                    show(name, read?.usage)
                }
            }
        }
    }

    /// The Chat view's rows for a conversation: how many of each kind, tools by what they show.
    private static func showChat(_ name: [String], id: String, file: URL?) {
        guard let agent = TimelineFeed.Agent(rawValue: name[0]), agent.isFoundByRecord || agent == .omp else { return }
        var target = TranscriptFollower.Target(agent: agent, cwd: name[1])
        (target.recordID, target.recordFile, target.piFile) = (id, file, id)
        let follower = TranscriptFollower()
        let start = Date()
        follower.refresh(target)
        let ms = Int(Date().timeIntervalSince(start) * 1000)
        let kinds = Dictionary(grouping: follower.entries) { $0.kind == "tool" ? "\($0.lead ?? "?") \($0.status ?? "?")" : $0.kind }.mapValues(\.count)
        let unique = Set(follower.entries.map(\.id)).count == follower.entries.count
        let again = follower.refresh(target)
        print("records: chat", name[0], follower.model ?? "-", "\(ms) ms", unique ? "" : "REPEATED IDS", again ? "CHANGED WHEN READ AGAIN" : "",
              kinds.sorted { $0.key < $1.key }.map { "\($0.key): \($0.value)" }.joined(separator: ", "))
    }

    /// AGTERM_RECORDS_CHECK=sidebar compares repeated sidebar polls with a growing rollout.
    private static func sidebarCheck(_ outDir: String) {
        let reader = TranscriptDiff()
        let file = URL(fileURLWithPath: outDir).appendingPathComponent("sidebar.jsonl")
        let header = """
        {"timestamp":"2026-07-29T14:00:00Z","type":"session_meta","payload":{"id":"s","originator":"agterm","cwd":"/w"}}
        {"type":"response_item","payload":{"type":"message","role":"user","content":[{"text":"First task"}]}}
        {"timestamp":"2026-07-29T14:00:01Z","type":"turn_context","payload":{"model":"gpt-5.3-codex"}}

        """
        func event(_ n: Int) -> String {
            #"{"timestamp":"2026-07-29T14:00:03Z","type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":100,"output_tokens":20},"total_token_usage":{"input_tokens":\#(100*n),"output_tokens":\#(20*n)}}}}"# + "\n"
        }
        let count = 5000
        let minutes = Int(ProcessInfo.processInfo.environment["AGTERM_SIDEBAR_MINUTES"] ?? "") ?? 0
        let deadline = Date().addingTimeInterval(Double(minutes) * 60)
        try! (header + (1...count).map(event).joined()).write(to: file, atomically: true, encoding: .utf8)
        var start = Date()
        func poll(_ n: Int) {
            reader.codex(rollout: file.path) { usage in
                guard usage?.transcriptTitle == (n == 53 ? "Other task" : "First task") else {
                    print("sidebar: stale title", usage?.transcriptTitle as Any)
                    exit(1)
                }
                let expected = n <= 50 ? count : n == 51 ? count + 1 : 1
                let tokens = n == 53 ? 130 : expected * 120
                guard usage?.tokens == tokens else {
                    print("sidebar: expected", tokens, "got", usage?.tokens as Any)
                    exit(1)
                }
                if n == 0 || n == 50 {
                    print("sidebar:", n == 0 ? "initial" : "50 unchanged", Date().timeIntervalSince(start))
                    start = Date()
                }
                if n == 50 {
                    let handle = try! FileHandle(forWritingTo: file)
                    handle.seekToEndOfFile()
                    handle.write(Data(event(count + 1).utf8))
                    try! handle.close()
                } else if n == 51 {
                    try! (header + event(1)).write(to: file, atomically: true, encoding: .utf8)
                } else if n == 52 {
                    let changed = (header + event(1)).replacingOccurrences(of: "First task", with: "Other task")
                        .replacingOccurrences(of: "100", with: "110")
                    try! changed.write(to: file, atomically: true, encoding: .utf8)
                } else if n == 53 {
                    print("sidebar: append and replacement passed")
                    guard Date() < deadline else { exit(0) }
                    // Keep this reader alive across replacements, as when a tab is resumed.
                    DispatchQueue.main.asyncAfter(deadline: .now() + 60) {
                        try! (header + (1...count).map(event).joined()).write(to: file, atomically: true, encoding: .utf8)
                        start = Date()
                        poll(0)
                    }
                    return
                }
                poll(n + 1)
            }
        }
        poll(0)
    }

    /// Writes its conversation at the first message, as Pi does; its reply cost what it's told.
    private static let pi = """
        #include <stdio.h>
        #include <stdlib.h>
        #include <time.h>
        #include <unistd.h>
        int main(int argc, char **argv) {
            while (getchar() != 10);
            FILE *f = fopen(argv[1], "w");
            fprintf(f, "{\\"type\\":\\"session\\",\\"id\\":\\"x\\"}\\n{\\"id\\":\\"r\\",\\"message\\":{\\"role\\":\\"assistant\\",\\"model\\":\\"grok-4.7\\","
                       "\\"usage\\":{\\"input\\":12000,\\"output\\":400,\\"cost\\":{\\"total\\":%s}}}}\\n", argv[2]);
            fclose(f);
            sleep(60);
        }
        """

    private static func recordsTabCheck(_ controller: MainWindowController, outDir: String) {
        let files = FileManager.default
        try? files.createDirectory(atPath: outDir + "/pi-project", withIntermediateDirectories: true)
        let folder = URL(fileURLWithPath: outDir + "/pi-project").resolvingSymlinksInPath().path
        let project = (realpath(folder, nil).map { String(cString: $0) }) ?? folder
        let sessions = NSHomeDirectory() + "/.pi/agent/sessions/--" + project.dropFirst().replacingOccurrences(of: "/", with: "-") + "--"
        try? files.createDirectory(atPath: sessions, withIntermediateDirectories: true)
        try? pi.write(toFile: outDir + "/pi.c", atomically: true, encoding: .utf8)
        let cc = Process()
        cc.executableURL = URL(fileURLWithPath: "/usr/bin/cc")
        cc.arguments = ["-w", "-o", outDir + "/pi", outDir + "/pi.c"]
        try? cc.run()
        cc.waitUntilExit()
        controller.newTab()
        controller.newTab()
        controller.toggleTabsOnLeft()
        let tabs = Array(controller.sessions.suffix(2))
        Task { @MainActor in
            try? await Task.sleep(for: .seconds(3))
            for (index, tab) in tabs.enumerated() {
                tab.view.send(txt: "cd '\(project)' && '\(outDir)/pi' '\(sessions)/\(index).jsonl' \(index + 1).25\r")
            }
            try? await Task.sleep(for: .seconds(4))
            // The second tab's first, then the first tab's while the second already has figures.
            for index in [1, 0] {
                tabs[index].view.send(txt: "hi\r")
                try? await Task.sleep(for: .seconds(5))
            }
            var shown = ["", ""]
            for _ in 0..<150 where shown != ["$1.25 · 12k tokens", "$2.25 · 12k tokens"] {
                shown = tabs.map { controller.tabModel($0).usage ?? "" }
                try? await Task.sleep(for: .milliseconds(200))
            }
            print("records: \(shown == ["$1.25 · 12k tokens", "$2.25 · 12k tokens"] ? "ok" : "FAIL") each tab shows its own cost", shown, tabs.map { $0.agentName ?? "-" })
            try? await Task.sleep(for: .seconds(1))
            let theme = Preferences.shared.appearance.themeID
            for id in ["ink", "paper"] {
                Preferences.shared.update { $0.themeID = id }
                try? await Task.sleep(for: .milliseconds(500))
                if let window = controller.window { snapshot(window, outDir + "/records-\(id).png") }
            }
            Preferences.shared.update { $0.themeID = theme }
            try? files.removeItem(atPath: sessions)
            controller.toggleTabsOnLeft()
            exit(0)
        }
    }
}
#endif
