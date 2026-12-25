@testable import AgTermCore
import XCTest

final class TranscriptFileTests: XCTestCase {
    private var url: URL!

    override func setUp() {
        url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".jsonl")
    }

    override func tearDown() {
        try? FileManager.default.removeItem(at: url)
    }

    private func write(_ text: String) throws { try Data(text.utf8).write(to: url) }

    private func append(_ text: String) throws {
        let handle = try FileHandle(forWritingTo: url)
        try handle.seekToEnd()
        try handle.write(contentsOf: Data(text.utf8))
        try handle.close()
    }

    func testReadsCompleteLinesAndStopsBeforeAPartialOne() throws {
        try write("a\r\nbb\nccc")
        var lines: [String] = []
        let end = TranscriptFile.read(url.path, from: 0) { lines.append($0) }
        XCTAssertEqual(lines, ["a", "bb"])
        XCTAssertEqual(end, 6)
    }

    func testResumesFromTheOffsetAfterAnAppend() throws {
        try write("one\ntw")
        var lines: [String] = []
        let first = try XCTUnwrap(TranscriptFile.read(url.path, from: 0) { lines.append($0) })
        try append("o\nthree\n")
        let second = TranscriptFile.read(url.path, from: first) { lines.append($0) }
        XCTAssertEqual(lines, ["one", "two", "three"])
        XCTAssertEqual(second, 14)
    }

    func testLinesLongerThanTheChunkSizeArriveWhole() throws {
        let long = String(repeating: "x", count: 50)
        try write("\(long)\nshort\n\(long)y\n")
        var lines: [String] = []
        let end = TranscriptFile.read(url.path, from: 0, chunkSize: 8) { lines.append($0) }
        XCTAssertEqual(lines, [long, "short", long + "y"])
        XCTAssertEqual(end, UInt64(long.count * 2 + 9))
    }

    /// A forked Claude session links to the original's subagent transcripts: the link's own size
    /// would read as a file that got shorter, and start it over on every poll.
    func testMeasuresTheFileALinkPointsTo() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let file = dir.appendingPathComponent("agent.jsonl"), link = dir.appendingPathComponent("link.jsonl")
        try Data(repeating: 0x0A, count: 5000).write(to: file)
        try FileManager.default.createSymbolicLink(at: link, withDestinationURL: file)
        XCTAssertEqual(TranscriptFile.attributes(link.path)?[.size] as? UInt64, 5000)
        XCTAssertEqual(TranscriptFile.attributes(link.path)?[.size] as? UInt64, TranscriptFile.read(link.path, from: 0) { _ in })
        XCTAssertNil(TranscriptFile.attributes(dir.appendingPathComponent("none").path))
    }

    /// Screenshots are most of a long transcript; everything around them has to survive.
    func testEmbeddedFilesAreCutAndTheRestIsUntouched() throws {
        let image = String(repeating: "iVBORw0KGgo+/", count: 2000) + "=="
        let prose = String(repeating: "a long reply, with \\\"quotes\\\" and\\nlines ", count: 400)
        let numbers = "[" + (0..<3000).map(String.init).joined(separator: ",") + "]"
        try write(#"{"a":"é","data":"\#(image)","text":"\#(prose)","n":\#(numbers),"file":{"b":"\#(image)"},"z":true}"# + "\n" + prose + "\n")
        var lines: [String] = []
        XCTAssertNotNil(TranscriptFile.read(url.path, from: 0, chunkSize: 1000) { lines.append($0) })
        let v = try XCTUnwrap(JSONValue.parse(lines[0]))
        XCTAssertEqual(v["data"]?.string, String(image.prefix(64) + image.suffix(64)))
        XCTAssertEqual(v.pointer("/file/b"), v["data"])
        XCTAssertEqual(v["text"]?.string?.count, prose.replacingOccurrences(of: "\\\"", with: "'").replacingOccurrences(of: "\\n", with: "'").count)
        XCTAssertEqual(v["n"]?.array?.count, 3000)
        XCTAssertEqual([v["a"]?.string, v["z"]?.bool.map(String.init)], ["é", "true"])
        XCTAssertEqual(lines[1], prose)
    }

    func testMissingFileIsNil() {
        XCTAssertNil(TranscriptFile.read(url.path, from: 0) { _ in })
    }

    func testTitleScannerMatchesAWholeFileParse() {
        let lines = [
            #"{"type":"last-prompt","lastPrompt":"/review fix the tests\nmore"}"#,
            #"{"type":"assistant","message":{}}"#,
            #"{"type":"ai-title","aiTitle":"Fix flaky tests"}"#,
            #"{"type":"ai-title","aiTitle":"Fix flaky login tests"}"#,
        ]
        var scanner = ClaudeSessionTitle.Scanner()
        XCTAssertNil(scanner.title)
        scanner.feed(lines[0])
        XCTAssertEqual(scanner.title, "fix the tests")
        lines.dropFirst().forEach { scanner.feed($0) }
        XCTAssertEqual(scanner.title, "Fix flaky login tests")
        XCTAssertEqual(scanner.title, ClaudeSessionTitle.parse(lines: lines.joined(separator: "\n")))
    }
}
