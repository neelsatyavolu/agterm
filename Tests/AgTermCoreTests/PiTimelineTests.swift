import XCTest
@testable import AgTermCore

final class PiTimelineTests: XCTestCase {
    private func data(_ lines: String...) -> Data { Data((lines.joined(separator: "\n") + "\n").utf8) }

    func testTranscriptPairsResultsAndTracksCurrentBranch() throws {
        var feed = TimelineFeed(agent: .pi)
        feed.feed(chunk: data(
            #"{"type":"session","id":"session"}"#,
            #"{"type":"model_change","parentId":null,"id":"m","modelId":"first"}"#,
            #"{"type":"thinking_level_change","id":"e","parentId":"m","thinkingLevel":"high"}"#,
            #"{"type":"message","id":"u","parentId":"e","message":{"role":"user","content":[{"type":"text","text":"Fix it"},{"type":"image","data":"not displayed"}]}}"#,
            #"{"type":"message","id":"a","parentId":"u","message":{"role":"assistant","model":"second","timestamp":123,"usage":{"input":5,"cacheRead":4,"cacheWrite":3,"output":2},"content":[{"type":"thinking","thinking":"Look first"},{"type":"toolCall","name":"edit","arguments":{"path":"app/file"},"id":"t"}]}}"#
        ))
        XCTAssertEqual(feed.entries.map(\.kind), ["user", "thinking", "tool"])
        XCTAssertEqual(feed.entries.first?.text, "Fix it\n[Image]")
        XCTAssertEqual(feed.entries.last?.status, "running")
        XCTAssertEqual(feed.contextUsed, 14)
        XCTAssertEqual(feed.model, "second")
        XCTAssertEqual(feed.effort, "high")
        feed.feed(chunk: data(#"{"type":"message","id":"r","parentId":"a","message":{"role":"toolResult","toolCallId":"t","timestamp":124,"details":{"patch":"@@ -1 +1 @@\n-before\n+after\n"}}}"#))
        let tool = try XCTUnwrap(feed.entries.last)
        XCTAssertEqual(tool.status, "ok")
        XCTAssertEqual(tool.additions, 1)
        XCTAssertEqual(tool.deletions, 1)
        XCTAssertEqual(tool.ts, 123)
        XCTAssertEqual(tool.endTs, 124)
        feed.feed(chunk: data(#"{"type":"message","id":"b","parentId":"u","message":{"role":"assistant","content":[{"type":"text","text":"Alternate answer"}],"usage":{"totalTokens":42}}}"#))
        XCTAssertEqual(feed.entries.map(\.kind), ["user", "assistant"])
        XCTAssertEqual(feed.contextUsed, 42)
        XCTAssertEqual(feed.model, "first")
        XCTAssertNoThrow(try RemoteTimeline.assertRenderable(feed.entries))
        feed.feed(chunk: data(#"{"type":"compaction","id":"c","parentId":"b","tokensBefore":42}"#))
        XCTAssertNil(feed.contextUsed)
        feed.feed(chunk: data(#"{"type":"message","id":"d","parentId":"r","message":{"role":"assistant","stopReason":"aborted"}}"#))
        XCTAssertEqual(feed.entries.map(\.kind), ["user", "thinking", "tool", "interrupted"])
        XCTAssertEqual(feed.entries[2], tool)
    }

    func testBranchCanJumpToAnEntryBeforeTheTail() throws {
        let header = data(#"{"type":"message","id":"u","parentId":null,"message":{"role":"user","content":"Original"}}"#)
        let tail = data(#"{"type":"message","id":"a","parentId":"u","message":{"role":"assistant","content":"First"}}"#)
        let branch = data(#"{"type":"message","id":"b","parentId":"u","message":{"role":"assistant","content":"Second"}}"#)
        let file = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try (header + tail + branch).write(to: file)
        defer { try? FileManager.default.removeItem(at: file) }
        var feed = TimelineFeed(agent: .pi, offset: header.count)
        feed.feed(chunk: tail)
        feed.recoverPiBranch(in: file)
        XCTAssertEqual(feed.startOffset, header.count)
        feed.feed(chunk: branch)
        feed.recoverPiBranch(in: file)
        XCTAssertEqual(feed.entries.compactMap(\.text), ["Original", "Second"])
        XCTAssertEqual(feed.offset, header.count + tail.count + branch.count)
    }

    func testFailedToolAndExtensionVisibility() {
        var feed = TimelineFeed(agent: .pi)
        feed.feed(chunk: data(
            #"{"type":"custom","data":"hidden"}"#,
            #"{"type":"custom_message","display":false,"content":"hidden"}"#,
            #"{"type":"custom_message","display":true,"content":"notice"}"#,
            #"{"type":"message","message":{"role":"assistant","content":[{"type":"toolCall","id":"t","name":"write","arguments":{"path":"a.txt","content":"x"}}]}}"#,
            #"{"type":"message","message":{"role":"toolResult","toolCallId":"t","isError":true,"content":[{"type":"text","text":"failed"}]}}"#,
            #"{"type":"message","message":{"role":"assistant","stopReason":"error","errorMessage":"Unavailable"}}"#
        ))
        XCTAssertEqual(feed.entries.map(\.kind), ["assistant", "tool", "assistant"])
        XCTAssertEqual(feed.entries.first?.text, "notice")
        XCTAssertEqual(feed.entries.last?.text, "Unavailable")
        XCTAssertNil(feed.entries[1].additions)
        XCTAssertEqual(feed.entries[1].body, "failed")
        XCTAssertEqual(feed.entries[1].status, "error")
    }
}
