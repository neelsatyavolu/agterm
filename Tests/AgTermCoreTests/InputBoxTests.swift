import XCTest
@testable import AgTermCore

/// Shapes recorded from Claude Code 2.1.357, Codex 0.179 and Grok 1.0.119. `~` starts dim text.
final class InputBoxTests: XCTestCase {
    private func rows(_ lines: [String]) -> [InputBox.Row] {
        lines.map { line in
            let parts = line.split(separator: "~", maxSplits: 1, omittingEmptySubsequences: false).map(Array.init)
            let dim = parts.count > 1 ? parts[1] : []
            return .init(text: parts[0] + dim, dim: parts[0].map { _ in false } + dim.map { _ in true })
        }
    }

    private func read(_ lines: [String], x: Int, y: Int) -> InputBox { InputBox.read(rows(lines), x: x, y: y) }

    func testPiOnlyAcceptsDeliveryInAnEmptyEditor() {
        let line = "────────"
        XCTAssertEqual(InputBox.read(rows([line, "   ", line]), x: 0, y: 1, agent: "pi"), .empty)
        XCTAssertEqual(InputBox.read(rows([line, "draft", line]), x: 0, y: 1, agent: "pi"), .draft)
        XCTAssertEqual(InputBox.read(rows([line, "", "draft", line]), x: 0, y: 1, agent: "pi"), .cutOff)
        XCTAssertEqual(InputBox.read(rows(["select model", ""]), x: 0, y: 1, agent: "pi"), .cutOff)
    }

    func testEmptyBoxes() {
        XCTAssertEqual(read(["────────", "❯\u{a0}~Try \"fix lint errors\"", "────────"], x: 2, y: 1), .empty)
        XCTAssertEqual(read(["────────", "❯", "────────"], x: 2, y: 1), .empty)
        XCTAssertEqual(read(["", "› ~Ask Codex to do anything", ""], x: 2, y: 1), .empty)
        XCTAssertEqual(read(["  ╭──────╮", "  │ ❯    │", "  ╰──────╯"], x: 6, y: 1), .empty)
    }

    func testDrafts() {
        XCTAssertEqual(read(["────────", "❯\u{a0}draft one", "  draft two", "────────"], x: 8, y: 2), .draft)
        XCTAssertEqual(read(["› hello"], x: 2, y: 0), .draft)
        XCTAssertEqual(read(["  ╭──────╮", "  │ ❯ hi │", "  ╰──────╯"], x: 8, y: 1), .draft)
        // Only spaces so far, and a blank first line.
        XCTAssertEqual(read(["❯\u{a0}  "], x: 4, y: 0), .draft)
        XCTAssertEqual(read(["❯", "  two"], x: 4, y: 1), .draft)
    }

    func testADraftUnderAnEmptyFirstLine() {
        XCTAssertEqual(read(["────", "> ", "  unfinished", "────"], x: 2, y: 1), .draft)
        XCTAssertEqual(read(["────", "❯ ", "", "  unfinished", "────"], x: 2, y: 1), .draft)
        XCTAssertEqual(read(["  ╭───╮", "  │ ❯  │", "  │ x  │", "  ╰───╯"], x: 6, y: 1), .draft)
        XCTAssertEqual(read(["", "› ", "  unfinished", "", "  ? for shortcuts"], x: 2, y: 1), .draft)
        // What's under the box isn't in it.
        XCTAssertEqual(read(["", "› ~Ask Codex", "", "  ? for shortcuts"], x: 2, y: 1), .empty)
        XCTAssertEqual(read(["────", "❯ ", "────", "  ? for shortcuts"], x: 2, y: 1), .empty)
        XCTAssertEqual(read(["  ╭───╮", "  │ ❯  │", "  ╰───╯", "  shift+tab mode"], x: 6, y: 1), .empty)
    }

    func testAntigravitysBox() {
        XCTAssertEqual(read(["────────", "> ~Auto mode: edits", "────────"], x: 2, y: 1), .empty)
        XCTAssertEqual(read(["────────", "> one", "  two", "────────"], x: 5, y: 2), .draft)
        XCTAssertEqual(read(["────────", "> one", "> quoted", "────────"], x: 5, y: 2), .draft)
        XCTAssertEqual(read(["a reply", "> quoted"], x: 2, y: 1), .unknown)
    }

    func testABoxScrolledPastItsFirstLineOrInAnotherMode() {
        XCTAssertEqual(read(["────────", "  row 28", "  row 29", "────────"], x: 8, y: 2), .cutOff)
        XCTAssertEqual(read(["────────", "! ls", "────────"], x: 4, y: 1), .cutOff)
    }

    func testAnythingElseIsUnknown() {
        XCTAssertEqual(read(["some output", "more"], x: 0, y: 1), .unknown)
        XCTAssertEqual(read([], x: 0, y: 5), .unknown)
    }

    func testSpotsADraftAlreadyPutAway() {
        XCTAssertTrue(InputBox.hasStash(rows(["      ◐ medium · /effort · draft stashed", "────", "❯ new"])))
        XCTAssertTrue(InputBox.hasStash(rows(["  ╭────────── Stashed ─╮", "  │ ❯    │"])))
        XCTAssertFalse(InputBox.hasStash(rows(["❯ I stashed the changes"])))
    }

    func testWaysToPutADraftAway() {
        XCTAssertEqual(DraftKeys.of("claude"), DraftKeys(putAway: "\u{13}", bringBack: []))
        XCTAssertEqual(DraftKeys.of("grok"), DraftKeys(putAway: "\u{13}", bringBack: []))
        XCTAssertEqual(DraftKeys.of("codex"), DraftKeys(putAway: "\u{3}", bringBack: ["\u{1b}[A", "\u{1b}[A"]))
        XCTAssertNil(DraftKeys.of("agy"))
    }
}
