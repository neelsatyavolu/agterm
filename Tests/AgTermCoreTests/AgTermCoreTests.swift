import XCTest
@testable import AgTermCore

final class TitleParserTests: XCTestCase {
    func testClaudeIdleTitle() {
        let t = TitleParser.parse("✳ Infocusportal.com domain switch")
        XCTAssertEqual(t, ParsedTitle(topic: "Infocusportal.com domain switch", activity: .idle))
    }

    func testBrailleSpinnerMeansWorking() {
        let t = TitleParser.parse("⠐ Editor anchor masking")
        XCTAssertEqual(t, ParsedTitle(topic: "Editor anchor masking", activity: .working))
    }

    func testClaudeCodeHalfCircleSpinnerIsWorking() {
        // Recorded from Claude Code 2.1.310: "◐ Ok", "◑ Ok", then "✳ Ok" when the turn ends.
        XCTAssertEqual(TitleParser.parse("◐ Simple acknowledgment reply"),
                       ParsedTitle(topic: "Simple acknowledgment reply", activity: .working))
        XCTAssertEqual(TitleParser.parse("◑ Ok"), ParsedTitle(topic: "Ok", activity: .working))
    }

    func testGrokStatusIsDropped() {
        XCTAssertEqual(TitleParser.parse("⠋ - Thinking - Major load-speed performance"),
                       ParsedTitle(topic: "Major load-speed performance", activity: .working))
        XCTAssertEqual(TitleParser.parse("- Waiting for response... - Major load-speed performance"),
                       ParsedTitle(topic: "Major load-speed performance", activity: .unknown))
    }

    func testGrokTitlesSayWhenItIsIdle() {
        // Recorded from Grok 1.0.73: the topic arrives mid-turn or seconds after it ends.
        XCTAssertEqual(TitleParser.parse("⠋ - Waiting for response… - grok"), ParsedTitle(topic: "", activity: .working))
        XCTAssertEqual(TitleParser.parse("⠹ - Sleep for 25 seconds… - Sleep 25 Then Write Poem - grok"),
                       ParsedTitle(topic: "Sleep 25 Then Write Poem", activity: .working))
        XCTAssertEqual(TitleParser.parse("grok"), ParsedTitle(topic: "", activity: .idle))
        XCTAssertEqual(TitleParser.parse("Sleep 25 Then Write Poem - grok"),
                       ParsedTitle(topic: "Sleep 25 Then Write Poem", activity: .idle))
    }

    func testGrokActionRequiredNeedsYou() {
        // Grok 1.0.73's title.items default puts "⚠ Action Required" first when it waits for an answer.
        for mark in ["[ ! ]", "[ . ]"] {
            XCTAssertEqual(TitleParser.parse(mark + " Action Required | Fix login bug | shop"),
                           ParsedTitle(topic: "Fix login bug | shop", activity: .waiting))
        }
        XCTAssertEqual(TitleParser.parse("⚠ Action Required - Fix login bug - grok"),
                       ParsedTitle(topic: "Fix login bug", activity: .waiting))
        XCTAssertEqual(TitleParser.parse("⚠ Action Required - ⠋ - Waiting - Fix login bug - grok"),
                       ParsedTitle(topic: "Fix login bug", activity: .waiting))
    }

    func testOnlyGrokTitlesSayWhenItNeedsYou() {
        XCTAssertTrue(TitleParser.reportsWaiting("Fix login bug - grok"))
        XCTAssertTrue(TitleParser.reportsWaiting("grok"))
        XCTAssertFalse(TitleParser.reportsWaiting("✳ Fix login bug"))
        XCTAssertFalse(TitleParser.reportsWaiting("vim notes.md"))
    }

