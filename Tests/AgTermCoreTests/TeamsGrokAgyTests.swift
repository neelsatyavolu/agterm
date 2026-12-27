import XCTest
@testable import AgTermCore

final class TeamsGrokAgyTests: XCTestCase {
    private typealias Proto = AgyTimelineTests

    private let usage = """
    {"session":{},"turns":[
     {"endedAt":"2026-12-25T10:59:59.5+00:00","inputTokens":100,"outputTokens":10,"cachedReadTokens":60,"cacheCreationTokens":5,"reasoningTokens":4,"costUsdTicks":20000000000,
      "modelUsage":{"grok-b":{"inputTokens":20,"outputTokens":2,"cachedReadTokens":0,"costUsdTicks":5000000000},
                    "grok-a":{"inputTokens":80,"outputTokens":8,"cachedReadTokens":60,"cacheCreationTokens":5,"reasoningTokens":4,"costUsdTicks":15000000000}}},
     {"endedAt":"2026-12-25T11:00:01+00:00","inputTokens":7,"outputTokens":1,"primaryModelId":"grok-a"},
     {"inputTokens":9}]}
    """

    func testGrokTurnsByHourAndModel() {
        var counted: Set<String> = []
        let events = GrokTranscript.turns(usage: usage, sessionID: "s", cwd: "/Users/me/app", counted: &counted)
        XCTAssertEqual(events.map(\.model), ["grok-a", "grok-b", "grok-a"])
        XCTAssertEqual(events.map(\.costUSD), [1.5, 0.5, 0])
        XCTAssertEqual(events.map(\.costIncomplete), [false, false, true], "a turn without a cost isn't free")
        XCTAssertEqual(events.map(\.isTurn), [true, false, true])
        XCTAssertEqual([events[0].tokensIn, events[0].cacheRead, events[0].cacheWrite, events[0].tokensOut, events[0].reasoning], [15, 60, 5, 8, 4])
        let buckets = TeamsAggregator.buckets(events: events, now: Date(timeIntervalSince1970: 1_900_000_000), timeZone: .gmt)
        XCTAssertEqual(Set(buckets.map(\.provider)), ["Grok"])
        XCTAssertEqual(Set(buckets.map(\.projectKey)), ["app"])
        XCTAssertEqual(buckets.filter { $0.hourUtc == "2026-12-25T10" }.reduce(0) { $0 + $1.costUsd }, 2, accuracy: 1e-9)
        XCTAssertEqual(buckets.reduce(0) { $0 + ($1.sessionsStarted ?? 0) }, 1)
    }

    func testAForkedGrokConversationsCopiedTurnsCountOnce() {
        var counted: Set<String> = []
        XCTAssertEqual(GrokTranscript.turns(usage: usage, sessionID: "s", cwd: "/a", counted: &counted).count, 3)
        XCTAssertEqual(GrokTranscript.turns(usage: usage, sessionID: "fork", cwd: "/a", counted: &counted), [])
        XCTAssertEqual(GrokTranscript.turns(usage: "not json", sessionID: "x", cwd: "/a", counted: &counted), [])
    }

    /// The fork is read first here: skipping the turns it copied mustn't hide them in their own conversation.
    func testTurnsFromBeforeTheTabStayWithTheirConversation() {
        var counted: Set<String> = []
        let forked = TeamsTime.date(micros: 1_798_196_400_000_000) // 2026-12-25 11:00:00
        XCTAssertEqual(GrokTranscript.turns(usage: usage, sessionID: "fork", cwd: "/a", since: forked, counted: &counted).map(\.tokensIn), [7])
        XCTAssertEqual(GrokTranscript.turns(usage: usage, sessionID: "s", cwd: "/a", counted: &counted).map(\.model), ["grok-a", "grok-b"])
    }

