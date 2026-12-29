import Foundation

/// An agent's transcript read as it grows: feed it the bytes appended since the last read and
/// it keeps the whole timeline. Agents only append, so the caller reads from `offset` on each
/// poll; a file that got shorter or was replaced needs a new feed.
public struct TimelineFeed {
    public enum Agent: String, Sendable {
        case claude, codex, grok, agl, agy, pi, omp, opencode, kilo, gemini, kimi, droid, cline, auggie, aider
        case cursor = "cursor-agent"

        /// Its conversation is found by `AgentRecords`, which matches a tab to what the agent saved.
        public var isFoundByRecord: Bool {
            switch self {
            case .claude, .codex, .grok, .agl, .agy, .pi, .omp: false
            case .opencode, .kilo, .gemini, .kimi, .droid, .cline, .auggie, .aider, .cursor: true
            }
        }

        /// It keeps a database or one JSON document, read whole when it changed, not a file it adds lines to.
        public var keepsDocument: Bool { [.agy, .opencode, .kilo, .cline, .auggie].contains(self) }
    }

    public let agent: Agent
    /// Every row so far (not capped like the phone's), oldest first.
    public private(set) var entries: [MobileTimelineEntry] = []
    /// The raw model id of the latest reply, when the transcript names one.
    public private(set) var model: String?
    /// The tokens the latest request put in the context window, when the transcript counts them.
    public private(set) var contextUsed: Int?
    /// The window's size, when the transcript states it (Codex).
    public private(set) var contextWindow: Int?
    /// Bytes used so far: through the last complete line.
    public private(set) var offset = 0

    private var claude = ClaudeTimeline.Fold(chatMarkers: true)
    /// Claude queue records, with where each line starts, for the queue overlay.
    private var claudeQueue: [(start: Int, line: String)] = []
    /// Codex rows can depend on later records (a command's output, a tool's result). The parser
    /// and converter hold everything up to the last point where nothing was waiting; only the
    /// records after it are parsed again on each read.
    private var codexParser = CodexHistoryParser(chatMarkers: true)
    private var codexConverter = CodexTimeline.Converter()
    private var codexTail: [JSONValue] = []
    private var codexSubagents = CodexSubagents()
    private var codexThreadID: String?
    private var grok = GrokTimeline()
    private var agl = AglTimeline()
    private var pi = PiTimeline()
    private var records: RecordTimeline

    /// The reasoning effort the latest request used, when the transcript records it (Claude, Codex).
    public private(set) var effort: String?

    /// Strings longer than this in kept Codex records are cut; rows show far less.
    static let codexStringLimit = 256 * 1024

    /// `offset`: where in the file reading starts (the start of a line), for a feed that skips
    /// the oldest part of a very long transcript.
    public init(agent: Agent, offset: Int = 0) {
        self.agent = agent
        self.offset = offset
        startOffset = offset
        records = RecordTimeline(agent: agent)
    }

    /// Where this feed started reading; above 0 when older history was left out.
    public let startOffset: Int

    /// Feeds every complete line in `chunk` (the file's bytes from `offset` on) and returns how
    /// many bytes that used. A trailing partial line, still being written, is left for next time.
    @discardableResult
    public mutating func feed(chunk: Data) -> Int {
        var lineStart = offset
        let used = forEachCompleteLine(in: chunk) { line in
            consume(line, start: lineStart)
            lineStart += line.utf8.count + 1
        }
        guard used > 0 else { return 0 }
        offset += used
        rebuild()
        return used
    }

    /// Pi's (and omp's) /tree can jump to an ancestor older than a large file's visible tail.
    /// Recover the branch once, reading in chunks and skipping embedded image bytes.
    public mutating func recoverPiBranch(in file: URL) {
        guard agent == .pi || agent == .omp, startOffset > 0, pi.missingBranch else { return }
        var full = TimelineFeed(agent: agent)
        guard let end = TranscriptFile.read(file.path, from: 0, line: { line in
            full.pi.feed(line, start: full.offset)
            full.offset += line.utf8.count + 1
        }) else { return }
        full.offset = Int(end)
        full.rebuild()
        self = full
    }

    /// Antigravity keeps a database, not a log: its whole conversation, read again whenever it changed.
    public mutating func load(agySteps steps: [AgyStep]) {
        entries = AgyTimeline.entries(steps)
    }

    /// Cline's or Auggie's conversation. One caught half-written keeps the rows it had.
    public mutating func load(document: Data) {
        guard let value = JSONValue.parse(String(decoding: document, as: UTF8.self)) else { return }
        records.load(document: value)
        (entries, model) = (records.entries, records.model)
    }

    /// OpenCode's or Kilo's conversation.
    public mutating func load(openCode rows: [OpenCodePart]) {
        records.load(openCode: rows)
        (entries, model) = (records.entries, records.model)
    }

