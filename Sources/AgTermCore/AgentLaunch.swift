import Foundation

/// A project registered in agmux (~/.agmux/agmux.db, table `projects`). agterm reuses agmux's
/// ids so agents in both apps share one project memory.
public struct AgmuxProject: Equatable, Sendable {
    public let id: String
    public let repoPath: String

    public init(id: String, repoPath: String) {
        self.id = id
        self.repoPath = repoPath
    }

    /// The project whose folder contains `cwd`, preferring the deepest one (agmux's rule).
    public static func match(_ cwd: String, in projects: [AgmuxProject]) -> AgmuxProject? {
        projects
            .filter { cwd == $0.repoPath || cwd.hasPrefix($0.repoPath.hasSuffix("/") ? $0.repoPath : $0.repoPath + "/") }
            .max { $0.repoPath.count < $1.repoPath.count }
    }

    /// For when agmux isn't installed: the git repo containing `cwd`, with an id made from its
    /// path, so every tab in it shares one memory. Nil outside a repo. (With agmux installed only
    /// agmux's own projects are used, as in agmux.)
    public static func standalone(_ cwd: String, isRepoRoot: (String) -> Bool) -> AgmuxProject? {
        var dir = (cwd as NSString).standardizingPath
        while true {
            if isRepoRoot(dir) {
                let digest = SHA256.digest(Array(dir.utf8)).prefix(8).map { String(format: "%02x", $0) }.joined()
                return AgmuxProject(id: "agterm-" + digest, repoPath: dir)
            }
            let parent = (dir as NSString).deletingLastPathComponent
            if parent == dir || parent.isEmpty { return nil }
            dir = parent
        }
    }

    /// The environment agmux gives its memory server for this project.
    public func memoryEnv(home: String, sessionID: String) -> [String: String] {
        memoryEnv(dataDir: "\(home)/.agmux/projects/\(id)", sessionID: sessionID)
    }

    /// The same, with the per-project stores in `dataDir` (agterm's own folder without agmux) and
    /// the Markdown copies in `projectionDir` (default: the repo's .agmux folder, as agmux does).
    public func memoryEnv(dataDir data: String, sessionID: String, projectionDir: String? = nil) -> [String: String] {
        let markdown = projectionDir ?? "\(repoPath)/.agmux"
        return [
            "AGMUX_PROJECT_ID": id,
            "AGMUX_MEMORY_STORE": "\(data)/memory.json",
            "AGMUX_HANDOFF_STORE": "\(data)/handoffs.json",
            "AGMUX_MEMORY_MD": "\(markdown)/MEMORY.md",
            "AGMUX_SESSIONS_MD": "\(markdown)/SESSIONS.md",
            "AGMUX_SESSION_ID": sessionID,
        ]
    }
}

public struct MCPServer: Equatable, Sendable {
    public let name: String
    public let command: String
    public let args: [String]
    public let env: [String: String]

    public init(name: String, command: String, args: [String], env: [String: String]) {
        self.name = name
        self.command = command
        self.args = args
        self.env = env
    }
}

/// The extra arguments agterm adds when you start an agent, the same ones agmux passes.
public enum AgentLaunch {
    /// `path` and each folder above it, ending at "/". Empty for a relative path, such as the ""
    /// the working directory reads as when it was deleted or macOS privacy blocks it: walking a
    /// relative URL up only appends "..", forever.
    public static func folders(upFrom path: String) -> [String] {
        guard path.hasPrefix("/") else { return [] }
        var dir = (path as NSString).standardizingPath, folders = [dir]
        while dir != "/" {
            let parent = (dir as NSString).deletingLastPathComponent
            guard parent != dir, !parent.isEmpty else { break }
            dir = parent
            folders.append(dir)
        }
        return folders
    }

    /// Claude Code subcommands that don't start a session.
    static let claudeSubcommands: Set<String> = [
        "mcp", "config", "update", "doctor", "install", "migrate-installer", "setup-token", "plugin", "plugins",
        "auth", "login", "logout", "agents", "help",
    ]

