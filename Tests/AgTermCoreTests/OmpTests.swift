import XCTest
@testable import AgTermCore

/// Shapes recorded from omp 19.8.16, a fork of Pi.
final class OmpTests: XCTestCase {
    private let home = FileManager.default.temporaryDirectory.resolvingSymlinksInPath().appendingPathComponent(UUID().uuidString)

    override func tearDownWithError() throws {
        if FileManager.default.fileExists(atPath: home.path) { try FileManager.default.removeItem(at: home) }
    }

    private func write(_ path: String, _ text: String) throws -> URL {
        let file = home.appendingPathComponent(path)
        try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        try text.write(to: file, atomically: true, encoding: .utf8)
        return file
    }

    private let lines = [
        #"{"type":"title","v":1,"title":"📝 NOTES: Edit a.txt","source":"auto","pad":"   "}"#,
        #"{"type":"session","version":3,"id":"s1","cwd":"/w"}"#,
        #"{"type":"model_change","id":"m","parentId":null,"model":"google/gemini-4-neon"}"#,
        #"{"type":"message","id":"u","parentId":"m","message":{"role":"user","content":[{"type":"text","text":"Edit a.txt"}]}}"#,
        #"{"type":"message","id":"a","parentId":"u","message":{"role":"assistant","model":"gemini-4-neon","usage":{"input":10,"output":5,"cost":{"total":0.5}},"content":[{"type":"toolCall","id":"t","name":"edit","arguments":{"input":"@@:open a.txt","i":"Change two"}}]}}"#,
        #"{"type":"message","id":"r","parentId":"a","message":{"role":"toolResult","toolCallId":"t","content":[],"details":{"diff":" 1|one\n-2|two\n+2|TWO","path":"/w/a.txt"}}}"#,
    ]

    func testTheTerminalsNoteNamesTheSession() throws {
        let dir = home.appendingPathComponent(".omp/agent")
        let note = try write(".omp/agent/terminal-sessions/ttys004", "/w\n/sessions/a b.jsonl\nfresh\ncwdstat 1 2\n")
        XCTAssertEqual(OmpSessions.current(agentDir: dir, tty: "ttys004", since: Date().addingTimeInterval(-60)), "/sessions/a b.jsonl")
        XCTAssertNil(OmpSessions.current(agentDir: dir, tty: "ttys005", since: .distantPast))
        try FileManager.default.setAttributes([.modificationDate: Date().addingTimeInterval(-600)], ofItemAtPath: note.path)
        XCTAssertNil(OmpSessions.current(agentDir: dir, tty: "ttys004", since: Date().addingTimeInterval(-60)), "an older run's")
    }

    func testAgentFolder() {
        func dir(_ argv: [String], _ env: [String: String] = [:]) -> String {
            OmpSessions.agentDir(home: URL(fileURLWithPath: "/h"), argv: argv, env: env).path
        }
        XCTAssertEqual(dir(["omp"]), "/h/.omp/agent")
        XCTAssertEqual(dir(["omp", "--profile", "work"], ["PI_CODING_AGENT_DIR": "/x"]), "/h/.omp/profiles/work/agent")
        XCTAssertEqual(dir(["omp", "--profile=work"]), "/h/.omp/profiles/work/agent")
        XCTAssertEqual(dir(["omp"], ["PI_CODING_AGENT_DIR": "/x"]), "/x")
    }

    func testASessionFileStartsWithItsTitle() throws {
        let file = try write("s.jsonl", lines.joined(separator: "\n") + "\n")
        var target = AgentConversation.Target(agent: "omp", cwd: "/w", since: .distantPast, argv: ["omp"])
        target.piSessionFile = file.path
        XCTAssertEqual(PiSessions(home: home).conversation(for: target)?.id, file.path)
    }

