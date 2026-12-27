import XCTest
@testable import AgTermCore

final class UploadLedgerTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 1_798_000_000)
    private func hour(daysAgo: Double) -> String { TeamsTime.hourKey(now.addingTimeInterval(-daysAgo * 86_400)) }

    func testSendsWhatIsNewOrChanged() {
        var ledger = UploadLedger()
        let hour = hour(daysAgo: 0.1)
        XCTAssertTrue(ledger.needs("k", hash: "a", tokens: 10, hour: hour, now: now))
        ledger.accepted("k", hash: "a", tokens: 10)
        XCTAssertFalse(ledger.needs("k", hash: "a", tokens: 10, hour: hour, now: now))
        XCTAssertTrue(ledger.needs("k", hash: "b", tokens: 5, hour: hour, now: now), "a recent hour may shrink")
    }

    /// Claude Code deletes transcripts after 30 days; what's left of an hour must not replace it.
    func testAnOldHourKeepsItsTotalWhenTranscriptsAreGone() {
        var ledger = UploadLedger()
        ledger.accepted("k", hash: "a", tokens: 100)
        let old = hour(daysAgo: 31)
        XCTAssertFalse(ledger.needs("k", hash: "b", tokens: 40, hour: old, now: now))
        XCTAssertTrue(ledger.needs("k", hash: "b", tokens: 100, hour: old, now: now), "a new price, same tokens")
    }

    func testEntriesFromBeforeTokensWereKept() {
        let ledger = UploadLedger(entries: ["k": "a"])
        XCTAssertFalse(ledger.needs("k", hash: "a", tokens: 1, hour: hour(daysAgo: 40), now: now))
        XCTAssertFalse(ledger.needs("k", hash: "b", tokens: 1, hour: hour(daysAgo: 40), now: now))
        XCTAssertTrue(ledger.needs("k", hash: "b", tokens: 1, hour: hour(daysAgo: 10), now: now))
    }

    func testForgetsHoursPastTheWindow() {
        var ledger = UploadLedger(entries: ["2026-01-01T00|Codex|m|p": "a", "account|2026-01-01T00|codex|h": "a",
                                            "2026-12-01T00|Codex|m|p": "a", "account-labels": "x"])
        ledger.forget(before: "2026-10-01T00")
        XCTAssertEqual(Set(ledger.entries.keys), ["2026-12-01T00|Codex|m|p", "account-labels"])
    }
}