    /// Arguments for `claude`, or nil to run it unchanged. Uses no --strict-mcp-config, so the
    /// user's own MCP servers keep working. With no servers, only the instructions are added.
    public static func claude(userArgs: [String], servers: [MCPServer], instructions: String) -> [String]? {
        if let first = userArgs.first, claudeSubcommands.contains(first) { return nil }
        var args: [String] = []
        if !servers.isEmpty {
            var config: [String: Any] = [:]
            for server in servers {
                config[server.name] = ["command": server.command, "args": server.args, "env": server.env]
            }
            guard let data = try? JSONSerialization.data(withJSONObject: ["mcpServers": config], options: [.sortedKeys]) else { return nil }
            args = ["--mcp-config", String(decoding: data, as: UTF8.self)]
        }
        if !instructions.isEmpty, !userArgs.contains("--append-system-prompt") {
            args += ["--append-system-prompt", instructions]
        }
        return args.isEmpty ? nil : args + userArgs
    }

    /// First lines of the instruction blocks agterm gives agents; the joined instructions start
    /// with one of them. Keep in step with the blocks (`addingMCP` checks this in debug builds).
    /// The memory and consult ones are from versions with separate memory and consult servers: tabs saved then
    /// still carry them.
    public static let instructionHeadings = [
        AgtermMCP.heading,
        "## Project memory (agmux-memory)", "## Other agents on this Mac (consult)", "## Perch browser",
        "## Other computers (agterm-remote)",
    ]

    /// Whether `text` is instructions agterm wrote, rather than a system prompt of your own.
    public static func isAgtermInstructions(_ text: String) -> Bool {
        instructionHeadings.contains { text.hasPrefix($0 + "\n") }
    }

    /// How many of Claude's leading arguments `claude(userArgs:…)` added: its inline MCP config
    /// and its instructions, which always come before your own arguments.
    public static func claudeAddedArgumentCount(_ args: [String]) -> Int {
        var count = 0
        if args.count >= 2, args[0] == "--mcp-config", args[1].hasPrefix(#"{"mcpServers":"#) { count = 2 }
        if args.count >= count + 2, args[count] == "--append-system-prompt", isAgtermInstructions(args[count + 1]) {
            count += 2
        }
        return count
    }

    /// Arguments for `codex`: one `-c mcp_servers.<name>={…}` override per server.
    /// `instructions` go in as `developer_instructions` unless the arguments already set them.
    public static func codex(userArgs: [String], servers: [MCPServer], instructions: String = "") -> [String]? {
        var overrides = servers.flatMap { server -> [String] in
            let args = server.args.map(toml).joined(separator: ", ")
            let env = server.env.sorted { $0.key < $1.key }.map { "\($0.key) = \(toml($0.value))" }.joined(separator: ", ")
            return ["-c", "mcp_servers.\(server.name)={ command = \(toml(server.command)), args = [\(args)], env = { \(env) } }"]
        }
        if !instructions.isEmpty, !userArgs.contains(where: { $0.contains("developer_instructions") }) {
            overrides += ["-c", "developer_instructions=\(toml(instructions))"]
        }
        return overrides.isEmpty ? nil : overrides + userArgs
    }

    /// Whether a Codex config.toml sets its own `developer_instructions`, which agterm leaves alone.
    public static func codexHasDeveloperInstructions(_ toml: String) -> Bool {
        toml.split(separator: "\n").contains { $0.trimmingCharacters(in: .whitespaces).hasPrefix("developer_instructions") }
    }

    /// MCP server names already in a Codex config.toml, so agterm doesn't add a duplicate.
    public static func codexServerNames(_ toml: String) -> Set<String> {
        var names = Set<String>()
        for line in toml.split(separator: "\n") {
            let trimmed = line.trimmingCharacters(in: .whitespaces)
            guard trimmed.hasPrefix("[mcp_servers."), trimmed.hasSuffix("]") else { continue }
            let key = trimmed.dropFirst("[mcp_servers.".count).dropLast()
            if let quote = key.first, quote == "\"" || quote == "'" {
                names.insert(String(key.dropFirst().prefix { $0 != quote }))
            } else {
                names.insert(String(key.prefix { $0 != "." }))
            }
        }
        return names
    }

    private static func toml(_ s: String) -> String {
        "\"" + s.replacingOccurrences(of: "\\", with: "\\\\").replacingOccurrences(of: "\"", with: "\\\"")
            .replacingOccurrences(of: "\n", with: "\\n") + "\""
    }
}