    func testRepeatedGrokWorkingTitleIsStillWork() {
        // Recorded from Grok 1.0.73 during `sleep 10`: the same title every 2.2 s, spinner frozen.
        let sleeping = "⠹ - Sleep for 10 seconds… - Run sleep 10 then reply done - grok"
        XCTAssertTrue(TitleParser.isNews(sleeping, previous: sleeping))
        XCTAssertFalse(TitleParser.isNews("Run sleep 10 then reply done - grok", previous: "Run sleep 10 then reply done - grok"))
        XCTAssertFalse(TitleParser.isNews("◐ Ok", previous: "◐ Ok"))
        XCTAssertTrue(TitleParser.isNews("◑ Ok", previous: "◐ Ok"))
    }

    func testPlainTitleIsUnknown() {
        XCTAssertEqual(TitleParser.parse("vim notes.md"), ParsedTitle(topic: "vim notes.md", activity: .unknown))
    }

    func testEmptyAndWhitespace() {
        XCTAssertEqual(TitleParser.parse("   "), ParsedTitle(topic: "", activity: .unknown))
        XCTAssertEqual(TitleParser.parse("✳"), ParsedTitle(topic: "", activity: .idle))
    }
}

final class GitStatTests: XCTestCase {
    func testShortstatFull() {
        let s = GitStat.parseShortstat(" 3 files changed, 12 insertions(+), 4 deletions(-)\n")
        XCTAssertEqual(s.added, 12)
        XCTAssertEqual(s.removed, 4)
    }

    func testShortstatPartial() {
        XCTAssertEqual(GitStat.parseShortstat(" 1 file changed, 1 insertion(+)").added, 1)
        XCTAssertEqual(GitStat.parseShortstat(" 1 file changed, 2 deletions(-)").removed, 2)
        XCTAssertEqual(GitStat.parseShortstat("").added, 0)
    }

    func testPorcelainBranchAndFiles() {
        let out = "## master...origin/master [ahead 1]\n M a.txt\n?? b.txt\nA  c.txt\n"
        let p = GitStat.parsePorcelain(out)
        XCTAssertEqual(p.branch, "master")
        XCTAssertEqual(p.files, 3)
    }

    func testPorcelainNoUpstreamAndNoCommits() {
        XCTAssertEqual(GitStat.parsePorcelain("## feat/x\n").branch, "feat/x")
        XCTAssertEqual(GitStat.parsePorcelain("## No commits yet on main\n?? a\n").branch, "main")
    }
}

final class StatusTests: XCTestCase {
    let now = Date(timeIntervalSince1970: 1000)

    private func signals(_ build: (inout StatusSignals) -> Void) -> StatusSignals {
        var s = StatusSignals()
        build(&s)
        return s
    }

    func testExitedWins() {
        XCTAssertEqual(StatusRules.status(signals { $0.exited = true; $0.titleActivity = .working }, now: now), .exited)
    }

    func testTitleSpinnerIsWorking() {
        XCTAssertEqual(StatusRules.status(signals { $0.titleActivity = .working }, now: now), .working)
    }

    func testClaudeIdleIgnoresOutputNoise() {
        let s = signals { $0.titleActivity = .idle; $0.lastOutput = now }
        XCTAssertEqual(StatusRules.status(s, now: now), .idle)
    }

    func testGrokTopicArrivingAfterTheTurnIsNotWork() {
        // Grok 1.0.73 finished at -8 s, then titled the chat while you were in another tab.
        let s = signals {
            $0.titleActivity = TitleParser.parse("Fix login bug - grok").activity
            $0.lastInput = now.addingTimeInterval(-25)
            $0.lastWorking = now.addingTimeInterval(-8)
            $0.lastSeen = now.addingTimeInterval(-20)
            $0.lastTitleChange = now
            $0.lastOutput = now
        }
        XCTAssertEqual(StatusRules.status(s, now: now), .done)
    }

    func testGrokBellAtTheEndOfATurnIsDone() {
        // Recorded from Grok 1.0.73 unfocused: idle title at 17.72 s, bell at 17.83 s.
        let s = signals {
            $0.titleActivity = .idle
            $0.titleReportsWaiting = true
            $0.lastInput = now.addingTimeInterval(-30)
            $0.lastWorking = now.addingTimeInterval(-0.6)
            $0.lastBell = now.addingTimeInterval(-0.5)
            $0.lastSeen = now.addingTimeInterval(-20)
        }
        XCTAssertEqual(StatusRules.status(s, now: now), .done)
    }

