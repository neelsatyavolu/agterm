import Foundation

/// A transcript parser fed one JSONL line at a time, so a file that keeps growing can be read
/// a chunk at a time instead of from the start on every poll.
public protocol TranscriptLineParser {
    /// One line, without its newline.
    mutating func feed(_ line: String)
    /// The usage events so far, as a whole-file parse of the lines fed would return them.
    var events: [UsageEvent] { get }
    /// What the events are costed with, from the first line to the last.
    var prices: PriceCatalog { get }
    /// Lines each tool call changed, when the transcript records them apart from its events.
    var edits: [String: LineChange] { get }
}

extension TranscriptLineParser {
    public var edits: [String: LineChange] { [:] }

    /// Feeds every complete line in `chunk` and returns how many bytes that used: up to and
    /// including the last newline. A trailing partial line is left for the next chunk.
    public mutating func feed(chunk: Data) -> Int {
        forEachCompleteLine(in: chunk) { feed($0) }
    }
}

/// Calls `body` with every complete line in `chunk` (without its newline or a trailing `\r`)
/// and returns how many bytes that used: up to and including the last newline.
func forEachCompleteLine(in chunk: Data, _ body: (String) -> Void) -> Int {
    chunk.withUnsafeBytes { bytes in
        TranscriptFile.eachLine(in: bytes) { body(String(decoding: $0, as: UTF8.self)) }
    }
}

extension CodexTranscript {
    /// `parse`, a line at a time.
    public struct Parser: TranscriptLineParser {
        private var rollout: CodexRolloutParser

        public init(sessionID: String, prices: PriceCatalog = .builtIn) {
            rollout = CodexRolloutParser(sessionID: sessionID, prices: prices)
        }

        public mutating func feed(_ line: String) {
            let line = line.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !line.isEmpty, let v = JSONValue.parse(line) else { return }
            rollout.consume(v)
        }

        public var prices: PriceCatalog { rollout.prices }

        public var events: [UsageEvent] {
            var copy = rollout
            return copy.finish().events
        }
    }
}
