import XCTest
@testable import AgTermCore

/// Rows of the agents found through their records, from lines shaped like the real files.
final class RecordTimelineTests: XCTestCase {
    private func feed(_ agent: TimelineFeed.Agent, _ lines: String...) -> TimelineFeed {
        var feed = TimelineFeed(agent: agent)
        // A line at a time, as it grows.
        for line in lines { feed.feed(chunk: Data((line + "\n").utf8)) }
        XCTAssertNoThrow(try RemoteTimeline.assertRenderable(feed.entries))
        XCTAssertEqual(Set(feed.entries.map(\.id)).count, feed.entries.count, "ids are unique")
        return feed
    }

    private func rows(_ feed: TimelineFeed) -> [String] {
        feed.entries.map { $0.kind == "tool" ? "\($0.lead ?? "") \($0.subject ?? "") \($0.status ?? "")" : "\($0.kind): \($0.text ?? "")" }
    }

    func testDroid() {
        let feed = feed(.droid,
            #"{"type":"session_start","id":"s","cwd":"/r"}"#,
            #"{"type":"message","id":"a","timestamp":"2026-04-19T06:31:16.584Z","message":{"role":"user","content":[{"type":"text","text":"<system-reminder>\nrules</system-reminder>"},{"type":"text","text":"fix it"}]}}"#,
            #"{"type":"message","id":"b","message":{"role":"assistant","content":[{"type":"text","text":"On it"},{"type":"tool_use","id":"t1","name":"Execute","input":{"command":"ls"}},{"type":"tool_use","id":"t2","name":"Edit","input":{"file_path":"/r/a.txt","old_str":"x","new_str":"y\nz"}},{"type":"tool_use","id":"t3","name":"firecrawl___scrape","input":{"url":"https://a.b"}}]}}"#,
            #"{"type":"message","id":"c","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","is_error":false,"content":"a.txt"},{"type":"tool_result","tool_use_id":"t2","is_error":true,"content":"no match"}]}}"#)
        XCTAssertEqual(rows(feed), ["user: fix it", "assistant: On it", "Ran ls ok", "Edited r/a.txt error", "MCP https://a.b running"])
        XCTAssertEqual(feed.entries[2].body, "a.txt")
        XCTAssertGreaterThan(feed.entries[0].ts, 0)
    }

    func testGeminiReplacesAMessageItWritesAgainAndRewinds() {
        let user = #"{"id":"u","timestamp":"2026-10-16T18:55:53.583Z","type":"user","content":[{"text":"look"}]}"#
        let reply = { (tools: String) in #"{"id":"g","type":"gemini","content":"Looking","thoughts":[{"subject":"Plan","description":"Think first"}],"model":"gemini-3-pro","toolCalls":["# + tools + "]}" }
        let running = #"{"id":"t","name":"run_shell_command","args":{"command":"ls"},"status":"executing"}"#
        let done = #"{"id":"t","name":"run_shell_command","args":{"command":"ls"},"status":"success","result":[{"functionResponse":{"id":"t","response":{"output":"a.txt"}}}]}"#
        let context = #"{"$set":{"messages":[{"id":"c","type":"user","content":[{"text":"<session_context>\nToday"}]}]}}"#
        let live = feed(.gemini, #"{"sessionId":"s","projectHash":"p"}"#, context, user, reply(running))
        XCTAssertEqual(rows(live), ["user: look", "thinking: Think first", "assistant: Looking", "Ran ls running"])
        let finished = feed(.gemini, user, reply(running), reply(done), #"{"id":"i","type":"info","content":"Update successful!"}"#)
        XCTAssertEqual(rows(finished).last, "Ran ls ok")
        XCTAssertEqual(finished.entries.last?.body, "a.txt")
        XCTAssertEqual(finished.model, "gemini-3-pro")
        XCTAssertEqual(rows(feed(.gemini, user, reply(done), #"{"$rewindTo":"g"}"#)), ["user: look"])
    }

    func testKimi() {
        let ask = #"{"type":"context.append_message","message":{"role":"user","content":[{"type":"text","text":"hello"}],"toolCalls":[],"origin":{"kind":"user"},"id":"m1"},"time":1}"#
        let feed = feed(.kimi,
            #"{"type":"turn.prompt","input":[{"type":"text","text":"hello"}],"time":1}"#, ask,
            #"{"type":"context.append_message","message":{"role":"user","content":[{"type":"text","text":"skills"}],"origin":{"kind":"injection"},"id":"m2"},"time":1}"#,
            #"{"type":"llm.request","model":"kimi-for-coding","time":2}"#,
            #"{"type":"context.append_loop_event","event":{"type":"content.part","uuid":"p1","part":{"type":"think","think":"greet"}},"time":2}"#,
            #"{"type":"context.append_loop_event","event":{"type":"content.part","uuid":"p2","part":{"type":"text","text":"Hi"}},"time":3}"#,
            #"{"type":"context.append_loop_event","event":{"type":"tool.call","uuid":"c1","toolCallId":"t","name":"Read","args":{"path":"/r/a.txt"}},"time":4}"#,
            #"{"type":"context.append_loop_event","event":{"type":"tool.result","parentUuid":"c1","toolCallId":"t","result":{"output":[{"type":"text","text":"one"}]}},"time":5}"#)
        XCTAssertEqual(rows(feed), ["user: hello", "thinking: greet", "assistant: Hi", "Read r/a.txt ok"])
        XCTAssertEqual(feed.entries.last?.body, "one")
        XCTAssertEqual(feed.model, "kimi-for-coding")
        XCTAssertEqual(rows(self.feed(.kimi, ask, ask.replacingOccurrences(of: "m1", with: "m3"), #"{"type":"context.undo","count":1}"#)), ["user: hello"])
    }

    func testCursorShowsWhatYouTyped() {
        let feed = feed(.cursor,
            #"{"role":"user","message":{"content":[{"type":"text","text":"<timestamp>Monday</timestamp>\n<user_query>\nfix it\n</user_query>"}]}}"#,
            #"{"role":"assistant","message":{"content":[{"type":"text","text":"[REDACTED]"},{"type":"tool_use","name":"StrReplace","input":{"path":"/r/a.txt","old_string":"x","new_string":"y"}},{"type":"tool_use","name":"Write","input":{"path":"/r/b.txt","contents":"one\ntwo"}}]}}"#)
        XCTAssertEqual(rows(feed), ["user: fix it", "Edited r/a.txt ok", "Wrote r/b.txt ok"])
        XCTAssertEqual(feed.entries.last?.additions, 2)
    }

    func testAiderShowsTheLatestRun() {
        let feed = feed(.aider, "# aider chat started at 2026-03-25 00:00:00", "#### old", "", "# aider chat started at 2026-03-26 00:26:33", "",
                        "> Aider v0.86.2", "", "#### add a", "#### test", "", "Here it is:", "", "```", "x", "```", "> Tokens: 1k sent", "", "#### thanks")
        XCTAssertEqual(rows(feed), ["user: add a\ntest", "assistant: Here it is:\n\n```\nx\n```", "user: thanks"])
    }

    func testOpenCode() {
        var feed = TimelineFeed(agent: .opencode)
        feed.load(openCode: [
            OpenCodePart(message: "m1", role: "user", created: 1, id: "p1", data: #"{"type":"text","text":"fix it"}"#),
            OpenCodePart(message: "m1", role: "user", created: 1, id: "p2", data: #"{"type":"text","synthetic":true,"text":"file contents"}"#),
            OpenCodePart(message: "m2", role: "assistant", created: 2, model: "gpt-5.5", error: "Rate limited", id: "p3", data: #"{"type":"reasoning","text":"hm"}"#),
            OpenCodePart(message: "m2", role: "assistant", created: 2, model: "gpt-5.5", error: "Rate limited", id: "p4", data: #"{"type":"tool","tool":"bash","callID":"c","state":{"status":"completed","input":{"command":"ls"},"output":"a.txt","time":{"start":3,"end":9}}}"#),
            OpenCodePart(message: "m2", role: "assistant", created: 2, model: "gpt-5.5", error: "Rate limited", id: "p5", data: #"{"type":"tool","tool":"apply_patch","state":{"status":"running","input":{"patchText":"*** Begin Patch\n@@\n-a\n+b\n*** End Patch"}}}"#),
        ])
        XCTAssertEqual(rows(feed), ["user: fix it", "thinking: hm", "Ran ls ok", "Edited  running", "assistant: OpenCode stopped: Rate limited"])
        XCTAssertEqual(feed.entries[2].endTs, 9)
        XCTAssertEqual(feed.entries[3].additions, 1)
        XCTAssertEqual(feed.model, "gpt-5.5")
    }

    func testClineAndAuggieDocuments() {
        var cline = TimelineFeed(agent: .cline)
        cline.load(document: Data(#"{"messages":[{"id":"a","role":"user","content":[{"type":"text","text":"<user_input mode=\"act\">hello</user_input>"}],"ts":1},{"id":"b","role":"assistant","content":[{"type":"text","text":"Hi"},{"type":"tool_use","id":"t","name":"run_commands","input":{"commands":["ls","pwd"]}}],"ts":2,"modelInfo":{"id":"gpt-5.6-luna"}},{"id":"c","role":"user","content":[{"type":"tool_result","tool_use_id":"t","content":"/r"}],"ts":3}]}"#.utf8))
        XCTAssertEqual(rows(cline), ["user: hello", "assistant: Hi", "Ran ls pwd ok"])
        XCTAssertEqual(cline.model, "gpt-5.6-luna")

        var auggie = TimelineFeed(agent: .auggie)
        auggie.load(document: Data(#"{"chatHistory":[{"exchange":{"request_message":"fix it","response_text":"Sure","request_nodes":[],"response_nodes":[{"type":5,"tool_use":{"tool_use_id":"t","tool_name":"launch-process","input_json":"{\"command\":\"ls\"}"}},{"type":0,"tool_use":null}],"model_id":"claude-opus-5-5"},"finishedAt":"2026-10-25T23:30:57.779Z"},{"exchange":{"request_message":"","response_text":"Done","request_nodes":[{"type":1,"tool_result_node":{"tool_use_id":"t","content":"a.txt","is_error":false}}],"response_nodes":[]}}]}"#.utf8))
        XCTAssertEqual(rows(auggie), ["user: fix it", "assistant: Sure", "Ran ls ok", "assistant: Done"])
    }
}
