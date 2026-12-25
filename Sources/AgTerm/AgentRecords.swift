import AgTermCore
import Foundation
import SQLite3

/// Finds and reads the conversation of a tab whose agent doesn't say which one it's in: OpenCode,
/// Kilo Code, Pi, Gemini CLI, Kimi Code and Droid. It's the one named on the command line, or the
/// newest this run started in its folder. Rather nothing than another tab's figures.
/// Used from one queue at a time.
final class AgentRecords {
    static let agents: Set<String> = ["opencode", "kilo", "pi", "gemini", "kimi", "droid"]

    private let home: URL
    /// The folder a conversation's first line names, by file: two folders can share a name on disk.
    private var folders: [URL: String] = [:]
    private var reads: [String: (tally: AgentTally, offsets: [URL: UInt64], since: Int, edited: Int)] = [:]

    init(home: URL = URL(fileURLWithPath: NSHomeDirectory())) { self.home = home }

    func read(_ target: AgentConversation.Target) -> (id: String, tally: AgentTally)? {
        guard let conversation = AgentConversation.pick(from: conversations(target), for: target) else { return nil }
        let key = target.agent + ":" + conversation.id
        var read = reads[key] ?? (AgentTally(), [:], 0, 0)
        switch target.agent {
        case "opencode", "kilo":
            guard let rows = Self.messages(conversation.files[0], session: conversation.id, since: read.since) else { return nil }
            rows.forEach { read.tally.add(openCode: $0.id, $0.data) }
            read.since = rows.map(\.changed).max() ?? read.since
            if let edits = Self.edits(conversation.files[0], session: conversation.id, since: read.edited) {
                edits.forEach { read.tally.add(openCodeEdit: $0.id, added: $0.added, removed: $0.removed, written: $0.written) }
                read.edited = edits.map(\.changed).max() ?? read.edited
                read.tally.readEdits = true
            }
        default:
            let sizes = conversation.files.map { ($0, TranscriptFile.attributes($0.path)?[.size] as? UInt64) }
            // One that got shorter was written anew.
            if sizes.contains(where: { file, size in size.map { $0 < read.offsets[file] ?? 0 } ?? false }) { read = (AgentTally(), [:], 0, 0) }
            for (file, size) in sizes {
                let offset = read.offsets[file] ?? 0
                guard let size, size > offset else { continue }
                var tally = read.tally
                guard let end = TranscriptFile.read(file.path, from: offset, line: { tally.feed($0, agent: target.agent) }) else { continue }
                (read.tally, read.offsets[file]) = (tally, end)
            }
            // Its totals are in a file of their own, which can come later than its first edit.
            if target.agent == "droid", let text = try? String(contentsOf: conversation.files[0].deletingPathExtension().appendingPathExtension("settings.json"), encoding: .utf8) {
                read.tally.set(droid: text)
            }
        }
        reads[key] = read
        return (conversation.id, read.tally)
    }

    // MARK: Which conversation

    private func conversations(_ target: AgentConversation.Target) -> [AgentConversation] {
        let cwd = target.cwd
        switch target.agent {
        case "opencode", "kilo":
            let data = ProcessInfo.processInfo.environment["XDG_DATA_HOME"].map(URL.init(fileURLWithPath:)) ?? home.appendingPathComponent(".local/share")
            return Self.sessions(data.appendingPathComponent("\(target.agent)/\(target.agent).db"), cwd: cwd)
        case "pi":
            let name = "--" + cwd.drop { $0 == "/" }.map { "/\\:".contains($0) ? "-" : String($0) }.joined() + "--"
            return files(in: ".pi/agent/sessions/" + name) { $0.pathExtension == "jsonl" && isIn(cwd, $0) }
        case "droid":
            return files(in: ".factory/sessions/" + cwd.replacingOccurrences(of: "/", with: "-")) { $0.pathExtension == "jsonl" && isIn(cwd, $0) }
        case "gemini":
            guard let projects = Self.json(home.appendingPathComponent(".gemini/projects.json"))?["projects"] as? [String: String],
                  let project = projects[cwd] else { return [] }
            return files(in: ".gemini/tmp/\(project)/chats") { $0.pathExtension == "jsonl" }
        case "kimi":
            let index = (try? String(contentsOf: home.appendingPathComponent(".kimi-code/session_index.jsonl"), encoding: .utf8)) ?? ""
            return index.split(separator: "\n").suffix(500).compactMap { line in
                guard let row = (try? JSONSerialization.jsonObject(with: Data(line.utf8))) as? [String: Any], row["workDir"] as? String == cwd,
                      let id = row["sessionId"] as? String, let dir = row["sessionDir"] as? String else { return nil }
                // Its subagents' records are beside its own.
                let agents = URL(fileURLWithPath: dir).appendingPathComponent("agents")
                let wires = Self.list(agents).map { $0.appendingPathComponent("wire.jsonl") }.filter { FileManager.default.fileExists(atPath: $0.path) }
                return Self.conversation(id: id, files: wires.sorted { $0.path < $1.path })
            }
        default:
            return []
        }
    }

