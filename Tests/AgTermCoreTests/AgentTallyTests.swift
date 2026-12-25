import XCTest
@testable import AgTermCore

final class AgentTallyTests: XCTestCase {
    private func read(_ agent: String, _ lines: String...) -> AgentTally {
        var tally = AgentTally()
        lines.forEach { tally.feed($0, agent: agent) }
        return tally
    }

    func testPiSaysWhatEachReplyCost() {
        let reply = #"{"type":"message","id":"a","message":{"role":"assistant","model":"grok-4.6","usage":{"input":100,"output":10,"cacheRead":640,"cacheWrite":0,"cost":{"total":0.25}}}}"#
        let tally = read("pi", #"{"type":"message","id":"u","message":{"role":"user"}}"#, reply, reply.replacingOccurrences(of: #""id":"a""#, with: #""id":"b""#))
        XCTAssertEqual(tally.cost(.builtIn).usd, 0.5, accuracy: 1e-9)
        XCTAssertFalse(tally.cost(.builtIn).incomplete)
        XCTAssertEqual([tally.tokens, tally.model == "grok-4.6" ? 1 : 0], [220, 1])
    }

    func testGeminiCountsAMessageWrittenAgainOnce() {
        let message = #"{"id":"m","type":"gemini","model":"claude-opus-5","tokens":{"input":1000,"output":10,"cached":400,"thoughts":5,"tool":7,"total":1022}}"#
        let tally = read("gemini", #"{"sessionId":"s","kind":"main"}"#, message, message, "{\"$set\":{\"messages\":[\(message)]}}")
        XCTAssertEqual(tally.tokens, 600 + 7 + 10 + 5)
        XCTAssertEqual(tally.cost(.builtIn).usd, (607 * 5 + 15 * 25 + 400 * 0.5) / 1e6, accuracy: 1e-9)
    }

    func testKimiAddsUpEachTurn() {
        let turn = #"{"type":"usage.record","model":"kimi-code/kimi-for-coding","usage":{"inputOther":10,"output":4,"inputCacheRead":17,"inputCacheCreation":0},"usageScope":"turn"}"#
        let tally = read("kimi", turn, #"{"type":"turn.ended"}"#, turn)
        XCTAssertEqual(tally.tokens, 28)
        XCTAssertEqual(tally.model, "kimi-for-coding")
        XCTAssertTrue(tally.cost(.builtIn).incomplete, "a plan model has no list price")
    }

    func testOpenCodeUsesItsOwnCostElseListPrices() {
        var tally = AgentTally()
        tally.add(openCode: "1", #"{"role":"assistant","modelID":"kimi-k2.6","cost":0.5,"tokens":{"total":110,"input":100,"output":10,"reasoning":0,"cache":{"read":0,"write":0}}}"#)
        // Signed in with a plan, OpenCode says zero. Its total shows the reasoning isn't in the output.
        tally.add(openCode: "2", #"{"role":"assistant","modelID":"claude-opus-5","cost":0,"tokens":{"total":1300,"input":1000,"output":100,"reasoning":200,"cache":{"read":0,"write":0}}}"#)
        XCTAssertEqual(tally.cost(.builtIn).usd, 0.5 + (1000 * 5 + 300 * 25) / 1e6, accuracy: 1e-9)
        // Older versions count it in the output.
        tally.add(openCode: "2", #"{"role":"assistant","modelID":"claude-opus-5","cost":0,"tokens":{"total":1100,"input":1000,"output":100,"reasoning":20,"cache":{"read":0,"write":0}}}"#)
        XCTAssertEqual(tally.tokens, 110 + 1100)
        // A reply that has only begun has nothing yet.
        tally.add(openCode: "3", #"{"role":"assistant","modelID":"x","cost":0,"tokens":{"input":0,"output":0,"reasoning":0,"cache":{"read":0,"write":0}}}"#)
        XCTAssertFalse(tally.cost(.builtIn).incomplete)
        XCTAssertEqual(tally.model, "claude-opus-5")
    }

    func testDroidTotalsArentPricedAsOneLongPrompt() {
        let tally = AgentTally(droid: #"{"model":"gpt-6.2-sol","tokenUsage":{"inputTokens":1000001,"outputTokens":1000,"cacheCreationTokens":0,"cacheReadTokens":2000000,"thinkingTokens":500}}"#)
        XCTAssertEqual(tally.tokens, 1_001_501)
        XCTAssertEqual(tally.cost(.builtIn).usd, (1_000_001 * 2 + 1500 * 10 + 2_000_000 * 0.1) / 1e6, accuracy: 1e-6)
        let custom = AgentTally(droid: #"{"model":"custom:GLM-5.1-[Z.AI-Coding-Plan]---Anthropic-0","tokenUsage":{"inputTokens":5,"outputTokens":1}}"#)
        XCTAssertEqual(custom.model, "GLM-5.1")
    }
}

final class AgentConversationTests: XCTestCase {
    /// Two tabs of one agent in one folder: Return in a tab starts its conversation.
    func testSharedFolderGoesByWhereReturnWasPressed() {
        func at(_ s: Double) -> Date { Date(timeIntervalSince1970: 1_000_000 + s) }
        func made(_ id: String, _ s: Double) -> AgentConversation { AgentConversation(id: id, created: at(s), changed: at(99), files: []) }
        func pick(_ all: [AgentConversation], _ mine: [Double], _ other: [Double]) -> String? {
            var target = AgentConversation.Target(agent: "pi", cwd: "/r", since: at(0))
            (target.returns, target.rivals) = (mine.map(at), [other.map(at)])
            return AgentConversation.pick(from: all, for: target)?.id
        }
        let first = [made("b", 20)], both = first + [made("a", 30)]
        XCTAssertNil(pick(first, [0, 30], [0, 20]))
        XCTAssertEqual(pick(first, [0, 20], [0, 30]), "b")
        XCTAssertEqual(pick(both, [0, 30], [0, 20]), "a")
        XCTAssertEqual(pick(both, [0, 20], [0, 30]), "b")
    }

    private let start = Date(timeIntervalSince1970: 1_000_000)

    private func made(_ id: String, _ created: Double, changed: Double? = nil, title: String = "") -> AgentConversation {
        AgentConversation(id: id, created: start + created, changed: start + (changed ?? created), files: [], title: title)
    }

    private func pick(_ all: [AgentConversation], argv: [String] = ["opencode"], title: String = "", taken: Set<String> = []) -> String? {
        AgentConversation.pick(from: all, for: .init(agent: "opencode", cwd: "/r", since: start, argv: argv, title: title, taken: taken))?.id
    }

    func testOnlyAConversationThisRunStarted() {
        XCTAssertNil(pick([made("old", -500, changed: -400), made("elsewhere", -500, changed: 50)]))
        XCTAssertEqual(pick([made("first", 5, changed: 90), made("new", 60)]), "new")
        XCTAssertEqual(pick([made("first", 5), made("new", 60)], taken: ["new"]), "first")
    }

    func testTheTitleTellsTwoTabsApart() {
        let all = [made("a", 5, changed: 20, title: "Fix the login bug on the settings page"), made("b", 9, changed: 90, title: "Write tests")]
        XCTAssertEqual(pick(all, title: "Fix the login bug..."), "a")
        XCTAssertEqual(pick(all, title: "Something else"), "b")
    }

    func testAResumedConversation() {
        let all = [made("ses_older1", -900, changed: 10), made("ses_newer1", -500, changed: -400)]
        XCTAssertEqual(pick(all, argv: ["opencode", "-c"]), "ses_older1")
        XCTAssertEqual(pick(all, argv: ["opencode", "--session", "ses_newer1"]), "ses_newer1")
        XCTAssertNil(pick([made("a", -900, changed: -800)], argv: ["opencode", "-c"]), "nothing yet")
        XCTAssertEqual(pick(all + [made("own", 30)], argv: ["opencode", "-c"]), "own", "after /new")
    }
}
