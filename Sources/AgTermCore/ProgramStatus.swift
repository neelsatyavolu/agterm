import Foundation

/// What the programs in a terminal say they're doing, over the Program Status Protocol (OSC 7501,
/// https://www.superlogical.com/rex/docs/build/program-status). Claude Code, Codex, Grok and
/// Antigravity report their state this way once the terminal answers their query, so agterm
/// doesn't have to read it off their titles and screens.
public struct ProgramStatus: Equatable, Sendable {
    public enum State: String, Sendable { case idle, working, done, blocked, error }
    public enum Kind: String, Sendable { case permission, question, auth }

    /// One thing a program reports on. The root record (no id) is the program itself.
    public struct Record: Equatable, Sendable {
        public var state: State
        public var kind: Kind?
        public var app: String?
        public var title: String?
        public var message: String?
        /// When it entered this state; a repeat with another message doesn't move it.
        public var since: Date
        /// Orders updates, to drop the oldest record past the limit.
        var order = 0
    }

    /// The protocol's OSC number.
    public static let osc = 7501

    public private(set) var records: [String: Record] = [:]
    private var updates = 0

    /// The answer to a program asking whether this terminal supports the protocol.
    public static let queryReply = "\u{1b}]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth\u{1b}\\"

    static let maxBody = 4096
    static let maxRecords = 256

    public init() {}

    public static func isQuery(_ body: some Sequence<UInt8>) -> Bool { Array(body.prefix(2)) == [0x3F] }

    /// Takes in a report (what follows `7501;`). False when it's malformed and nothing changed.
    @discardableResult
    public mutating func apply(_ body: some Collection<UInt8>, now: Date = Date()) -> Bool {
        guard body.count <= Self.maxBody, let pairs = Self.pairs(body), let state = pairs["state"] else { return false }
        let id = pairs["id"] ?? ""
        guard id.isEmpty ? pairs["id"] == nil : Self.isID(id) else { return false }
        if state == "clear" {
            records = id.isEmpty ? [:] : records.filter { $0.key != id && !$0.key.hasPrefix(id + "/") }
            return true
        }
        guard let state = State(rawValue: state) else { return false }
        var record = Record(state: state, since: now)
        if let encoded = pairs["msg"] {
            guard let text = Self.text(encoded, limit: 2732) else { return false }
            record.message = text.isEmpty ? nil : text
        }
        if let encoded = pairs["title"] {
            guard let text = Self.text(encoded, limit: 256) else { return false }
            record.title = text.isEmpty ? nil : text
        }
        if state == .blocked { record.kind = pairs["kind"].flatMap(Kind.init) }
        record.app = pairs["app"].flatMap { Self.isSegment($0) ? $0 : nil }
        if Self.isUnreviewedPlan(record) { (record.state, record.kind) = (.done, nil) }
        if let before = records[id], before.state == record.state, before.kind == record.kind { record.since = before.since }
        updates += 1
        record.order = updates
        records[id] = record
        if records.count > Self.maxRecords, let oldest = records.min(by: { $0.value.order < $1.value.order })?.key { records[oldest] = nil }
        return true
    }

    /// Antigravity says it's blocked for as long as a plan it wrote hasn't been reviewed, but its
    /// turn is over and it takes your next message like any other time.
    private static func isUnreviewedPlan(_ record: Record) -> Bool {
        record.app == "antigravity" && record.kind == .permission && record.message == "Approve plan"
    }

    /// The shell has the terminal again: whatever was running isn't.
    public mutating func programEnded() { records = [:] }

    // MARK: What a tab shows

    /// How long a program must be waiting for a sign-in before it counts: Antigravity says it
    /// needs one for a few seconds each time it starts, while it checks the one it has.
    public static let signInDelay: TimeInterval = 5

    /// What it waits on you for, the longest wait first; nil when nothing is blocked.
    public func waiting(now: Date) -> Record? {
        records.values.filter { $0.state == .blocked && ($0.kind != .auth || now.timeIntervalSince($0.since) >= Self.signInDelay) }
            .min { $0.since < $1.since }
    }

