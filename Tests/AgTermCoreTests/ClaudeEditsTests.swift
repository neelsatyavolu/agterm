import XCTest
@testable import AgTermCore

final class ClaudeEditsTests: XCTestCase {
    private func use(_ id: String, _ name: String, _ input: String) -> String {
        #"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"\#(id)","name":"\#(name)","input":\#(input)}]}}"#
    }

    private func result(_ id: String, _ recorded: String?, error: Bool = false) -> String {
        #"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"\#(id)","is_error":\#(error)}]}"#
            + (recorded.map { #","toolUseResult":"# + $0 } ?? "") + "}"
    }

    private func total(_ lines: [String]) -> LineChange {
        var parser = ClaudeTranscript.Parser(sessionID: "s", fallbackDir: "")
        lines.forEach { parser.feed($0) }
        return parser.edits.values.reduce(LineChange(), +)
    }

    private let edit = #"{"old_string":"a\nb\nc","new_string":"a\nB\nc"}"#

    func testAnEditCountsItsPatchNotTheTextItQuotes() {
        let patch = #"{"structuredPatch":[{"lines":[" a","-b","+B"," c"]},{"lines":["+++x","--- y"]}]}"#
        XCTAssertEqual(total([use("1", "Edit", edit), result("1", patch)]), LineChange(added: 2, removed: 2))
    }

    func testFailedAndUnansweredEditsChangeNothing() {
        XCTAssertEqual(total([use("1", "Edit", edit), result("1", #""Error: not found""#, error: true), use("2", "Edit", edit)]), LineChange())
    }

    func testNewAndOverwrittenFiles() {
        let write = #"{"content":"x\ny\n"}"#
        let create = #"{"type":"create","content":"x\ny\n","structuredPatch":[]}"#
        let update = #"{"type":"update","content":"x\ny\n","structuredPatch":[{"lines":["-1","-2","-3","+x","+y"]}]}"#
        XCTAssertEqual(total([use("1", "Write", write), result("1", create)]), LineChange(added: 2))
        XCTAssertEqual(total([use("1", "Write", write), result("1", update)]), LineChange(added: 2, removed: 3))
        XCTAssertEqual(total([use("1", "Write", write), result("1", #"{"type":"update","content":"x\ny\n","structuredPatch":[]}"#)]), LineChange())
    }

    func testShellCommandsThatChangeFiles() {
        let diff = #"{"stdout":"","bashEditDiff":{"files":[{"filePath":"/a","hunks":[{"lines":["-1","+2","+3"]}]},{"filePath":"/b","hunks":[{"lines":["+4"]}]}],"moreFiles":0}}"#
        XCTAssertEqual(total([use("1", "Bash", #"{"command":"sed"}"#), result("1", diff)]), LineChange(added: 3, removed: 1))
        XCTAssertEqual(total([use("1", "Bash", #"{"command":"ls"}"#), result("1", #"{"stdout":"+1"}"#)]), LineChange())
    }

    /// Some subagents' results leave the patch out.
    func testAResultWithoutAPatchCountsWhatWasAsked() {
        XCTAssertEqual(total([use("1", "Edit", edit), result("1", nil)]), LineChange(added: 1, removed: 1))
        XCTAssertEqual(total([use("1", "Write", #"{"content":"x\ny"}"#), result("1", nil)]), LineChange(added: 2))
    }

    func testFallbackCountsMultipleChangedWindowsLines() {
        let input = #"{"old_string":"a\r\nb\r\nc\r\n","new_string":"a\r\nB\r\nC\r\n"}"#
        XCTAssertEqual(total([use("1", "Edit", input), result("1", nil)]), LineChange(added: 2, removed: 2))
    }

    func testARepeatedCallCountsOnce() {
        let lines = [use("1", "Edit", edit), result("1", nil)]
        XCTAssertEqual(total(lines + lines), LineChange(added: 1, removed: 1))
    }
}
