import AgTermCore
import Foundation
import SQLite3

/// OpenCode's and Kilo's database. OpenCode 2 has tables of its own in the same file, moved every older
/// conversation there and no longer writes the first ones, which Kilo still uses. In them a message's
/// parts are rows, except in a conversation that was moved, whose messages hold theirs.
extension AgentRecords {
    typealias Edit = (id: String, changed: Int, added: Int, removed: Int, written: String?)

    static func sessions(_ database: URL, cwd: String) -> [AgentConversation] {
        guard FileManager.default.fileExists(atPath: database.path) else { return [] }
        func read(_ table: String) -> [AgentConversation]? {
            let sql = "SELECT id, title, time_created, time_updated FROM \(table) WHERE directory = ? AND parent_id IS NULL ORDER BY time_updated DESC LIMIT 50"
            return AgyConversations.query(database, sql, bind: [cwd]) { row in
                func date(_ column: Int32) -> Date { Date(timeIntervalSince1970: Double(sqlite3_column_int64(row, column)) / 1000) }
                return AgentConversation(id: text(row, 0), created: date(2), changed: date(3), files: [database], title: text(row, 1))
            }
        }
        return read("session_v2") ?? read("session") ?? []
    }

    /// The conversation's messages and its subagents', written since `since` (milliseconds).
    static func messages(_ database: URL, session: String, since: Int) -> [(id: String, data: String, changed: Int)]? {
        func read(_ sessions: String, _ messages: String, role: String) -> [(id: String, data: String, changed: Int)]? {
            let sql = family(sessions) + """
                SELECT id, data, time_updated FROM \(messages) WHERE session_id IN (SELECT id FROM family) AND time_updated >= ?
                AND \(role) = 'assistant' ORDER BY time_created, id
                """
            return AgyConversations.query(database, sql, bind: [session, since]) { (text($0, 0), text($0, 1), Int(sqlite3_column_int64($0, 2))) }
        }
        return read("session_v2", "session_message", role: "type") ?? read("session", "message", role: "json_extract(data, '$.role')")
    }

    /// The edits in the same conversations; a new file's says nothing but its text.
    static func edits(_ database: URL, session: String, since: Int) -> [Edit]? {
        func read(_ sessions: String, _ parts: String) -> [Edit]? {
            let sql = family(sessions) + """
                SELECT id, time_updated, \(changed("additions")), \(changed("deletions")),
                    CASE WHEN COALESCE(json_extract(data, '$.tool'), json_extract(data, '$.name')) = 'write'
                    AND json_extract(data, '$.state.metadata.filediff') IS NULL THEN json_extract(data, '$.state.input.content') END
                FROM (\(parts)) WHERE session_id IN (SELECT id FROM family) AND time_updated >= ?
                AND json_extract(data, '$.type') = 'tool' AND json_extract(data, '$.state.status') = 'completed'
                AND COALESCE(json_extract(data, '$.tool'), json_extract(data, '$.name')) IN ('edit', 'multiedit', 'write', 'apply_patch', 'patch')
                """
            return AgyConversations.query(database, sql, bind: [session, since]) { row in
                func int(_ column: Int32) -> Int { Int(sqlite3_column_int64(row, column)) }
                return (text(row, 0), int(1), int(2), int(3), sqlite3_column_type(row, 4) == SQLITE_NULL ? nil : text(row, 4))
            }
        }
        return read("session_v2", """
            SELECT message_id || '-' || ordinal AS id, session_id, time_updated, data FROM session_part WHERE type = 'tool'
            UNION ALL SELECT m.id || '-' || c.key, m.session_id, m.time_updated, c.value
            FROM session_message m, json_each(m.data, '$.content') c WHERE m.type = 'assistant'
            """) ?? read("session", "SELECT id, session_id, time_updated, data FROM part")
    }

    /// The newest parts of one conversation (not its subagents'), oldest first, for the Chat view.
    static func parts(_ database: URL, session: String, limit: Int = 3_000) -> [OpenCodePart]? {
        func read(_ sql: String, _ bind: [Any]) -> [OpenCodePart]? {
            AgyConversations.query(database, sql, bind: bind) { row in
                OpenCodePart(message: text(row, 0), role: text(row, 1), created: Int(sqlite3_column_int64(row, 2)), model: text(row, 3),
                             error: text(row, 4), id: text(row, 5), data: text(row, 6))
            }?.reversed()
        }
        let error = "COALESCE(json_extract(m.data, '$.error.data.message'), json_extract(m.data, '$.error.message'), json_extract(m.data, '$.error.name'))"
        let model = "json_extract(m.data, '$.model.id')"
        // What you said has no parts, and a reply can fail before it has any.
        return read("""
            SELECT m.id, m.type, m.time_created, \(model), \(error), m.id || '-' || p.ordinal, p.data, m.seq AS seq, p.ordinal AS part
            FROM session_message m JOIN session_part p ON p.message_id = m.id WHERE m.session_id = ?1 AND m.type = 'assistant'
            UNION ALL SELECT m.id, m.type, m.time_created, \(model), \(error), m.id || '-' || c.key, c.value, m.seq, c.key
            FROM session_message m, json_each(m.data, '$.content') c WHERE m.session_id = ?1 AND m.type = 'assistant'
            UNION ALL SELECT m.id, m.type, m.time_created, NULL, \(error), m.id,
                CASE m.type WHEN 'user' THEN json_object('type', 'text', 'text', json_extract(m.data, '$.text')) END, m.seq, -1
            FROM session_message m WHERE m.session_id = ?1 AND (m.type = 'user' OR json_extract(m.data, '$.error') IS NOT NULL)
            ORDER BY seq DESC, part DESC LIMIT ?2
            """, [session, limit]) ?? read("""
            SELECT m.id, json_extract(m.data, '$.role'), m.time_created, json_extract(m.data, '$.modelID'), \(error), p.id, p.data
            FROM message m LEFT JOIN part p ON p.message_id = m.id WHERE m.session_id = ?
            ORDER BY m.time_created DESC, m.id DESC, p.id DESC LIMIT ?
            """, [session, limit])
    }

    /// `family`: the conversation bound first and its subagents'.
    private static func family(_ sessions: String) -> String {
        "WITH RECURSIVE family(id) AS (SELECT ? UNION SELECT s.id FROM \(sessions) s JOIN family f ON s.parent_id = f.id)\n"
    }

    /// Lines an edit added or removed: one number, or one for each file.
    private static func changed(_ count: String) -> String {
        """
        COALESCE(json_extract(data, '$.state.metadata.filediff.\(count)'), 0) + COALESCE((SELECT SUM(COALESCE(json_extract(e.value, '$.\(count)'),
            json_extract(e.value, '$.filediff.\(count)'))) FROM json_each(COALESCE(json_extract(data, '$.state.metadata.files'),
            json_extract(data, '$.state.metadata.results'), '[]')) e), 0)
        """
    }

    private static func text(_ row: OpaquePointer?, _ column: Int32) -> String {
        sqlite3_column_text(row, column).map { String(cString: $0) } ?? ""
    }
}