    /// Whether something is running: true, false when the program says it's at rest, nil when no
    /// program reports. A blocked program is still in its turn, but isn't working.
    public var busy: Bool? {
        guard !records.isEmpty else { return nil }
        // Only something under the program reported, like a prompt at startup: it hasn't said.
        guard records[""] != nil || records.values.contains(where: { $0.state != .blocked }) else { return nil }
        return records.values.contains { $0.state == .working }
    }

    /// The program's own record.
    public var root: Record? { records[""] }

    // MARK: Replay

    /// The reports that bring another terminal's store to this one's records, for a tab that
    /// reattaches: programs only report changes.
    public var replay: String {
        let reports = records.sorted { $0.value.order < $1.value.order }.map { id, record -> String in
            var pairs = ["state=" + record.state.rawValue]
            if !id.isEmpty { pairs.append("id=" + id) }
            if let kind = record.kind { pairs.append("kind=" + kind.rawValue) }
            if let app = record.app { pairs.append("app=" + app) }
            if let title = record.title { pairs.append("title=" + Data(title.utf8).base64EncodedString()) }
            if let message = record.message { pairs.append("msg=" + Data(message.utf8).base64EncodedString()) }
            return pairs.joined(separator: ":")
        }
        return (["state=clear"] + reports).map { "\u{1b}]7501;\($0)\u{1b}\\" }.joined()
    }

    // MARK: Parsing

    /// `key=value` pairs separated by `:`. Malformed ones are skipped; a repeated key's last value wins.
    private static func pairs(_ body: some Collection<UInt8>) -> [String: String]? {
        guard let text = String(bytes: body, encoding: .utf8) else { return nil }
        var pairs: [String: String] = [:]
        for pair in text.split(separator: ":") {
            guard let equals = pair.firstIndex(of: "=") else { continue }
            let key = pair[..<equals].trimmingCharacters(in: .whitespaces)
            let value = pair[pair.index(after: equals)...].trimmingCharacters(in: .whitespaces)
            guard key.utf8.count <= 16 else { return nil }
            guard !key.isEmpty, key.utf8.allSatisfy({ (0x61...0x7A).contains($0) }), value.utf8.allSatisfy(isValueByte) else { continue }
            pairs[key] = value
        }
        return pairs
    }

    private static func isValueByte(_ byte: UInt8) -> Bool {
        isSegmentByte(byte) || byte == 0x2C || byte == 0x2F || byte == 0x3D
    }

    private static func isSegmentByte(_ byte: UInt8) -> Bool {
        (0x61...0x7A).contains(byte) || (0x41...0x5A).contains(byte) || (0x30...0x39).contains(byte)
            || byte == 0x5F || byte == 0x2E || byte == 0x2B || byte == 0x2D
    }

    private static func isSegment(_ text: some StringProtocol) -> Bool {
        (1...32).contains(text.utf8.count) && text.utf8.allSatisfy(isSegmentByte)
    }

    private static func isID(_ id: String) -> Bool {
        let segments = id.split(separator: "/", omittingEmptySubsequences: false)
        return id.utf8.count <= 128 && segments.count <= 8 && segments.allSatisfy(isSegment)
    }

    /// Base64 (padding optional) of one line of UTF-8; nil when it isn't, or has control
    /// characters. Characters that flip or hide text are dropped.
    private static func text(_ encoded: String, limit: Int) -> String? {
        guard encoded.utf8.count <= limit else { return nil }
        let bare = encoded.prefix { $0 != "=" }
        let padded = bare + String(repeating: "=", count: (4 - bare.count % 4) % 4)
        guard let data = Data(base64Encoded: String(padded)), let text = String(data: data, encoding: .utf8),
              !text.unicodeScalars.contains(where: { $0.properties.generalCategory == .control }) else { return nil }
        // Joiners (U+200C, U+200D) stay: emoji and some scripts need them.
        let shown = text.unicodeScalars.filter { $0.properties.generalCategory != .format || $0.value == 0x200C || $0.value == 0x200D }
        return String(String.UnicodeScalarView(shown)).trimmingCharacters(in: .whitespaces)
    }
}