    private mutating func consume(_ line: String, start: Int) {
        switch agent {
        case .claude:
            let trimmed = line.rustTrimmed
            guard !trimmed.isEmpty else { return }
            if trimmed.containsBytes("api-request-blob"), let level = Self.lastEffort(in: trimmed) { effort = level }
            if trimmed.containsBytes("queue-operation") || trimmed.containsBytes("queued_command") {
                claudeQueue.append((start, trimmed))
            }
            guard ClaudeTimeline.mayHaveRows(trimmed), let record = JSONValue.parse(trimmed) else { return }
            ClaudeTimeline.parseRecord(record).forEach { claude.add($0) }
            if let model = ClaudeTimeline.assistantModel(record) { self.model = model }
            if let used = ClaudeTimeline.contextUsed(record) { contextUsed = used }
        case .codex:
            let trimmed = line.rustTrimmed
            guard !trimmed.isEmpty, let record = JSONValue.parse(trimmed) else { return }
            let type = record["type"]?.string
            if type == "turn_context", let model = record.pointer("/payload/model")?.string, !model.isEmpty {
                self.model = model
                effort = record.pointer("/payload/effort")?.string ?? effort
            }
            // A fork can include its parent's header and response records.
            if type == "session_meta", codexThreadID == nil {
                codexThreadID = record.pointer("/payload/id")?.string
            }
            if type == "token_usage_record", let thread = record.pointer("/payload/thread_id")?.string,
               codexThreadID == nil || codexThreadID == thread,
               let used = record.pointer("/payload/usage/input_tokens")?.int, used > 0 {
                contextUsed = used
            }
            if type == "event_msg", record.pointer("/payload/type")?.string == "token_count",
               let info = record.pointer("/payload/info") {
                if let used = info.pointer("/last_token_usage/input_tokens")?.int, used > 0 { contextUsed = used }
                if let window = info["model_context_window"]?.int, window > 0 { contextWindow = window }
            }
            codexSubagents.consume(record)
            // No string in it can be longer than the line itself.
            codexTail.append(trimmed.utf8.count > Self.codexStringLimit ? record.cappingStrings(at: Self.codexStringLimit) : record)
        case .grok:
            grok.feed(line)
            model = grok.model
        case .pi, .omp:
            pi.feed(line, start: start)
        case .agl:
            agl.feed(line)
            model = agl.model
        case .gemini, .kimi, .droid, .cursor, .aider:
            records.feed(line, start: start)
        case .agy, .opencode, .kilo, .cline, .auggie:
            break
        }
    }

    /// The last `"effort":"<level>"` in a line (Claude records it in its request blobs).
    static func lastEffort(in line: String) -> String? {
        guard let range = line.range(of: "\"effort\":\"", options: .backwards) else { return nil }
        let rest = line[range.upperBound...]
        guard let end = rest.firstIndex(of: "\"") else { return nil }
        let level = String(rest[..<end])
        return !level.isEmpty && level.count <= 12 && level.allSatisfy(\.isLetter) ? level : nil
    }

    private mutating func rebuild() {
        switch agent {
        case .claude:
            // As `ClaudeTimeline.applyingQueueOverlay`: only queue records in the transcript's last 256 KB count.
            let tailStart = offset - ClaudeTimeline.queueTailBytes
            let lines = claudeQueue.filter { $0.start > tailStart }.map(\.line)
            let (delivered, pending) = ClaudeTimeline.scanQueue(lines)
            entries = delivered.isEmpty && pending.isEmpty
                ? claude.entries
                : ClaudeTimeline.mergeQueue(claude.entries, delivered: delivered, pending: pending)
        case .codex:
            var parser = codexParser
            codexTail.forEach { parser.consume($0) }
            if parser.isSettled {
                parser.takeSettledItems().forEach { codexConverter.add($0) }
                codexConverter.forgetCalls()
                codexParser = parser
                codexTail = []
                entries = codexSubagents.apply(to: codexConverter.entries, settled: codexConverter.entries.count)
            } else {
                var converter = codexConverter
                parser.finishedItems().forEach { converter.add($0) }
                entries = codexSubagents.apply(to: converter.entries, settled: codexConverter.entries.count)
            }
        case .grok:
            entries = grok.entries
        case .pi, .omp:
            entries = pi.entries
            model = pi.model
            effort = pi.effort
            contextUsed = pi.context
        case .agl:
            entries = agl.entries
        case .gemini, .kimi, .droid, .cursor, .aider:
            records.settle()
            (entries, model) = (records.entries, records.model)
        case .agy, .opencode, .kilo, .cline, .auggie:
            break
        }
    }
}

/// Where two versions of a list first differ, so a view replaces only the changed tail.
public enum TimelineDiff {
    /// The first index whose element differs (in id or content), or where one list ends before
    /// the other; nil when they're equal.
    public static func firstChange<T: Equatable>(from old: [T], to new: [T]) -> Int? {
        let shared = min(old.count, new.count)
        if let index = (0..<shared).first(where: { old[$0] != new[$0] }) { return index }
        return old.count == new.count ? nil : shared
    }
}

extension JSONValue {
    /// The same value with every string longer than `limit` UTF-8 bytes cut to about that.
    func cappingStrings(at limit: Int) -> JSONValue {
        switch self {
        case .string(let text) where text.utf8.count > limit:
            return .string(String(decoding: text.utf8.prefix(limit), as: UTF8.self))
        case .array(let items):
            return .array(items.map { $0.cappingStrings(at: limit) })
        case .object(let fields):
            return .object(fields.mapValues { $0.cappingStrings(at: limit) })
        default:
            return self
        }
    }
}
