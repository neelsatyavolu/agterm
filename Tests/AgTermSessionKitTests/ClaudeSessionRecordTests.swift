import XCTest
@testable import AgTermSessionKit

/// Claude Code's own record of a running session (`~/.claude/sessions/<pid>.json`).
final class ClaudeSessionRecordTests: XCTestCase {
    private func busy(_ status: String?) throws -> Bool? {
        let home = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let folder = home.appendingPathComponent(".claude/sessions")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: home) }
        let record = ["sessionId": "0f3c9a1e-aaaa", "status": status].compactMapValues { $0 }
        try JSONSerialization.data(withJSONObject: record).write(to: folder.appendingPathComponent("42.json"))
        return try XCTUnwrap(ProcInfo.claudeSession(pid: 42, home: home.path)).busy
    }

    func testBusyOnlyDuringATurn() throws {
        XCTAssertEqual(try busy("busy"), true)
        XCTAssertEqual(try busy("idle"), false)
        XCTAssertEqual(try busy("shell"), false, "its turn is over; a background shell is still running")
        XCTAssertNil(try busy(nil), "older versions don't say")
    }
}
