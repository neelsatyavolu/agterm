import Foundation

/// Pi's default store is per project; a configured session directory is shared. Use the
/// absolute filename for tab ownership and resume, even for user-named session files.
public final class PiSessions {
    private let home: URL
    private let agentDir: String?
    private var headers: [URL: (created: Date, id: String, cwd: String?)] = [:]

    public init(home: URL, agentDir: String? = ProcessInfo.processInfo.environment["PI_CODING_AGENT_DIR"]) {
        self.home = home
        self.agentDir = agentDir
    }

    public func conversation(for target: AgentConversation.Target) -> AgentConversation? {
        let args = target.argv
        guard !args.contains("--no-session") else { return nil }
        let cwd = URL(fileURLWithPath: target.cwd, isDirectory: true)
        func resolve(_ path: String) -> URL {
            if path == "~" { return home }
            if path.hasPrefix("~/") { return home.appendingPathComponent(String(path.dropFirst(2))) }
            return URL(fileURLWithPath: path, relativeTo: cwd).absoluteURL.standardizedFileURL
        }
        func setting(_ root: URL) -> String? {
            let file = root.appendingPathComponent("settings.json")
            guard let attributes = TranscriptFile.attributes(file.path),
                  attributes[.type] as? FileAttributeType == .typeRegular,
                  let data = try? Data(contentsOf: file),
                  let settings = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return nil }
            return settings["sessionDir"] as? String
        }

        let session = Self.value("--session", in: args)
        if let path = target.piSessionFile ?? session.flatMap({ Self.isPath($0) ? $0 : nil }) {
            guard let exact = read(resolve(path)), !target.taken.contains(exact.id) else { return nil }
            return exact
        }
        let root = resolve(agentDir.flatMap { $0.isEmpty ? nil : $0 } ?? "~/.pi/agent")
        let directory: URL
        if let custom = Self.value("--session-dir", in: args) ?? setting(cwd.appendingPathComponent(".pi")) ?? setting(root) {
            directory = resolve(custom)
        } else {
            let name = target.cwd.drop { $0 == "/" }.map { "/\\:".contains($0) ? "-" : String($0) }.joined()
            directory = root.appendingPathComponent("sessions/--\(name)--")
        }
        let files = (try? FileManager.default.contentsOfDirectory(at: directory, includingPropertiesForKeys: nil)) ?? []
        let all = files.filter { $0.pathExtension == "jsonl" }.compactMap { read($0) }
        if let session {
            let matched = all.filter { headers[$0.files[0]]?.id.hasPrefix(session) == true }
            guard matched.count == 1, let exact = matched.first, !target.taken.contains(exact.id) else { return nil }
            return exact
        }
        if args.contains("--continue") || args.contains("-c") {
            guard let latest = all.max(by: { $0.changed < $1.changed }), !target.taken.contains(latest.id) else { return nil }
            return latest
        }
        var local = all.filter { headers[$0.files[0]]?.cwd.map { $0 == target.cwd } ?? true }
        // --fork names the source; only the newly created copy belongs to this tab.
        var selection = target
        if let source = Self.value("--fork", in: args) {
            selection.argv = []
            if Self.isPath(source) {
                let path = resolve(source).resolvingSymlinksInPath().path
                local.removeAll { $0.id == path }
            } else {
                local.removeAll { headers[$0.files[0]]?.id.hasPrefix(source) == true }
            }
        }
        return AgentConversation.pick(from: local, for: selection)
    }

    static func value(_ flag: String, in argv: [String]) -> String? {
        guard let i = argv.lastIndex(of: flag), i + 1 < argv.count else { return nil }
        let value = argv[i + 1]
        return !value.isEmpty && !value.hasPrefix("-") ? value : nil
    }

    static func isPath(_ value: String) -> Bool {
        value.contains("/") || value.contains("\\") || value.hasSuffix(".jsonl")
    }

    private func read(_ path: URL) -> AgentConversation? {
        let file = path.resolvingSymlinksInPath()
        guard let attrs = try? FileManager.default.attributesOfItem(atPath: file.path), attrs[.type] as? FileAttributeType == .typeRegular,
              let created = attrs[.creationDate] as? Date, let changed = attrs[.modificationDate] as? Date else { return nil }
        if headers[file]?.created != created {
            guard let handle = try? FileHandle(forReadingFrom: file) else { return nil }
            defer { try? handle.close() }
            // omp keeps the title on a line above the header.
            guard let start = try? handle.read(upToCount: 8192),
                  let header = start.split(separator: 10, maxSplits: 2).prefix(2).lazy
                      .compactMap({ try? JSONSerialization.jsonObject(with: $0) as? [String: Any] }).first(where: { $0["type"] as? String == "session" }),
                  let id = header["id"] as? String else { return nil }
            headers[file] = (created, id, header["cwd"] as? String)
        }
        return AgentConversation(id: file.path, created: created, changed: changed, files: [file])
    }
}
