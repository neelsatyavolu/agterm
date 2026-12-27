import AgTermCore
import XCTest

final class PiSessionsTests: XCTestCase {
    private let home = FileManager.default.temporaryDirectory.resolvingSymlinksInPath().appendingPathComponent(UUID().uuidString)
    private var project: URL { home.appendingPathComponent("some project") }
    private var target: AgentConversation.Target { .init(agent: "pi", cwd: project.path, since: .distantPast, argv: ["pi"]) }

    override func tearDownWithError() throws {
        if FileManager.default.fileExists(atPath: home.path) { try FileManager.default.removeItem(at: home) }
    }

    @discardableResult private func write(_ file: URL, _ contents: String) throws -> URL {
        try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        try (contents + "\n").write(to: file, atomically: true, encoding: .utf8)
        return file
    }

    private func header(_ id: String) -> String {
        #"{"type":"session","version":3,"id":"\#(id)","cwd":"\#(project.path)"}"#
    }

    func testSessionPathsAndPriority() throws {
        let store = PiSessions(home: home, agentDir: "~/custom agent")
        let encoded = "--" + project.path.dropFirst().replacingOccurrences(of: "/", with: "-") + "--"
        let file = try write(home.appendingPathComponent("custom agent/sessions/\(encoded)/default.jsonl"), header("default"))
        XCTAssertEqual(store.conversation(for: target)?.id, file.path)
        try write(home.appendingPathComponent("custom agent/settings.json"), #"{"sessionDir":"~/global"}"#)
        let global = try write(home.appendingPathComponent("global/g.jsonl"), header("global"))
        XCTAssertEqual(store.conversation(for: target)?.id, global.path)
        try write(project.appendingPathComponent(".pi/settings.json"), #"{"sessionDir":"local"}"#)
        let local = try write(project.appendingPathComponent("local/a.jsonl"), header("local"))
        XCTAssertEqual(store.conversation(for: target)?.id, local.path)
        var run = target
        run.argv += ["--session-dir", "history"]
        let custom = try write(project.appendingPathComponent("history/custom.jsonl"), header("custom"))
        try write(project.appendingPathComponent("history/wrong.jsonl"), #"{"type":"session","id":"wrong","cwd":"/elsewhere"}"#)
        XCTAssertEqual(store.conversation(for: run)?.id, custom.path)
        run.argv += ["--session", "loc"]
        XCTAssertNil(store.conversation(for: run))
        run.argv[run.argv.count - 1] = "cus"
        run.since = .distantFuture
        XCTAssertEqual(store.conversation(for: run)?.id, custom.path)
        run.piSessionFile = local.path
        XCTAssertEqual(store.conversation(for: run)?.id, local.path)
        run.taken = [local.path]
        XCTAssertNil(store.conversation(for: run))
    }

    func testExplicitAndTemporarySessions() throws {
        let store = PiSessions(home: home, agentDir: nil)
        let file = try write(project.appendingPathComponent("my_chat.jsonl"), header("uuid"))
        var run = target
        run.argv += ["--session", "my_chat.jsonl"]
        XCTAssertEqual(store.conversation(for: run)?.id, file.path)
        run.argv += ["--no-session"]
        XCTAssertNil(store.conversation(for: run))
        run.argv = ["pi", "--fork", file.path, "--session-dir", project.path]
        XCTAssertNil(store.conversation(for: run), "a fork must not take the source's figures")
        run.since = .distantFuture
        run.argv = ["pi", "-c", "--session-dir", project.path]
        XCTAssertEqual(store.conversation(for: run)?.id, file.path)
        run.piSessionFile = try write(project.appendingPathComponent("other.jsonl"), #"{"id":"not-a-session"}"#).path
        XCTAssertNil(store.conversation(for: run))
    }

    func testResumeExactFileAndCustomDirectory() {
        let args = ["pi", "--session-dir", "path with spaces", "--session", "original.jsonl", "initial prompt"]
        XCTAssertEqual(AgentResume.continueCommandLine(agent: "pi", argv: args, conversation: "/tmp/my_chat;1.jsonl"),
                       #"command pi --session /tmp/my_chat\;1.jsonl --session-dir path\ with\ spaces"#)
        XCTAssertEqual(AgentResume.continueCommandLine(agent: "pi", argv: args),
                       #"command pi --session original.jsonl --session-dir path\ with\ spaces"#)
        XCTAssertNil(AgentResume.continueCommandLine(agent: "pi", argv: args, conversation: "/tmp/bad\nname.jsonl"))
        XCTAssertEqual(AgentResume.continueCommandLine(agent: "pi", argv: ["pi", "--mode", "text"]), "command pi --continue")
        XCTAssertNil(AgentResume.continueCommandLine(agent: "pi", argv: ["pi", "--no-session"]))
        XCTAssertNil(AgentResume.continueCommandLine(agent: "pi", argv: ["pi", "--mode", "rpc"]))
    }

    func testNumberedDiffAndCostBreakdown() {
        var tally = AgentTally()
        func feed(_ line: String) { tally.feed(line, agent: "pi") }
        feed(#"{"type":"model_change","modelId":"test-model"}"#)
        XCTAssertEqual(tally.model, "test-model")
        let message = #"{"type":"message","id":"a","message":{"role":"assistant","usage":{"input":8,"output":2,"cacheRead":4,"cacheWrite":3,"cost":{"input":0.01,"output":0.02,"cacheRead":0.03,"cacheWrite":0.04}}}}"#
        feed(message)
        feed(message)
        XCTAssertEqual(tally.tokens, 10)
        XCTAssertEqual(tally.cost(.builtIn).usd, 0.10, accuracy: 1e-9)
        let result = #"{"message":{"role":"toolResult","toolName":"edit","toolCallId":"a","details":{"diff":"  1 context\n- 2 old\n+ 2 new\n+ 3 \n  4 context"}}}"#
        feed(result)
        feed(result)
        feed(#"{"message":{"role":"toolResult","toolCallId":"b","isError":true,"details":{"diff":"+1 bad"}}}"#)
        XCTAssertEqual(tally.lines, LineChange(added: 2, removed: 1))
    }
}
