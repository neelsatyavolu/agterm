import XCTest
@testable import AgTermCore

final class ProgramStatusTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 1_798_000_000)

    private func status(_ reports: String...) -> ProgramStatus {
        var status = ProgramStatus()
        reports.forEach { status.apply(Array($0.utf8), now: now) }
        return status
    }

    private func b64(_ text: String) -> String { Data(text.utf8).base64EncodedString() }

    /// What Codex 0.179 sends around a turn, its hook review first.
    func testCodexTurn() {
        var s = status("state=blocked:app=codex:kind=permission:id=startup/hooks")
        XCTAssertEqual(s.waiting(now: now)?.kind, .permission)
        XCTAssertNil(s.busy, "only its startup prompt has reported")
        s.apply(Array("state=clear:id=startup/hooks".utf8), now: now)
        s.apply(Array("state=idle:app=codex".utf8), now: now)
        XCTAssertEqual(s.busy, false)
        XCTAssertNil(s.waiting(now: now))
        s.apply(Array("state=working:app=codex".utf8), now: now)
        XCTAssertEqual(s.busy, true)
        s.apply(Array("state=done:app=codex".utf8), now: now)
        XCTAssertEqual(s.root?.state, .done)
        XCTAssertEqual(s.busy, false)
    }

    /// Antigravity 1.6 says it needs a sign-in for about 3 s each time it starts.
    func testASignInCountsOnlyOnceItHasLasted() {
        let s = status("state=blocked:kind=auth:app=antigravity:msg=" + b64("Sign in required"))
        XCTAssertNil(s.waiting(now: now.addingTimeInterval(3)))
        XCTAssertEqual(s.waiting(now: now.addingTimeInterval(6))?.message, "Sign in required")
    }

    /// Antigravity 1.6 reports this after its turn, for as long as you haven't reviewed a plan it wrote.
    func testAnUnreviewedPlanIsNotWaitingButACommandIs() {
        let plan = status("state=blocked:kind=permission:app=antigravity:msg=" + b64("Approve plan"))
        XCTAssertNil(plan.waiting(now: now))
        XCTAssertEqual(plan.busy, false)
        XCTAssertNotNil(status("state=blocked:kind=permission:app=antigravity:msg=" + b64("Run rm -r build?")).waiting(now: now))
        XCTAssertNotNil(status("state=blocked:kind=permission:app=codex:msg=" + b64("Approve plan")).waiting(now: now))
    }

    func testAReportReplacesItsRecordAndARepeatKeepsItsStart() {
        var s = status("state=working:app=grok:title=\(b64("Fix login")):msg=\(b64("Thinking…"))")
        s.apply(Array("state=working:app=grok".utf8), now: now.addingTimeInterval(9))
        XCTAssertNil(s.root?.title)
        XCTAssertEqual(s.root?.since, now)
    }

    func testChildrenAndClearing() {
        var s = status("state=idle", "state=working:id=a/b", "state=blocked:id=a:kind=question", "state=done:id=ab")
        XCTAssertEqual(s.busy, true, "a worker runs while the program is idle")
        XCTAssertEqual(s.waiting(now: now)?.kind, .question)
        s.apply(Array("state=clear:id=a".utf8), now: now)
        XCTAssertEqual(Set(s.records.keys), ["", "ab"])
        s.apply(Array("state=clear".utf8), now: now)
        XCTAssertNil(s.busy)
    }

    func testBadReportsChangeNothing() {
        let good = status("state=working")
        for bad in ["", "app=x", "state=paused", "state=idle:id=", "state=idle:id=a//b", "state=idle:id=a b",
                    "state=idle:msg=%%%", "state=idle:msg=" + b64("two\nlines"), "state=idle:msg=A",
                    "state=idle:msg=" + String(repeating: "A", count: 2736), "state=idle:abcdefghijklmnopq=1"] {
            var s = good
            let changed = s.apply(Array(bad.utf8), now: now)
            // A malformed pair is skipped and the rest still counts.
            if bad == "state=idle:msg=%%%" || bad == "state=idle:id=a b" { XCTAssertTrue(changed, bad); continue }
            XCTAssertFalse(changed, bad)
            XCTAssertEqual(s, good, bad)
        }
    }

    func testUnknownKeysPaddingAndInvisibleTextAreHandled() {
        let s = status("state = blocked :kind=later:new=1:msg=" + b64("Run\u{202E} it?").replacingOccurrences(of: "=", with: ""))
        XCTAssertEqual(s.root?.message, "Run it?")
        XCTAssertNil(s.root?.kind)
    }

    func testReplayRebuildsTheRecords() {
        let s = status("state=working:app=codex:title=\(b64("Émile"))", "state=blocked:id=a/b:kind=question:msg=\(b64("Tea?"))")
        var copy = status("state=done:id=stale")
        for report in s.replay.components(separatedBy: "\u{1b}]7501;").dropFirst() {
            copy.apply(Array(report.dropLast(2).utf8), now: now)
        }
        XCTAssertEqual(copy.records.mapValues { [$0.state.rawValue, $0.title, $0.message, $0.kind?.rawValue] },
                       s.records.mapValues { [$0.state.rawValue, $0.title, $0.message, $0.kind?.rawValue] })
    }

    func testRecordsAreLimited() {
        var s = status("state=idle")
        for i in 0..<300 { s.apply(Array("state=done:id=t\(i)".utf8), now: now) }
        XCTAssertEqual(s.records.count, 256)
        XCTAssertNotNil(s.records["t299"])
    }

    func testQuery() {
        XCTAssertTrue(ProgramStatus.isQuery(Array("?".utf8)))
        XCTAssertFalse(ProgramStatus.isQuery(Array("?:states=idle".utf8)), "a reply isn't a question")
        XCTAssertFalse(ProgramStatus.isQuery(Array("state=idle".utf8)))
    }
}
