@testable import AgTermSessionKit
import Foundation
import XCTest

final class CodexRolloutsTests: XCTestCase {
    /// Codex holds its subagents' rollouts open too: they aren't the tab's conversation.
    func testPicksTheRolloutWithoutAnOwner() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        func write(_ name: String, _ payload: String) throws -> String {
            let url = dir.appendingPathComponent(name)
            try (#"{"type":"session_meta","payload":\#(payload)}"# + "\n").write(to: url, atomically: true, encoding: .utf8)
            return url.path
        }
        let child = try write("rollout-a.jsonl", #"{"id":"c","session_id":"root","source":{"subagent":{"thread_spawn":{"parent_thread_id":"root"}}}}"#)
        let own = try write("rollout-b.jsonl", #"{"id":"root","source":"cli"}"#)
        XCTAssertEqual(ProcInfo.ownRollout([child, own, own]), own)
        XCTAssertEqual(ProcInfo.ownRollout([child]), child)
        XCTAssertNil(ProcInfo.ownRollout([]))
    }
}
