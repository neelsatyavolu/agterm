import XCTest
@testable import AgTermCore

/// Shapes recorded from OpenCode 2.6.7, which has other records and flags than version 1.
final class OpenCode2Tests: XCTestCase {
    func testTally() throws {
        var tally = AgentTally()
        tally.add(openCode: "m", #"{"model":{"id":"gemini-4-neon","providerID":"google"},"cost":0.5,"tokens":{"input":100,"output":20,"reasoning":7,"cache":{"read":40,"write":0}},"content":[]}"#)
        XCTAssertEqual(tally.model, "gemini-4-neon")
        XCTAssertEqual(tally.tokens, 127)
        XCTAssertEqual(try tally.cost(noPrices()).usd, 0.5, accuracy: 0.0001)
    }

    func testTimeline() {
        func part(_ id: String, _ data: String, role: String = "assistant", error: String = "") -> OpenCodePart {
            OpenCodePart(message: "m" + id, role: role, created: 1, model: role == "user" ? "" : "gemini-4-neon", error: error, id: id, data: data)
        }
        var feed = TimelineFeed(agent: .opencode)
        feed.load(openCode: [
            part("1", #"{"type":"text","text":"Fix it"}"#, role: "user"),
            part("2", #"{"type":"tool","name":"shell","state":{"status":"completed","input":{"command":"ls"},"content":[{"type":"text","text":"a.txt"}]},"time":{"created":5,"completed":9}}"#),
            part("3", #"{"type":"tool","name":"edit","state":{"status":"completed","input":{"path":"/w/a.txt","oldString":"two","newString":"TWO"},"content":[]},"time":{"created":10}}"#),
            part("4", #"{"type":"tool","name":"read","state":{"status":"error","input":{"path":"/w/b.txt"},"error":{"type":"tool.execution","message":"No such file"}},"time":{"created":11}}"#),
            part("5", #"{"type":"tool","name":"execute","state":{"status":"running","input":{"code":"await tools.agterm.agterm_status()"}},"time":{"created":12}}"#),
            part("6", "", error: "Token refresh failed: 401"),
        ])
        XCTAssertEqual(feed.entries.map(\.kind), ["user", "tool", "tool", "tool", "tool", "assistant"])
        XCTAssertEqual(feed.entries.compactMap(\.lead), ["Ran", "Edited", "Read", "Code"])
        XCTAssertEqual(feed.entries.compactMap(\.subject), ["ls", "w/a.txt", "w/b.txt", "await tools.agterm.agterm_status()"])
        XCTAssertEqual(feed.entries.compactMap(\.status), ["ok", "ok", "error", "running"])
        XCTAssertEqual([feed.entries[1].body, feed.entries[3].body], ["a.txt", "No such file"])
        XCTAssertEqual([feed.entries[1].ts, feed.entries[1].endTs], [5, 9])
        XCTAssertEqual([feed.entries[2].additions, feed.entries[2].deletions], [1, 1])
        XCTAssertEqual(feed.entries.last?.text, "OpenCode stopped: Token refresh failed: 401")
    }

    func testAServerForEachTab() {
        XCTAssertEqual(AgentMCPLaunch.openCode(userArgs: ["-c"], majorVersion: 2), ["--standalone", "-c"])
        XCTAssertNil(AgentMCPLaunch.openCode(userArgs: [], majorVersion: 1))
        for args in [["--standalone"], ["--server", "http://x"], ["--server=http://x"], ["pair"], ["run", "hi"], ["--version"]] {
            XCTAssertNil(AgentMCPLaunch.openCode(userArgs: args, majorVersion: 2), args.joined(separator: " "))
        }
        XCTAssertEqual(["opencode v2.6.7\n", "1.19.6", "v24.1.0", ""].map(AgentMCPLaunch.majorVersion), [2, 1, 24, 0])
    }

    func testAFirstMessageOnTheCommandLineStillResumes() {
        XCTAssertEqual(AgentResume.continueCommandLine(agent: "opencode", argv: ["opencode", "--prompt", "hi"], conversation: "ses_1a2B3c"),
                       "command opencode --session ses_1a2B3c")
    }

    func testPermissionBox() {
        let screen = ["  ┃", "  ┃  △ Permission required", "  ┃    → Edit a.txt", "  ┃", "  ┃  2 - two", "  ┃  2 + TWO", "  ┃",
                      "  ┃   Allow once   Always allow   Reject        ctrl+f fullscreen  ⇆ select  enter confirm", "  ┃"]
        XCTAssertTrue(PermissionPrompt.isVisible(screen))
        XCTAssertEqual(PermissionPrompt.summary(screen), "Edit a.txt")
    }

    func testInputBox() {
        func read(_ box: [String], x: Int, y: Int) -> InputBox {
            let lines = box + ["  ┃  Build · Gemini 4 Neon", "  ╹▀▀▀▀▀▀"]
            return InputBox.read(lines.map { .init(text: Array($0), dim: $0.map { _ in false }) }, x: x, y: y, agent: "opencode")
        }
        XCTAssertEqual(read(["  ┃", "  ┃", "  ┃"], x: 5, y: 1), .empty)
        XCTAssertEqual(read(["  ┃", "  ┃  Ask anything... \"Fix broken tests\"", "  ┃"], x: 5, y: 1), .empty)
        XCTAssertEqual(read(["  ┃", "  ┃  hello", "  ┃"], x: 10, y: 1), .draft)
        XCTAssertEqual(read(["  ┃", "  ┃  hello", "  ┃"], x: 5, y: 1), .draft)
        XCTAssertEqual(read(["  ┃", "  ┃  hello", "  ┃  you", "  ┃"], x: 5, y: 2), .draft)
        XCTAssertEqual(read(["  Search", "  ┃", "  ┃"], x: 5, y: 0), .unknown)
    }
}
