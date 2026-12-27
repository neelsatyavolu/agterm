import XCTest
@testable import AgTermCore

final class InterruptTests: XCTestCase {
    let now = Date(timeIntervalSince1970: 10_000)

    private func spinner(changedAgo: TimeInterval) -> StatusSignals {
        var s = StatusSignals()
        s.titleActivity = .working
        s.lastTitleChange = now.addingTimeInterval(-changedAgo)
        s.focused = true
        return s
    }

    func testAnimatingSpinnerIsWorking() {
        XCTAssertEqual(StatusRules.status(spinner(changedAgo: 0.9), now: now), .working)
    }

    func testSpinnerThatStoppedAnimatingIsNotWorking() {
        // Claude killed mid-turn, or a tool still running after Esc: the glyph stays but stops changing.
        XCTAssertEqual(StatusRules.status(spinner(changedAgo: 5), now: now), .idle)
    }

    func testInterruptEndsWorkingImmediately() {
        var s = spinner(changedAgo: 0.5)
        s.lastInterrupt = now.addingTimeInterval(-0.2)
        XCTAssertEqual(StatusRules.status(s, now: now), .idle)
    }

    func testWorkAfterTheInterruptCountsAgain() {
        var s = spinner(changedAgo: 0.1)
        s.lastInterrupt = now.addingTimeInterval(-2)
        XCTAssertEqual(StatusRules.status(s, now: now), .working)
    }

    func testOutputBasedAgentsStopOnInterruptToo() {
        var s = StatusSignals()
        s.lastInput = now.addingTimeInterval(-10)
        s.lastOutput = now.addingTimeInterval(-0.3)
        s.lastInterrupt = now.addingTimeInterval(-0.1)
        XCTAssertEqual(StatusRules.status(s, now: now), .idle)
    }

    func testAnInterruptedTabIsNotDone() {
        // Stopped from the phone while the tab was in the background: not "finished while away".
        var s = StatusSignals()
        s.titleActivity = .idle
        s.lastSeen = now.addingTimeInterval(-60)
        s.lastWorking = now.addingTimeInterval(-3)
        s.lastInterrupt = now.addingTimeInterval(-2.9)
        XCTAssertEqual(StatusRules.status(s, now: now), .idle)
    }

    func testOnlyBareEscapeAndControlCAreInterrupts() {
        XCTAssertTrue(StatusRules.isInterrupt([0x1b]))
        XCTAssertTrue(StatusRules.isInterrupt([0x03]))
        XCTAssertFalse(StatusRules.isInterrupt([0x1b, 0x5b, 0x41]), "arrow keys start with ESC")
        XCTAssertFalse(StatusRules.isInterrupt(Array("hi".utf8)))
    }

    /// The shell's prompt, printed as an agent quits, isn't more work to call finished.
    func testThePromptAfterAnAgentQuitsIsNotWork() {
        let now = Date()
        var s = StatusSignals()
        s.lastInput = now.addingTimeInterval(-3)
        s.lastOutput = now.addingTimeInterval(-0.2)
        XCTAssertTrue(StatusRules.isWorking(s, now: now))
        s.agentEnded = now
        XCTAssertFalse(StatusRules.isWorking(s, now: now))
        s.lastOutput = now.addingTimeInterval(0.8)
        XCTAssertFalse(StatusRules.isWorking(s, now: now.addingTimeInterval(1)))
        // What you run next is, however soon.
        s.lastInput = now.addingTimeInterval(0.1)
        XCTAssertTrue(StatusRules.isWorking(s, now: now.addingTimeInterval(1)))
    }

    /// An agent that doesn't report its state draws its first screen; nothing has finished then.
    func testAnAgentsFirstScreenIsNotWork() {
        let start = Date()
        var s = StatusSignals()
        s.lastInput = start.addingTimeInterval(-0.8)
        s.agentStarted = start
        s.lastOutput = start.addingTimeInterval(3)
        XCTAssertFalse(StatusRules.isWorking(s, now: start.addingTimeInterval(3)))
        // Your message is work at once, and so is a prompt from the command line that keeps it busy.
        s.lastInput = start.addingTimeInterval(2)
        XCTAssertTrue(StatusRules.isWorking(s, now: start.addingTimeInterval(3)))
        s.lastInput = start.addingTimeInterval(-0.8)
        s.lastOutput = start.addingTimeInterval(9)
        XCTAssertTrue(StatusRules.isWorking(s, now: start.addingTimeInterval(9)))
    }

    func testAgentsStartedWithATask() {
        for argv in [["opencode", "--prompt", "hi"], ["agy", "-i", "hi"], ["cursor-agent", "Fix the login"]] {
            XCTAssertTrue(StatusRules.startsWithPrompt(argv), "\(argv)")
        }
        for argv in [["opencode"], ["codex", "-p", "work"], ["/My Tools/opencode", "--continue"], ["node", "/Application Support/x.js", "{\"a b\":1}", ""], ["node", "C:\\Program Files\\x.js"]] {
            XCTAssertFalse(StatusRules.startsWithPrompt(argv), "\(argv)")
        }
    }

    func testTheTerminalsAnswersAreNotTyping() {
        let replies = ["\u{1B}[?62;22c", "\u{1B}[12;1R", "\u{1B}[?2026;2$y", "\u{1B}[?0u", "\u{1B}[4;600;800t", "\u{1B}[I", "\u{1B}[?997;1n",
                       "\u{1B}]11;rgb:0e0e/0e0e/0d0d\u{07}", "\u{1B}]11;rgb:0/0/0\u{1B}\\\u{1B}[1;1R", "\u{1B}P>|agterm\u{1B}\\", "\u{1B}_Gi=1;OK\u{1B}\\"]
        for reply in replies { XCTAssertTrue(StatusRules.isReply(Array(reply.utf8)), reply.debugDescription) }
        let typed = ["", "a", "\r", "\u{1B}", "\u{1B}[A", "\u{1B}]", "\u{1B}[3~", "\u{1B}[13;2u", "\u{1B}[200~hi\u{1B}[201~", "\u{1B}[1;1Rx", "\u{1B}OP"]
        for keys in typed { XCTAssertFalse(StatusRules.isReply(Array(keys.utf8)), keys.debugDescription) }
    }
}
