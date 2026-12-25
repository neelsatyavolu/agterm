import AgTermCore
import Foundation

extension ProcInfo {
    /// The conversation file the Codex in process group `group` is writing. Codex holds its
    /// rollout open, and its subagents' too; those name the session they work for.
    public static func codexRollout(group: pid_t) -> String? {
        ownRollout(openFiles(group: group) { $0.contains("/sessions/") && $0.contains("rollout-") && $0.hasSuffix(".jsonl") })
    }

    /// Of a Codex's open rollouts, its own; the one written last when several could be.
    static func ownRollout(_ paths: [String]) -> String? {
        let open = Array(Set(paths)).sorted()
        guard open.count > 1 else { return open.first }
        let own = open.filter { path in firstLine(path).map { CodexTranscript.owningSession(header: $0) == nil } == true }
        return (own.isEmpty ? open : own).max { changed($0) < changed($1) }
    }

    /// A rollout's header line.
    public static func firstLine(_ path: String) -> String? {
        guard let handle = FileHandle(forReadingAtPath: path) else { return nil }
        defer { try? handle.close() }
        let data = (try? handle.read(upToCount: 256 * 1024)) ?? Data()
        return String(decoding: data, as: UTF8.self).split(separator: "\n", maxSplits: 1).first.map(String.init)
    }

    private static func changed(_ path: String) -> Date {
        (try? FileManager.default.attributesOfItem(atPath: path))?[.modificationDate] as? Date ?? .distantPast
    }
}