    func testTitleThatSaysWaitingNeedsYouEvenWhenFocused() {
        let s = signals { $0.titleActivity = .waiting; $0.titleReportsWaiting = true; $0.focused = true }
        XCTAssertEqual(StatusRules.status(s, now: now), .waiting)
        XCTAssertFalse(StatusRules.isWorking(s, now: now))
    }

    func testPlainOutputIsWorking() {
        let s = signals { $0.lastInput = now.addingTimeInterval(-3); $0.lastOutput = now.addingTimeInterval(-0.5) }
        XCTAssertEqual(StatusRules.status(s, now: now), .working)
    }

    func testStartupOutputBeforeAnyInputIsNotWorking() {
        let s = signals { $0.lastOutput = now.addingTimeInterval(-0.2) }
        XCTAssertEqual(StatusRules.status(s, now: now), .idle)
    }

    func testTypingEchoIsNotWorking() {
        let s = signals { $0.lastInput = now.addingTimeInterval(-0.4); $0.lastOutput = now.addingTimeInterval(-0.3) }
        XCTAssertEqual(StatusRules.status(s, now: now), .idle)
    }

    func testRedrawAfterResizeIsNotWorking() {
        let s = signals {
            $0.lastInput = now.addingTimeInterval(-30)
            $0.lastResize = now.addingTimeInterval(-0.4)
            $0.lastOutput = now.addingTimeInterval(-0.3)
        }
        XCTAssertEqual(StatusRules.status(s, now: now), .idle)
    }

    func testBellAtEndOfWorkIsWaiting() {
        // The bell can arrive in the same tick that last saw the spinner.
        let s = signals {
            $0.lastSeen = now.addingTimeInterval(-60)
            $0.lastBell = now.addingTimeInterval(-5.2)
            $0.lastWorking = now.addingTimeInterval(-5)
            $0.titleActivity = .idle
        }
        XCTAssertEqual(StatusRules.status(s, now: now), .waiting)
    }

    func testWorkAfterBellIsDoneNotWaiting() {
        let s = signals {
            $0.lastSeen = now.addingTimeInterval(-60)
            $0.lastBell = now.addingTimeInterval(-30)
            $0.lastWorking = now.addingTimeInterval(-5)
            $0.titleActivity = .idle
        }
        XCTAssertEqual(StatusRules.status(s, now: now), .done)
    }

    func testFinishedWhileAwayIsDone() {
        let s = signals { $0.lastWorking = now.addingTimeInterval(-5); $0.lastSeen = now.addingTimeInterval(-60) }
        XCTAssertEqual(StatusRules.status(s, now: now), .done)
    }

    func testPauseInARunningCommandIsNotDone() {
        // `brew upgrade` goes quiet between casks; that isn't the command finishing.
        let s = signals {
            $0.lastWorking = now.addingTimeInterval(-5)
            $0.lastSeen = now.addingTimeInterval(-60)
            $0.commandRunning = true
        }
        XCTAssertEqual(StatusRules.status(s, now: now), .idle)
        var finished = s
        finished.commandRunning = false
        XCTAssertEqual(StatusRules.status(finished, now: now), .done)
    }

    func testFocusedTabNeverDone() {
        let s = signals { $0.lastWorking = now.addingTimeInterval(-5); $0.lastSeen = now.addingTimeInterval(-60); $0.focused = true }
        XCTAssertEqual(StatusRules.status(s, now: now), .idle)
    }

    func testBellWhileAwayIsWaiting() {
        let s = signals { $0.lastBell = now.addingTimeInterval(-1); $0.lastSeen = now.addingTimeInterval(-10); $0.titleActivity = .idle }
        XCTAssertEqual(StatusRules.status(s, now: now), .waiting)
    }
}

