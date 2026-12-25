#if DEBUG
import AgTermCore
import AppKit

extension SelfTest {
    /// Agents reporting their own state (OSC 7501): `AGTERM_STATUS_CHECK=1`. A stand-in `agy` asks
    /// whether agterm supports it, reports a turn with a question, and quits. With
    /// `AGTERM_STATUS_AGY_DB=<a conversation's .db>` it holds a copy of that open, for its model and tokens.
    static func statusCheck(_ controller: MainWindowController, outDir: String) {
        let folder = outDir + "/status/antigravity-cli/conversations"
        try? FileManager.default.createDirectory(atPath: folder, withIntermediateDirectories: true)
        let database = folder + "/check.db"
        if let source = ProcessInfo.processInfo.environment["AGTERM_STATUS_AGY_DB"] {
            try? FileManager.default.removeItem(atPath: database)
            try? FileManager.default.copyItem(atPath: source, toPath: database)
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
            tab.view.send(txt: "clear; \(fake) \(database)\r")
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
            check("done", await until(6) { tab.status == .done })
            if FileManager.default.fileExists(atPath: database) {
                check("model and tokens", await until(8) { tab.agentUsage?.model != nil && tab.agentUsage?.tokens ?? 0 > 0 })
                print("status: read", tab.agentUsage.map { "\($0)" } ?? "nothing")
                try? await Task.sleep(for: .seconds(1))
                snapshot(window, outDir + "/status-done-paper.png")
            }
            check("nothing left after it quits", await until(12) { tab.agentName == nil && tab.topic != "Plan the café trip" && tab.signals.program.records.isEmpty })
            Preferences.shared.update { $0.themeID = theme }
            controller.toggleTabsOnLeft()
            exit(0)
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
        if (argc > 1) open(argv[1], O_RDONLY);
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
        say("state=done:app=antigravity:title=UGxhbiB0aGUgY2Fmw6kgdHJpcA==");
        sleep(9);
        tcsetattr(0, TCSANOW, &was);
        return 0;
    }
    """#
}
#endif
