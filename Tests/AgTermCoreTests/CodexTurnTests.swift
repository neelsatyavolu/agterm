import AgTermCore
import XCTest

final class CodexTurnTests: XCTestCase {
    private func event(_ type: String) -> String {
        #"{"timestamp":"2026-12-18T18:35:16.000Z","type":"event_msg","payload":{"type":"\#(type)","turn_id":"t1"}}"#
    }
    private let message = #"{"timestamp":"2026-12-18T18:35:20.000Z","type":"response_item","payload":{"type":"message","role":"assistant"}}"#

    func testTurnInProgress() {
        let tail = [event("task_started"), message, event("token_count")].joined(separator: "\n")
        XCTAssertEqual(CodexTurn.busy(tail: tail), true)
    }

    func testTurnCompleteIsIdle() {
        let tail = [event("task_started"), message, event("task_complete"), event("token_count")].joined(separator: "\n")
        XCTAssertEqual(CodexTurn.busy(tail: tail), false)
    }

    func testInterruptedTurnIsIdle() {
        XCTAssertEqual(CodexTurn.busy(tail: [event("task_started"), event("turn_aborted")].joined(separator: "\n")), false)
    }

    func testNextTurnIsBusyAgain() {
        let tail = [event("task_started"), event("task_complete"), event("task_started")].joined(separator: "\n")
        XCTAssertEqual(CodexTurn.busy(tail: tail), true)
    }

    /// A tail cut mid-line, or a rollout with only its session header, says nothing.
    func testNoTurnEventIsUnknown() {
        XCTAssertNil(CodexTurn.busy(tail: #"{"type":"session_meta","payload":{"id":"x"}}"#))
        XCTAssertNil(CodexTurn.busy(tail: #"ype":"task_started"}}"#))
        XCTAssertNil(CodexTurn.busy(tail: ""))
    }

    /// A message that quotes an event name isn't the event.
    func testQuotedEventNameInMessageIgnored() {
        let quoting = #"{"type":"response_item","payload":{"type":"message","text":"\"event_msg\" task_started"}}"#
        XCTAssertEqual(CodexTurn.busy(tail: [event("task_complete"), quoting].joined(separator: "\n")), false)
    }

    func testReadsRolloutFile() throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("rollout-\(UUID().uuidString).jsonl")
        defer { try? FileManager.default.removeItem(at: url) }
        let filler = String(repeating: message + "\n", count: CodexTurn.tailBytes / message.count + 10)
        try (event("task_complete") + "\n" + filler + event("task_started") + "\n").write(to: url, atomically: true, encoding: .utf8)
        XCTAssertEqual(CodexTurn.busy(rolloutAt: url.path), true)
        XCTAssertNil(CodexTurn.busy(rolloutAt: url.path + ".missing"))
    }
}
