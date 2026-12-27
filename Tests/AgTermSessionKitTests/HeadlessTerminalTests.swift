@testable import AgTermSessionKit
import Foundation
import SwiftTerm
import XCTest

final class HeadlessTerminalTests: XCTestCase {
    private final class NullDelegate: TerminalDelegate {
        func send(source: Terminal, data: ArraySlice<UInt8>) {}
    }

    private let delegate = NullDelegate()

    /// Claude Code and Codex wrap every redraw in synchronized output. The helper's main
    /// queue never runs, so anything the terminal schedules there per toggle is never freed.
    func testSynchronizedOutputTogglesKeepMemoryFlat() {
        let terminal = HostedSession.makeTerminal(cols: 80, rows: 24, delegate: delegate)
        // `\r` keeps the text on one line, so scrollback doesn't grow either.
        let toggle = Array("\u{1b}[?2026h x \u{1b}[?2026l\r".utf8)
        let batch = Array([[UInt8]](repeating: toggle, count: 1_000).joined())
        terminal.feed(buffer: batch[...])
        let before = processFootprint()
        for _ in 0..<50 { terminal.feed(buffer: batch[...]) }
        let grown = processFootprint() - before
        XCTAssertLessThan(grown, 4 * 1024 * 1024, "50k synchronized-output toggles grew the footprint by \(grown) bytes")
        XCTAssertFalse(terminal.synchronizedOutputActive)
    }

    func testSynchronizedOutputStillTracksTheMode() {
        let terminal = HostedSession.makeTerminal(cols: 80, rows: 24, delegate: delegate)
        terminal.feed(text: "\u{1b}[?2026h")
        XCTAssertTrue(terminal.synchronizedOutputActive)
        terminal.feed(text: "\u{1b}[?2026l")
        XCTAssertFalse(terminal.synchronizedOutputActive)
    }

    /// Memory grows only until the scrollback is full, however much an agent prints after that.
    func testMemoryStaysFlatOnceTheScrollbackIsFull() {
        let terminal = HostedSession.makeTerminal(cols: 100, rows: 30, delegate: delegate)
        func agentPrints(_ lines: Range<Int>) {
            for i in lines { terminal.feed(text: "\u{1b}]0;⠋ Load \(i)\u{07}\r\u{1b}[2K✻ Working \(i)\r\n\u{1b}[31mline \(i)\u{1b}[0m") }
        }
        agentPrints(0..<11_000)
        let full = processFootprint()
        agentPrints(11_000..<41_000)
        XCTAssertLessThan(processFootprint() - full, 5 * 1024 * 1024)
    }
}
