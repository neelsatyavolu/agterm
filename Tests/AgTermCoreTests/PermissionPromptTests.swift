import XCTest
@testable import AgTermCore

final class PermissionPromptTests: XCTestCase {
    func testSummaryIsWhatCodexWantsToRun() {
        let screen = """
              Would you like to run the following command?
              Environment: local
              Reason: Do you approve running touch a.txt?
              $ touch a.txt

            › 1. Yes, proceed (y)
              2. No, and tell Codex what to do differently (esc)

              Press enter to confirm or esc to cancel
            """.components(separatedBy: "\n")
        XCTAssertEqual(PermissionPrompt.summary(screen), "Run touch a.txt")
        let edit = ["Would you like to make the following edits?", "› 1. Yes, proceed (y)", "  2. No (esc)", "Press enter to confirm or esc to cancel"]
        XCTAssertEqual(PermissionPrompt.summary(edit), "Would you like to make the following edits?")
        XCTAssertNil(PermissionPrompt.summary(["$ ls", "› "]))
    }

    func testClaudePermissionPrompt() {
        let screen = """
            ⏺ Bash(touch made.txt)
            ────────────────────────────────────────
             Bash command
             Create empty marker file
             Do you want to proceed?
             ❯ 1. Yes
               2. Yes, and always allow access to this folder
               3. No
             Esc to cancel · Tab to amend


            """
        XCTAssertTrue(PermissionPrompt.isVisible(screen.components(separatedBy: "\n")))
    }

    func testAListWithoutNumbers() {
        let screen = """
          Claude in Chrome extension detected
          ❯ No, keep browser tools off
            Yes, use my browser
          enter to confirm · esc to keep browser tools off
        """.components(separatedBy: "\n")
        XCTAssertTrue(PermissionPrompt.isVisible(screen))
        XCTAssertNil(PermissionPrompt.read(screen))
    }

    func testCodexChoice() {
        let screen = ["  Hooks need review", "› 1. Review hooks", "  2. Trust all and continue", "  enter confirm · esc skip"]
        XCTAssertTrue(PermissionPrompt.isVisible(screen))
    }

    func testBoxedPrompt() {
        XCTAssertTrue(PermissionPrompt.isVisible(["│ Do you want to make this edit? │", "│ ❯ 1. Yes │", "│   2. No │"]))
    }

    func testIdleInputIsNotAPrompt() {
        let screen = ["⏺ Done. Next steps:", "1. Run the tests", "2. Ship it?", "────", "❯ ", "────", "  ? for shortcuts"]
        XCTAssertFalse(PermissionPrompt.isVisible(screen))
        XCTAssertFalse(PermissionPrompt.isVisible(["❯ fix the bug in 1. the parser", "Esc to interrupt"]))
    }

    /// Claude Code echoes a sent message with a ❯, so a numbered reply under its question isn't a prompt.
    func testSentNumberedReplyIsNotAPrompt() {
        let screen = """
              Should I go ahead with 1–4? And should anything in group 5 be included?
            ✻ Cooked for 5m 20s · done 7:33 PM
            ❯ 1. should be fetched dynamically like we do
              3. smartly adjust to match previous years
              4. fix
              do all of them
            ✢ Sautéing… (7s · ↓ 617 tokens · thinking with medium effort)
            ────────────────────────────────────────
            ❯
            ────────────────────────────────────────
              Opus 5.5 | 200k / 1.0m | master
            """
        XCTAssertFalse(PermissionPrompt.isVisible(screen.components(separatedBy: "\n")))
        let typing = screen.replacingOccurrences(of: "❯ \n", with: "❯ and keep it short\n")
        XCTAssertFalse(PermissionPrompt.isVisible(typing.components(separatedBy: "\n")))
    }

    func testOnlyTheBottomCounts() {
        let old = ["Do you want to proceed?", "❯ 1. Yes", "  2. No", "Esc to cancel"]
        XCTAssertFalse(PermissionPrompt.isVisible(old + Array(repeating: "output", count: 20)))
    }

    func testAPromptMeansWaitingNotWorking() {
        var s = StatusSignals()
        s.titleActivity = .working
        s.lastTitleChange = Date()
        s.focused = true
        s.promptVisible = true
        XCTAssertEqual(StatusRules.status(s, now: Date()), .waiting)
        XCTAssertFalse(StatusRules.isWorking(s, now: Date()))
        s.promptVisible = false
        XCTAssertEqual(StatusRules.status(s, now: Date()), .working)
    }
}

final class AgentBusyTests: XCTestCase {
    func testBusyFlagOutranksAPausedSpinner() {
        var s = StatusSignals()
        let start = Date()
        s.titleActivity = .idle          // title shows idle between subagents
        s.agentBusy = true
        s.lastBusyChange = start
        XCTAssertTrue(StatusRules.isWorking(s, now: start.addingTimeInterval(30)))
        s.lastWorking = start.addingTimeInterval(30)
        s.lastSeen = start
        XCTAssertEqual(StatusRules.status(s, now: start.addingTimeInterval(30)), .working)
        s.agentBusy = false               // the whole turn is over
        XCTAssertEqual(StatusRules.status(s, now: start.addingTimeInterval(31)), .done)
    }

    func testInterruptStillStopsABusyAgent() {
        var s = StatusSignals()
        let start = Date()
        s.agentBusy = true
        s.lastBusyChange = start
        s.lastInterrupt = start.addingTimeInterval(2)
        XCTAssertFalse(StatusRules.isWorking(s, now: start.addingTimeInterval(3)))
    }
}
