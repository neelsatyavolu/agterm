#if DEBUG
import AgTermCore
import Foundation

/// `AGTERM_RECORDS_CHECK=<list>` separated by commas: reads this Mac's own agent records the way a
/// tab does and prints the figures, to compare with the agent's. `opencode:/some/folder` (or `kilo`,
/// `pi`, `gemini`, `kimi`, `droid`) reads the newest conversation there, `claude:<session ID>` one of
/// Claude Code's. `=1` instead runs two stand-in Pis in one folder and checks that each tab shows
/// its own figures in the sidebar; they write to a folder of their own in `~/.pi`, removed after.
extension SelfTest {
    static func recordsCheck(_ controller: MainWindowController, _ list: String, outDir: String) {
        setbuf(stdout, nil)
        if list == "1" { return recordsTabCheck(controller, outDir: outDir) }
        let transcripts = TranscriptDiff()
        let wanted = list.split(separator: ",").map { $0.split(separator: ":", maxSplits: 1).map(String.init) }.filter { $0.count == 2 }
        var left = wanted.count
        func show(_ name: [String], _ usage: AgentUsage?) {
            let figures = usage.map { "\($0.model ?? "-") \($0.tokens) tokens $\($0.costUSD)\($0.costIncomplete ? "+" : "") +\($0.added) -\($0.removed)" }
            print("records:", name[0], name[1], figures ?? "nothing")
            left -= 1
            if left == 0 { exit(0) }
        }
        for name in wanted {
            if name[0] == "claude" {
                transcripts.claude(sessionID: name[1]) { show(name, $0) }
            } else {
                transcripts.other(tabID: name.joined(), .init(agent: name[0], cwd: name[1], since: .distantPast)) { show(name, $0?.usage) }
            }
        }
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