final class PathDisplayTests: XCTestCase {
    func testFolderName() {
        XCTAssertEqual(PathDisplay.folder("/Users/sam/code/agterm", home: "/Users/sam"), "agterm")
        XCTAssertEqual(PathDisplay.folder("/Users/sam", home: "/Users/sam"), "~")
        XCTAssertEqual(PathDisplay.folder("/", home: "/Users/sam"), "/")
    }
}

final class ClaudeSessionTitleTests: XCTestCase {
    func testAITitleWins() {
        let lines = """
        {"type":"last-prompt","lastPrompt":"fix the login page","sessionId":"s"}
        {"type":"ai-title","aiTitle":"Login page fix","sessionId":"s"}
        {"type":"ai-title","aiTitle":"Login page redirect fix","sessionId":"s"}
        """
        XCTAssertEqual(ClaudeSessionTitle.parse(lines: lines), "Login page redirect fix")
    }

    func testSlashCommandFirstPromptFallsBackToItsArguments() {
        // Recorded from Claude Code 2.1.310: a session opened with a skill command never gets an ai-title.
        let lines = """
        {"type":"last-prompt","leafUuid":"a","sessionId":"s"}
        {"type":"user","message":{"role":"user","content":"<command-name>/workflow-authoring</command-name>"}}
        {"type":"last-prompt","lastPrompt":"/workflow-authoring Make some UI fixes\\nand more","sessionId":"s"}
        {"type":"last-prompt","lastPrompt":"later prompt","sessionId":"s"}
        """
        XCTAssertEqual(ClaudeSessionTitle.parse(lines: lines), "Make some UI fixes")
    }

    func testBareSlashCommandAndEmptyTranscriptHaveNoTitle() {
        XCTAssertNil(ClaudeSessionTitle.parse(lines: #"{"type":"last-prompt","lastPrompt":"/model","sessionId":"s"}"#))
        XCTAssertNil(ClaudeSessionTitle.parse(lines: ""))
    }

    func testGenericTopic() {
        XCTAssertTrue(ClaudeSessionTitle.isGeneric(""))
        XCTAssertTrue(ClaudeSessionTitle.isGeneric("Claude Code"))
        XCTAssertFalse(ClaudeSessionTitle.isGeneric("Login page fix"))
    }
}

final class CodexSessionTitleTests: XCTestCase {
    func testFirstPromptSkipsAgentsMDAndEnvironment() {
        // Shape recorded from a Codex rollout: AGENTS.md and the environment come as user messages first.
        let lines = """
        {"type":"session_meta","payload":{"id":"t1","cwd":"/p"}}
        {"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"# AGENTS.md instructions\\n\\n<INSTRUCTIONS>x</INSTRUCTIONS>"}]}}
        {"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<environment_context>x</environment_context>"}]}}
        {"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Sure"}]}}
        {"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Continue the Perch work\\nwith more detail"}]}}
        {"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"later prompt"}]}}
        """
        var scanner = CodexSessionTitle.Scanner()
        lines.split(separator: "\n").forEach { scanner.feed($0) }
        XCTAssertEqual(scanner.title, "Continue the Perch work")
    }

    func testThreadNameWins() {
        var scanner = CodexSessionTitle.Scanner()
        scanner.feed(#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"fix it"}]}}"#)
        XCTAssertEqual(CodexSessionTitle.title(threadName: "Login fix", scanner: scanner), "Login fix")
        XCTAssertEqual(CodexSessionTitle.title(threadName: nil, scanner: scanner), "fix it")
    }

    func testGenericTopic() {
        XCTAssertTrue(CodexSessionTitle.isGeneric("", cwd: "/Users/sam/perch"))
        XCTAssertTrue(CodexSessionTitle.isGeneric("perch", cwd: "/Users/sam/perch"))
        XCTAssertTrue(CodexSessionTitle.isGeneric("Codex", cwd: "/Users/sam/perch"))
        XCTAssertFalse(CodexSessionTitle.isGeneric("Login fix", cwd: "/Users/sam/perch"))
    }
}
