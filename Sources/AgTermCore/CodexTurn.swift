import Foundation

/// Whether Codex is in a turn, from the end of its rollout file: it writes a `task_started`
/// event when a turn begins and `task_complete` or `turn_aborted` when it ends. Its own word,
/// unlike its screen, which redraws now and then while idle.
public enum CodexTurn {
    /// How much of the end of the rollout to read: a turn's events are well within this.
    public static let tailBytes = 256 * 1024

    /// True in a turn, false between turns, nil when `tail` has no turn event.
    public static func busy(tail: String) -> Bool? {
        for line in tail.split(separator: "\n").reversed() where line.containsBytes("\"event_msg\"") {
            guard let data = line.data(using: .utf8),
                  let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                  object["type"] as? String == "event_msg",
                  let payload = object["payload"] as? [String: Any] else { continue }
            switch payload["type"] as? String {
            case "task_started": return true
            case "task_complete", "turn_aborted": return false
            default: continue
            }
        }
        return nil
    }

    /// Reads the end of the rollout at `path`; nil when unreadable or it has no turn event yet.
    public static func busy(rolloutAt path: String) -> Bool? {
        guard let handle = FileHandle(forReadingAtPath: path) else { return nil }
        defer { try? handle.close() }
        guard let size = try? handle.seekToEnd() else { return nil }
        try? handle.seek(toOffset: size > UInt64(tailBytes) ? size - UInt64(tailBytes) : 0)
        guard let data = try? handle.readToEnd() else { return nil }
        return busy(tail: String(decoding: data, as: UTF8.self))
    }
}