    func testTallyCountsSubagentsButKeepsTheConversationsModelAndTitle() throws {
        var tally = AgentTally()
        lines.forEach { tally.feed($0, agent: "omp") }
        XCTAssertEqual(tally.model, "gemini-4-neon")
        XCTAssertEqual(tally.title, "Edit a.txt")
        XCTAssertEqual(tally.lines, LineChange(added: 1, removed: 1))
        tally.feed(#"{"type":"title","title":"Helper"}"#, agent: "omp", subagent: "Helper.jsonl")
        tally.feed(#"{"type":"message","id":"a","message":{"role":"assistant","model":"small","usage":{"input":1,"output":1,"cost":{"total":0.25}}}}"#,
                   agent: "omp", subagent: "Helper.jsonl")
        XCTAssertEqual(tally.tokens, 17)
        XCTAssertEqual(try tally.cost(noPrices()).usd, 0.75, accuracy: 0.0001)
        XCTAssertEqual(tally.model, "gemini-4-neon")
        tally.feed(#"{"type":"title_change","title":"Notes, renamed"}"#, agent: "omp")
        XCTAssertEqual(tally.title, "Notes, renamed")
        XCTAssertTrue(AgTermWire.hasChat(agent: "omp") && AgTermWire.hasChat(agent: "opencode"), "on the phone")
    }

    func testPiIsTitledByItsNameElseItsFirstMessage() {
        var tally = AgentTally()
        tally.feed(#"{"type":"message","id":"u","message":{"role":"user","content":[{"type":"text","text":"Fix the login\nplease"}]}}"#, agent: "pi")
        tally.feed(#"{"type":"message","id":"v","message":{"role":"user","content":"And the logout"}}"#, agent: "pi")
        XCTAssertEqual(tally.title, "Fix the login")
        tally.feed(#"{"type":"session_info","id":"n","name":"My chat"}"#, agent: "pi")
        XCTAssertEqual(tally.title, "My chat")
        tally.feed(#"{"type":"session_info","id":"o","name":""}"#, agent: "pi")
        XCTAssertEqual(tally.title, "Fix the login")
    }

    func testTimeline() throws {
        var feed = TimelineFeed(agent: .omp)
        feed.feed(chunk: Data((lines.joined(separator: "\n") + "\n").utf8))
        XCTAssertEqual(feed.entries.map(\.kind), ["user", "tool"])
        XCTAssertEqual(feed.model, "gemini-4-neon")
        let edit = try XCTUnwrap(feed.entries.last)
        XCTAssertEqual([edit.lead, edit.subject, edit.status], ["Edited", "w/a.txt", "ok"])
        XCTAssertEqual([edit.additions, edit.deletions], [1, 1])
    }

    func testTerminalTitles() {
        func topic(_ raw: String, cwd: String = "/r/perch") -> String { PiTitle.topic(TitleParser.parse(raw).topic, cwd: cwd) }
        for raw in ["π >", "π > perch", "π: perch", "π - perch", "π"] { XCTAssertEqual(topic(raw), "", raw) }
        XCTAssertEqual(topic("π: 📝 NOTES: Edit a.txt"), "Edit a.txt")
        XCTAssertEqual(topic("π: 🌐 AGENT: Make the 0.3 release"), "Make the 0.3 release")
        XCTAssertEqual(topic("π: 🛠️ CI FIXES: Build: retry"), "Build: retry")
        for kept in ["API: Fix login", "🌐 Agent: Fix login", "🌐 Fix login", "修 API: x", "🌐 AGENT: "] {
            XCTAssertEqual(PiTitle.withoutLabel(kept), kept)
        }
        XCTAssertEqual(topic("π - My chat - perch"), "My chat")
        XCTAssertEqual(topic("⠋ π: Fix login"), "Fix login")
        XCTAssertEqual(topic("πthon notes"), "πthon notes")
        XCTAssertEqual(TitleParser.parse("OC | New session - 2026-12-29T06:50:57.392…").topic, "")
        XCTAssertEqual(TitleParser.parse("OC | New sessions page").topic, "New sessions page")
    }

    func testLaunch() {
        let added = ["--plugin-dir", "/p", "--append-system-prompt", "/i.md"]
        XCTAssertEqual(AgentMCPLaunch.omp(userArgs: ["--continue"], pluginDir: "/p", instructionsFile: "/i.md"), added + ["--continue"])
        XCTAssertEqual(AgentMCPLaunch.omp(userArgs: ["--append-system-prompt=x"], pluginDir: "/p", instructionsFile: "/i.md"),
                       ["--plugin-dir", "/p", "--append-system-prompt=x"])
        for args in [["-p", "hi"], ["models"], ["--mode=rpc"], ["--no-tools"], ["--only-mcp", "x"]] {
            XCTAssertNil(AgentMCPLaunch.omp(userArgs: args, pluginDir: "/p", instructionsFile: nil), args.joined(separator: " "))
        }
        let plugin = AgentMCPLaunch.ompPlugin(servers: [MCPServer(name: "agterm", command: "node", args: ["x"], env: ["A": "1"])])
        XCTAssertEqual(plugin[".mcp.json"], #"{"mcpServers":{"agterm":{"args":["x"],"command":"node","env":{"A":"1"}}}}"#)
        XCTAssertNotNil(plugin[".claude-plugin/plugin.json"])
        XCTAssertEqual(AgentKind.named("omp")?.bypassingPermissions(["fix"]), ["--auto-approve", "fix"])
        XCTAssertNil(AgentKind.named("omp")?.bypassingPermissions(["--approval-mode", "write"]))
    }

    func testResume() {
        func line(_ argv: [String], _ file: String? = nil) -> String? {
            AgentResume.continueCommandLine(agent: "omp", argv: argv, conversation: file)
        }
        XCTAssertEqual(line(["omp", "fix it"], "/s/a.jsonl"), "command omp --session /s/a.jsonl")
        XCTAssertEqual(line(["omp", "--profile", "work"], "/s/a.jsonl"), "command omp --session /s/a.jsonl --profile work")
        XCTAssertEqual(line(["omp"]), "command omp --continue")
        XCTAssertNil(line(["omp", "--no-session"]))
        XCTAssertNil(line(["omp", "-p", "hi"]))
    }

    func testInputBox() {
        func read(_ lines: [String], x: Int, y: Int) -> InputBox {
            InputBox.read(lines.map { .init(text: Array($0), dim: $0.map { _ in false }) }, x: x, y: y, agent: "omp")
        }
        let rule = "────────────────────────────────", hint = "⇧⇥ to change thinking effort"
        XCTAssertEqual(read([rule, "❯                    " + hint, rule], x: 2, y: 1), .empty)
        XCTAssertEqual(read([rule, "❯ hello", rule], x: 7, y: 1), .draft)
        XCTAssertEqual(read([rule, "❯ hello", rule], x: 2, y: 1), .draft, "cursor moved to the start")
        XCTAssertEqual(read([rule, "❯ ", "  lines", rule], x: 2, y: 1), .draft)
        XCTAssertEqual(read([rule, "❯ hello", "  lines", rule], x: 7, y: 2), .cutOff)
        let top = "╭── π > Gemini 4 Neon ───────────╮"
        XCTAssertEqual(read([top, "╰─                       " + hint + " ─╯", ""], x: 3, y: 1), .empty)
        XCTAssertEqual(read([top, "╰─ hello there      ─╯", ""], x: 14, y: 1), .draft)
        XCTAssertEqual(read([top, "│  hello      │", "╰─            ─╯"], x: 3, y: 2), .cutOff)
        // Its questions: Enter would pick an answer.
        XCTAssertEqual(read(["╭─ Allow tool: bash ───╮", "❯ Approve", "  Deny"], x: 0, y: 1), .draft)
        XCTAssertNil(DraftKeys.of("omp"), "⌃S opens its Agent Hub")
    }
}

final class OmpEditTests: XCTestCase {
    func testAnEditNamesItsFilesInTheResult() {
        var feed = TimelineFeed(agent: .omp)
        feed.feed(chunk: Data((#"{"type":"message","id":"1","message":{"role":"assistant","content":[{"type":"toolCall","id":"c","name":"edit","arguments":{"input":"…"}}]}}"# + "\n"
            + #"{"type":"message","id":"2","parentId":"1","message":{"role":"toolResult","toolCallId":"c","content":[],"details":{"editedPaths":["src/x.rs","y.rs","z.rs"],"diff":"-2|two\n+2|TWO"}}}"# + "\n").utf8))
        XCTAssertEqual(feed.entries.first?.subject, "src/x.rs and 2 more")
        XCTAssertEqual(feed.entries.first?.additions, 1)
    }

    func testThePackageRunByBunIsOmp() {
        XCTAssertEqual(AgentCatalog.agent(argv: ["bun", "/x/node_modules/@oh-my-pi/pi-coding-agent/dist/cli.js"]), "omp")
        XCTAssertEqual(AgentCatalog.agent(argv: ["node", "/x/node_modules/@mariozechner/pi-coding-agent/dist/cli.js"]), "pi")
    }
}

/// Every call in these tests says what it cost.
func noPrices() throws -> PriceCatalog {
    try PriceCatalog(openRouterJSON: Data(#"{"data":[{"id":"x/y","pricing":{"prompt":"0.000001","completion":"0.000001"}}]}"#.utf8))
}
