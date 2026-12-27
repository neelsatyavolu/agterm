import XCTest
@testable import AgTermCore

/// A tab's status when its program reports its own state (OSC 7501).
final class ProgramStatusRulesTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 10_000)

    private func signals(_ reports: String..., at date: Date? = nil) -> StatusSignals {
        var s = StatusSignals()
        s.lastSeen = now.addingTimeInterval(-60)
        reports.forEach { s.program.apply(Array($0.utf8), now: date ?? now) }
        s.agentBusy = s.program.busy
        return s
    }

    func testBlockedNeedsYouEvenInTheTabYouSee() {
        var s = signals("state=working", "state=blocked:kind=permission")
        s.focused = true
        XCTAssertEqual(StatusRules.status(s, now: now), .waiting)
        XCTAssertFalse(StatusRules.isWorking(s, now: now))
    }

    /// Claude's session file still says busy while it waits for an answer.
    func testBlockedBeatsBusy() {
        var s = signals("state=blocked:kind=question")
        s.agentBusy = true
        XCTAssertEqual(StatusRules.status(s, now: now), .waiting)
    }

    func testABellIsNotAQuestionWhenTheProgramReports() {
        var s = signals("state=idle")
        s.lastBell = now
        XCTAssertEqual(StatusRules.status(s, now: now), .idle)
        s.program = ProgramStatus()
        XCTAssertEqual(StatusRules.status(s, now: now), .waiting)
    }

    /// An agent over ssh or in a container: the foreground program isn't one agterm knows.
    func testDoneShowsForAnyProgramThatReports() {
        var s = signals("state=done")
        s.commandRunning = true
        s.lastWorking = now
        XCTAssertEqual(StatusRules.status(s, now: now), .done)
    }

    func testAnEscThatDidNotStopTheTurnShowsWorkingAgain() {
        var s = signals("state=working", at: now.addingTimeInterval(-30))
        s.lastInterrupt = now.addingTimeInterval(-1)
        XCTAssertEqual(StatusRules.status(s, now: now), .idle)
        s.lastInterrupt = now.addingTimeInterval(-4)
        XCTAssertEqual(StatusRules.status(s, now: now), .working)
    }
}