    /// Whether its first line names `cwd`, or no folder at all.
    private func isIn(_ cwd: String, _ file: URL) -> Bool {
        if let known = folders[file] { return known == cwd }
        guard let handle = try? FileHandle(forReadingFrom: file) else { return false }
        defer { try? handle.close() }
        guard let start = try? handle.read(upToCount: 65_536), let line = start.split(separator: 0x0A, maxSplits: 1).first,
              let header = (try? JSONSerialization.jsonObject(with: line)) as? [String: Any], let named = header["cwd"] as? String else { return true }
        folders[file] = named
        return named == cwd
    }

    private func files(in folder: String, where keep: (URL) -> Bool) -> [AgentConversation] {
        Self.list(home.appendingPathComponent(folder)).filter(keep).compactMap { file in
            Self.conversation(id: file.deletingPathExtension().lastPathComponent, files: [file])
        }
    }

    private static func conversation(id: String, files: [URL]) -> AgentConversation? {
        let dates = files.compactMap { TranscriptFile.attributes($0.path) }
        guard let created = dates.compactMap({ $0[.creationDate] as? Date }).min(),
              let changed = dates.compactMap({ $0[.modificationDate] as? Date }).max() else { return nil }
        return AgentConversation(id: id, created: created, changed: changed, files: files)
    }

    private static func list(_ folder: URL) -> [URL] {
        (try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil)) ?? []
    }

    private static func json(_ file: URL) -> [String: Any]? {
        (try? Data(contentsOf: file)).flatMap { try? JSONSerialization.jsonObject(with: $0) } as? [String: Any]
    }

    // MARK: OpenCode's database

    private static func sessions(_ database: URL, cwd: String) -> [AgentConversation] {
        guard FileManager.default.fileExists(atPath: database.path) else { return [] }
        let sql = "SELECT id, title, time_created, time_updated FROM session WHERE directory = ? AND parent_id IS NULL ORDER BY time_updated DESC LIMIT 50"
        return AgyConversations.query(database, sql, bind: [cwd]) { row in
            func date(_ column: Int32) -> Date { Date(timeIntervalSince1970: Double(sqlite3_column_int64(row, column)) / 1000) }
            return AgentConversation(id: text(row, 0), created: date(2), changed: date(3), files: [database], title: text(row, 1))
        } ?? []
    }

    /// The conversation's messages and its subagents', written since `since` (milliseconds).
    private static func messages(_ database: URL, session: String, since: Int) -> [(id: String, data: String, changed: Int)]? {
        let sql = """
            WITH RECURSIVE family(id) AS (SELECT ? UNION SELECT s.id FROM session s JOIN family f ON s.parent_id = f.id)
            SELECT id, data, time_updated FROM message WHERE session_id IN (SELECT id FROM family) AND time_updated >= ?
            AND json_extract(data, '$.role') = 'assistant' ORDER BY time_created, id
            """
        return AgyConversations.query(database, sql, bind: [session, since]) { (text($0, 0), text($0, 1), Int(sqlite3_column_int64($0, 2))) }
    }

    /// The edits in the same conversations; a new file's says nothing but its text.
    private static func edits(_ database: URL, session: String, since: Int) -> [(id: String, changed: Int, added: Int, removed: Int, written: String?)]? {
        let sql = """
            WITH RECURSIVE family(id) AS (SELECT ? UNION SELECT s.id FROM session s JOIN family f ON s.parent_id = f.id)
            SELECT id, time_updated,
                COALESCE(json_extract(data, '$.state.metadata.filediff.additions'), 0) + COALESCE((SELECT SUM(COALESCE(json_extract(e.value, '$.additions'), json_extract(e.value, '$.filediff.additions'))) FROM json_each(COALESCE(json_extract(data, '$.state.metadata.files'), json_extract(data, '$.state.metadata.results'), '[]')) e), 0),
                COALESCE(json_extract(data, '$.state.metadata.filediff.deletions'), 0) + COALESCE((SELECT SUM(COALESCE(json_extract(e.value, '$.deletions'), json_extract(e.value, '$.filediff.deletions'))) FROM json_each(COALESCE(json_extract(data, '$.state.metadata.files'), json_extract(data, '$.state.metadata.results'), '[]')) e), 0),
                CASE WHEN json_extract(data, '$.tool') = 'write' AND json_extract(data, '$.state.metadata.filediff') IS NULL THEN json_extract(data, '$.state.input.content') END
            FROM part WHERE session_id IN (SELECT id FROM family) AND time_updated >= ?
            AND json_extract(data, '$.type') = 'tool' AND json_extract(data, '$.state.status') = 'completed'
            AND json_extract(data, '$.tool') IN ('edit', 'multiedit', 'write', 'apply_patch', 'patch')
            """
        return AgyConversations.query(database, sql, bind: [session, since]) { row in
            func int(_ column: Int32) -> Int { Int(sqlite3_column_int64(row, column)) }
            return (text(row, 0), int(1), int(2), int(3), sqlite3_column_type(row, 4) == SQLITE_NULL ? nil : text(row, 4))
        }
    }

    private static func text(_ row: OpaquePointer?, _ column: Int32) -> String {
        sqlite3_column_text(row, column).map { String(cString: $0) } ?? ""
    }
}