    func testGrokToolCalls() {
        func line(_ update: String, at: Int = 1_797_000_000) -> String { #"{"timestamp":\#(at),"params":{"update":\#(update)}}"# }
        func call(_ id: String, _ name: String, _ input: String = "{}") -> String {
            line(#"{"sessionUpdate":"tool_call","toolCallId":"\#(id)","title":"\#(name)","rawInput":\#(input),"_meta":{"x.ai/tool":{"name":"\#(name)"}}}"#)
        }
        func done(_ id: String, _ status: String) -> String { line(#"{"sessionUpdate":"tool_call_update","toolCallId":"\#(id)","status":"\#(status)"}"#) }
        let edit = #"{"file_path":"/a","old_string":"x","new_string":"y\nz"}"#
        var parser = GrokTranscript.Activity(sessionID: "s", cwd: "/a/app", model: "grok-a")
        for row in [line(#"{"sessionUpdate":"user_message_chunk","_meta":{"modelId":"grok-b"}}"#),
                    call("1", "search_replace", edit), done("1", "completed"), call("1", "search_replace", edit),
                    call("2", "search_replace", edit), done("2", "failed"), call("3", "use_tool"), call("4", "run_terminal_command"),
                    done("4", "in_progress"), line(#"{"sessionUpdate":"agent_message_chunk"}"#), "garbage"] { parser.feed(row) }
        let tools = parser.events.reduce(ToolTally()) { $0.adding($1.tools) }
        XCTAssertEqual(tools, ToolTally(bash: 1, edit: 2, mcp: 1, errors: 1, measured: 2, filesChanged: 1, linesAdded: 2, linesRemoved: 1))
        XCTAssertEqual(Set(parser.events.map(\.model)), ["grok-b"])
        XCTAssertEqual(parser.events.reduce(0) { $0 + $1.tokensIn + $1.tokensOut }, 0)
    }

    private func generation(_ model: String, input: Int, steps: [Int]) -> Data {
        // The step numbers are packed: one byte each while they're under 128.
        let packed = String(decoding: steps.map(UInt8.init), as: UTF8.self)
        return Proto.encode([.message(1, [.message(4, [.int(2, input), .int(3, 1)]), .text(19, model)]), .text(2, packed)])
    }

    func testAntigravityCallsGetTheirRepliesTimes() {
        let run = Proto.call("1", "run_command", #"{"CommandLine":"ls"}"#)
        var usage = AgyUsage()
        usage.add(steps: [Proto.user(0, "hi"), Proto.reply(1, calls: [run]), Proto.run(2, run, output: "ok"), Proto.reply(3, text: "done"),
                          Proto.user(4, "more"), Proto.reply(5, text: "ok")])
        usage.add(generation: 0, generation("gemini-x", input: 5, steps: [1, 2]))
        usage.add(generation: 1, generation("gemini-x", input: 6, steps: []))
        usage.add(generation: 2, generation("gemini-x", input: 7, steps: [3]))
        usage.add(generation: 3, generation("gemini-x", input: 8, steps: [5]))
        let events = usage.events(sessionID: "s", cwd: "/a/app", prices: .builtIn)
        XCTAssertEqual(events.map(\.tokensIn), [5, 6, 7, 8], "a call without steps still counts")
        XCTAssertEqual(events.map(\.isTurn), [true, false, false, true])
        XCTAssertEqual(events.map(\.toolCalls), [1, 0, 0, 0])
        XCTAssertEqual(events[0].tools.bash, 1)
        XCTAssertEqual(events[0].at, Date(timeIntervalSince1970: 1_001))
        XCTAssertTrue(events.allSatisfy { $0.provider == "Antigravity" && $0.projectKey == "app" && $0.costIncomplete })
        XCTAssertEqual(AgyUsage().events(sessionID: "s", cwd: "", prices: .builtIn), [])
    }

    func testAntigravityWorkspace() {
        XCTAssertEqual(AgyUsage.workspace(Proto.encode([.int(2, 1), .message(1, [.text(1, "file:///Users/me/my%20app")])])), "/Users/me/my app")
        XCTAssertNil(AgyUsage.workspace(Proto.encode([.int(2, 1)])))
    }
}
