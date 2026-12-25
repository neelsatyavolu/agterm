import Foundation

/// What the Teams service last accepted for each hour, so a sync sends only hours that changed.
///
/// The service replaces an hour with what it's sent. Agents delete old transcripts (Claude Code
/// after 30 days), so an old hour counted again from what's left would come out smaller: such an
/// hour keeps the total already sent.
public struct UploadLedger: Equatable, Sendable {
    /// By key: the sent value's hash, then `|` and its tokens (missing in entries from before 1.6).
    public private(set) var entries: [String: String]

    /// Hours this recent can still shrink for good reasons, like a request turning out to be a copy.
    static let settledAfter: TimeInterval = 2 * 86_400
    /// Entries without tokens can't be compared, so they're left alone from just before Claude
    /// Code starts deleting.
    static let deletionsFrom: TimeInterval = 28 * 86_400

    public init(entries: [String: String] = [:]) { self.entries = entries }

    /// Whether to send this hour (`YYYY-MM-DDTHH`, UTC) with this hash and token total.
    public func needs(_ key: String, hash: String, tokens: Int, hour: String, now: Date) -> Bool {
        guard let sent = entries[key] else { return true }
        let parts = sent.split(separator: "|", maxSplits: 1)
        guard parts.first.map(String.init) != hash else { return false }
        let settled = hour < TeamsTime.hourKey(now.addingTimeInterval(-Self.settledAfter))
        guard settled else { return true }
        guard parts.count == 2, let before = Int(parts[1]) else {
            return hour >= TeamsTime.hourKey(now.addingTimeInterval(-Self.deletionsFrom))
        }
        return tokens >= before
    }

    public mutating func accepted(_ key: String, hash: String, tokens: Int) { entries[key] = "\(hash)|\(tokens)" }

    /// The labels' hash, which isn't an hour's.
    public subscript(plain key: String) -> String? {
        get { entries[key] }
        set { entries[key] = newValue }
    }

    /// Forgets hours before `hour`, which are never sent again.
    public mutating func forget(before hour: String) {
        entries = entries.filter { key, _ in
            guard let at = key.split(separator: "|").first(where: { $0.count == 13 && $0.contains("T") }) else { return true }
            return at >= hour
        }
    }
}
