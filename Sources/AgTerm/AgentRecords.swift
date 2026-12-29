import AgTermCore
import Foundation
import SQLite3

/// Finds and reads the conversation of a tab whose agent doesn't say which one it's in: OpenCode,
/// Kilo Code, Pi, omp, Gemini CLI, Kimi Code and Droid, and, for the Chat view only, Cursor Agent, Cline,
/// Auggie and Aider. It's the one named on the command line, or the newest this run started in its
/// folder. Rather nothing than another tab's figures.
/// Used from one queue at a time.
final class AgentRecords {
    static let agents: Set<String> = chatOnly.union(["opencode", "kilo", "pi", "omp", "gemini", "kimi", "droid"])
    /// These don't record tokens agterm can count.
    static let chatOnly: Set<String> = ["cursor-agent", "cline", "auggie", "aider"]

    private let home: URL
    private let pi: PiSessions
    /// The folder a conversation's first line names, by file: two folders can share a name on disk.
    private var folders: [URL: String] = [:]
    private var reads: [String: (tally: AgentTally, offsets: [URL: UInt64], since: Int, edited: Int)] = [:]

    init(home: URL = URL(fileURLWithPath: NSHomeDirectory())) {
        self.home = home
        pi = PiSessions(home: home)
    }

    func read(_ target: AgentConversation.Target) -> (id: String, file: URL?, tally: AgentTally)? {
        // omp's sessions are Pi's kind of file; which one is open it says itself.
        guard target.agent != "omp" || target.piSessionFile != nil else { return nil }
        let selected = ["pi", "omp"].contains(target.agent) ? pi.conversation(for: target) : AgentConversation.pick(from: conversations(target), for: target)
        guard var conversation = selected else { return nil }
        // Its subagents' are in a folder named like its own.
        if target.agent == "omp" { conversation.files += Self.list(conversation.files[0].deletingPathExtension()).filter { $0.pathExtension == "jsonl" } }
        // Kimi's subagents' files are beside its own.
        let file = conversation.files.first { $0.path.hasSuffix("/main/wire.jsonl") } ?? conversation.files.first
        if Self.chatOnly.contains(target.agent) { return (conversation.id, file, AgentTally()) }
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
                guard let end = TranscriptFile.read(file.path, from: offset, line: {
                    tally.feed($0, agent: target.agent, subagent: target.agent == "omp" && file != conversation.files[0] ? file.lastPathComponent : nil)
                }) else { continue }
                (read.tally, read.offsets[file]) = (tally, end)
            }
            // Its totals are in a file of their own, which can come later than its first edit.
            if target.agent == "droid", let text = try? String(contentsOf: conversation.files[0].deletingPathExtension().appendingPathExtension("settings.json"), encoding: .utf8) {
                read.tally.set(droid: text)
            }
        }
        reads[key] = read
        return (conversation.id, file, read.tally)
    }

    // MARK: Which conversation

    private func conversations(_ target: AgentConversation.Target) -> [AgentConversation] {
        let cwd = target.cwd
        switch target.agent {
        case "opencode", "kilo":
            let data = ProcessInfo.processInfo.environment["XDG_DATA_HOME"].map(URL.init(fileURLWithPath:)) ?? home.appendingPathComponent(".local/share")
            return Self.sessions(data.appendingPathComponent("\(target.agent)/\(target.agent).db"), cwd: cwd)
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
        case "cursor-agent":
            // Long paths get a shortened folder name ending in a hash, which can't be told from a sibling's.
            let project = cwd.split { !($0.isASCII && ($0.isLetter || $0.isNumber)) }.joined(separator: "-")
            let folder = home.appendingPathComponent(".cursor/projects/\(project)/agent-transcripts")
            return Self.list(folder).compactMap { dir in
                Self.conversation(id: dir.lastPathComponent, files: [dir.appendingPathComponent(dir.lastPathComponent + ".jsonl")])
            }
        case "cline":
            return Self.list(home.appendingPathComponent(".cline/data/sessions")).compactMap { dir in
                let base = dir.appendingPathComponent(dir.lastPathComponent)
                guard changed(base.appendingPathExtension("messages.json"), since: target.since),
                      Self.json(base.appendingPathExtension("json"))?["cwd"] as? String == cwd else { return nil }
                return Self.conversation(id: dir.lastPathComponent, files: [base.appendingPathExtension("messages.json")])
            }
        case "auggie":
            return Self.list(home.appendingPathComponent(".augment/sessions")).compactMap { file in
                guard file.pathExtension == "json", changed(file, since: target.since), auggieFolder(file) == cwd else { return nil }
                return Self.conversation(id: file.deletingPathExtension().lastPathComponent, files: [file])
            }
        case "aider":
            // One file for the whole repo; the chat shows its latest run.
            var dir = URL(fileURLWithPath: cwd)
            while dir.path != "/", !FileManager.default.fileExists(atPath: dir.appendingPathComponent(".git").path) { dir.deleteLastPathComponent() }
            let file = (dir.path == "/" ? URL(fileURLWithPath: cwd) : dir).appendingPathComponent(".aider.chat.history.md")
            guard changed(file, since: target.since) else { return [] }
            return [AgentConversation(id: file.path, created: target.since, changed: Date(), files: [file])]
        default:
            return []
        }
    }

    /// Whether `file` was written since the run began, before reading any of it.
    private func changed(_ file: URL, since: Date) -> Bool {
        (TranscriptFile.attributes(file.path)?[.modificationDate] as? Date).map { $0 >= since.addingTimeInterval(-2) } ?? false
    }

    /// The folder an Auggie conversation started in, which its first message carries.
    private func auggieFolder(_ file: URL) -> String? {
        if let known = folders[file] { return known }
        let first = (Self.json(file)?["chatHistory"] as? [[String: Any]])?.first?["exchange"] as? [String: Any]
        let found = (first?["request_nodes"] as? [[String: Any]])?.lazy.compactMap { node in
            ((node["ide_state_node"] as? [String: Any])?["current_terminal"] as? [String: Any])?["current_working_directory"] as? String
        }.first
        if let found { folders[file] = found }
        return found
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
}
