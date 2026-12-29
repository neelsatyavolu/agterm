import AgTermCore
import Darwin
import Foundation
import SQLite3

/// agterm's MCP server and how each agent gets it. agterm always runs its own copy (Resources/mcp),
/// never agmux's app bundle, so agmux can be uninstalled.
extension AgentIntegration {
    static var wantMemory: Bool { UserDefaults.standard.object(forKey: memoryKey) as? Bool ?? true }
    static var wantConsult: Bool { UserDefaults.standard.object(forKey: consultKey) as? Bool ?? true }

    /// `userArgs` with agterm's servers added for `agent`, or nil to run them unchanged. OpenCode
    /// and Kilo get theirs through an environment variable instead, set here.
    static func addingMCP(agent: String, userArgs: [String], env: [String: String]) -> [String]? {
        guard AgentMCPLaunch.supported.contains(agent) else { return nil }
        let cwd = FileManager.default.currentDirectoryPath
        var configured = configuredServers(for: agent, cwd: cwd)
        let inline = AgentMCPLaunch.inlineConfigVariable(agent).flatMap { env[$0] }
        if let inline {
            configured.formUnion(AgentMCPLaunch.serverNames(Data(inline.utf8), key: "mcp"))
        }
        let own = agtermServer(cwd: cwd, env: env, configured: configured)
        // Perch's browser tools, with this tab as the agent's session (PerchLink).
        let perch = PerchLink.mcpServer(agent: agent, tabID: env["AGTERM_TAB_ID"], cwd: cwd, configured: configured)
        var servers = [own, perch].compactMap { $0 }
        // Cursor namespaces plugin tools, so a second plugin entry cannot override user settings.
        if agent != "cursor-agent", let own, let retired = AgtermMCP.retiredMemory(for: own, configured: configured) {
            servers.append(retired)
        }
        let instructions = [own.map { AgtermMCP.instructions(server: $0.name, agents: wantConsult, memory: savedMemory(cwd), configured: configured) },
                            perch == nil ? nil : Perch.instructions,
                            RemoteInstructions.text(MacPairings.computers)].compactMap { $0 }.joined(separator: "\n\n")
        // A reopened Claude tab recognises these by their heading, so it can leave them out.
        assert(instructions.isEmpty || AgentLaunch.isAgtermInstructions(instructions), "new instruction heading")
        switch agent {
        case "pi":
            guard let own, let bundle = own.args.first else { return nil }
            let path = URL(fileURLWithPath: bundle).deletingLastPathComponent().appendingPathComponent("pi-extension.mjs").path
            guard let args = AgentMCPLaunch.pi(userArgs: userArgs, extensionPath: path) else { return nil }
            for (key, value) in own.env { setenv(key, value, 1) }
            setenv("AGTERM_PI_BUNDLE", bundle, 1)
            setenv("AGTERM_PI_NODE", own.command, 1)
            setenv("AGTERM_PI_INSTRUCTIONS", instructions, 1)
            if let tab = env["AGTERM_TAB_ID"] { setenv("AGTERM_PI_RECORD", piRecord(tab).path, 1) }
            return args
        case "claude":
            return AgentLaunch.claude(userArgs: userArgs, servers: servers, instructions: instructions)
        case "codex":
            return AgentLaunch.codex(userArgs: userArgs, servers: servers, instructions: codexHasOwnInstructions ? "" : instructions)
        default:
            break
        }
        guard !servers.isEmpty else { return nil }
        let tab = env["AGTERM_TAB_ID"]
        switch agent {
        case "omp":
            guard let dir = writePlugin(AgentMCPLaunch.ompPlugin(servers: servers), in: "omp-plugins", tabID: tab) else { return nil }
            return AgentMCPLaunch.omp(userArgs: userArgs, pluginDir: dir, instructionsFile: instructions.isEmpty ? nil : instructionsFile(instructions, tabID: tab))
        case "amp":
            return AgentMCPLaunch.amp(userArgs: userArgs, servers: servers)
        case "cursor-agent":
            guard let dir = writePlugin(AgentMCPLaunch.cursorPlugin(servers: servers, instructions: instructions), in: "cursor-plugins", tabID: tab) else { return nil }
            return AgentMCPLaunch.cursor(userArgs: userArgs, pluginDir: dir)
        default:
            // Keep unrelated inline settings when retiring an old memory registration.
            guard let variable = AgentMCPLaunch.inlineConfigVariable(agent), inline == nil || configured.contains("agmux-memory"),
                  let config = AgentMCPLaunch.openCodeConfig(servers: servers, instructionsFile: instructions.isEmpty ? nil : instructionsFile(instructions, tabID: tab), existing: inline)
            else { return nil }
            setenv(variable, config, 1)
            guard agent == "opencode", let real = findOnPath(agent, excluding: binDir.path) else { return nil }
            return AgentMCPLaunch.openCode(userArgs: userArgs, majorVersion: majorVersion(real))
        }
    }

    /// What's saved for `cwd`'s repo now, "" when nothing is; nil outside a repo or with memory off.
    /// Agents use memory they can already see, and skip a step that asks them to go and list it.
    private static func savedMemory(_ cwd: String) -> String? {
        guard wantMemory, let memory = projectMemory(cwd) else { return nil }
        return ProjectMemoryDigest.render(memory: FileManager.default.contents(atPath: memory.store),
                                          handoffs: FileManager.default.contents(atPath: memory.handoffStore)) ?? ""
    }

    /// agterm's MCP server for an agent started in `cwd`: other agents, project memory, tabs and
    /// paired computers, all through the app's socket. Nil without Node.js 22 or later.
    private static func agtermServer(cwd: String, env: [String: String], configured: Set<String>) -> MCPServer? {
        guard wantMemory || wantConsult, let bundle = mcpBundle(), let node = findOnPath("node", excluding: nil),
              majorVersion(node) >= 22 else { return nil }
        var serverEnv = ["PATH": env["PATH"] ?? "", "AGTERM_TEAM_SOCK": TeamSessions.socketPath]
        let tab = env["AGTERM_TAB_ID"]
        serverEnv["AGTERM_TAB_ID"] = tab
        if !wantConsult { serverEnv["AGTERM_AGENT_TOOLS"] = "0" }
        if !MacPairings.computers.isEmpty { serverEnv["AGTERM_COMPUTERS"] = "1" }
        if let memory = projectMemory(cwd) {
            serverEnv["AGMUX_PROJECT_ID"] = memory.project.id
            if wantMemory { serverEnv.merge(memory.env(sessionID: "agterm-" + (tab ?? UUID().uuidString))) { _, new in new } }
        }
        return MCPServer(name: AgtermMCP.serverName(configured: configured), command: node, args: [bundle], env: serverEnv)
    }

    /// The project and store for `cwd`: agmux's for folders in agmux's database (read even when
    /// agmux itself is gone), else the git repo's own in agterm's Application Support folder.
    static func projectMemory(_ cwd: String) -> ProjectMemory? {
        let files = FileManager.default
        return ProjectMemory.resolve(
            cwd: cwd, agmuxProjects: agmuxProjects(), home: NSHomeDirectory(),
            agtermProjectsDir: supportDir.appendingPathComponent("projects").path,
            isRepoRoot: { files.fileExists(atPath: $0 + "/.git") },
            modified: { (try? files.attributesOfItem(atPath: $0))?[.modificationDate] as? Date })
    }

    static func piRecord(_ tab: String) -> URL {
        supportDir.appendingPathComponent("pi").appendingPathComponent(fileName(tab) + ".json")
    }

    // MARK: Files

    /// The MCP server agterm ships (Resources/mcp); it also answers questions about this Mac's
    /// sessions with `--answer-team-ask`.
    static func mcpBundle() -> String? {
        guard let path = Bundle.main.resourceURL?.appendingPathComponent("mcp/\(AgtermMCP.bundle)").path,
              FileManager.default.fileExists(atPath: path) else { return nil }
        return path
    }

    /// The instructions as a file for one tab, for agents that take instruction files (OpenCode,
    /// Kilo). Per tab, as the memory digest differs by repo.
    private static func instructionsFile(_ instructions: String, tabID: String?) -> String? {
        let root = supportDir.appendingPathComponent("mcp/instructions", isDirectory: true)
        removeWeekOld(in: root)
        let url = root.appendingPathComponent(fileName(tabID) + ".md")
        do {
            try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
            try (instructions + "\n").write(to: url, atomically: true, encoding: .utf8)
            return url.path
        } catch {
            return nil
        }
    }

    /// A tab id as a file name.
    private static func fileName(_ tabID: String?) -> String {
        let name = (tabID ?? UUID().uuidString).filter { $0.isLetter || $0.isNumber || $0 == "-" }
        return name.isEmpty ? UUID().uuidString : name
    }

    /// Drops the per-tab files and folders in `root` last changed a week or more ago.
    private static func removeWeekOld(in root: URL) {
        let files = FileManager.default
        let weekAgo = Date().addingTimeInterval(-7 * 24 * 3600)
        for old in (try? files.contentsOfDirectory(at: root, includingPropertiesForKeys: [.contentModificationDateKey])) ?? [] {
            if let date = try? old.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate, date < weekAgo {
                try? files.removeItem(at: old)
            }
        }
    }

    /// Writes agterm's Cursor or omp plugin for one tab (its servers carry the tab's session) and
    /// drops ones a week old. Returns the plugin folder.
    private static func writePlugin(_ plugin: [String: String], in folder: String, tabID: String?) -> String? {
        let root = supportDir.appendingPathComponent(folder, isDirectory: true)
        let files = FileManager.default
        removeWeekOld(in: root)
        let dir = root.appendingPathComponent(fileName(tabID), isDirectory: true)
        do {
            try? files.removeItem(at: dir)
            for (path, text) in plugin {
                let url = dir.appendingPathComponent(path)
                try files.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
                try text.write(to: url, atomically: true, encoding: .utf8)
            }
            return dir.path
        } catch {
            return nil
        }
    }

    /// Projects from agmux's database, read-only.
    static func agmuxProjects() -> [AgmuxProject] {
        let path = NSHomeDirectory() + "/.agmux/agmux.db"
        guard FileManager.default.fileExists(atPath: path) else { return [] }
        var db: OpaquePointer?
        guard sqlite3_open_v2(path, &db, SQLITE_OPEN_READONLY, nil) == SQLITE_OK else {
            sqlite3_close(db)
            return []
        }
        defer { sqlite3_close(db) }
        sqlite3_busy_timeout(db, 300)
        var statement: OpaquePointer?
        guard sqlite3_prepare_v2(db, "SELECT id, repo_path FROM projects", -1, &statement, nil) == SQLITE_OK else { return [] }
        defer { sqlite3_finalize(statement) }
        var projects: [AgmuxProject] = []
        while sqlite3_step(statement) == SQLITE_ROW {
            guard let id = sqlite3_column_text(statement, 0), let repo = sqlite3_column_text(statement, 1) else { continue }
            projects.append(AgmuxProject(id: String(cString: id), repoPath: String(cString: repo)))
        }
        return projects
    }

    /// MCP server names the user already gave this agent, so agterm doesn't add a second copy.
    /// The user's Codex config.toml sets `developer_instructions`; agterm doesn't replace them.
    private static var codexHasOwnInstructions: Bool {
        let codexHome = ProcessInfo.processInfo.environment["CODEX_HOME"] ?? NSHomeDirectory() + "/.codex"
        let toml = (try? String(contentsOfFile: codexHome + "/config.toml", encoding: .utf8)) ?? ""
        return AgentLaunch.codexHasDeveloperInstructions(toml)
    }

    private static func configuredServers(for agent: String, cwd: String) -> Set<String> {
        let home = NSHomeDirectory()
        switch agent {
        case "claude":
            var names = Set<String>()
            let configDir = ProcessInfo.processInfo.environment["CLAUDE_CONFIG_DIR"] ?? home
            if let config = json(configDir + "/.claude.json") {
                names.formUnion((config["mcpServers"] as? [String: Any])?.keys ?? [:].keys)
                if let projects = config["projects"] as? [String: [String: Any]] {
                    for (dir, settings) in projects where cwd == dir || cwd.hasPrefix(dir + "/") {
                        names.formUnion((settings["mcpServers"] as? [String: Any])?.keys ?? [:].keys)
                    }
                }
            }
            for dir in AgentLaunch.folders(upFrom: cwd) where dir != "/" {
                if let mcp = json(dir + "/.mcp.json") {
                    names.formUnion((mcp["mcpServers"] as? [String: Any])?.keys ?? [:].keys)
                }
            }
            return names
        case "codex":
            let codexHome = ProcessInfo.processInfo.environment["CODEX_HOME"] ?? home + "/.codex"
            let toml = (try? String(contentsOfFile: codexHome + "/config.toml", encoding: .utf8)) ?? ""
            var names = AgentLaunch.codexServerNames(toml)
            for folder in AgentLaunch.folders(upFrom: cwd) where folder != "/" {
                if let config = try? String(contentsOfFile: folder + "/.codex/config.toml", encoding: .utf8) {
                    names.formUnion(AgentLaunch.codexServerNames(config))
                }
            }
            return names
        default:
            return AgentMCPLaunch.configFiles(agent: agent, home: home, cwd: cwd).reduce(into: Set<String>()) { names, file in
                if let data = FileManager.default.contents(atPath: file.path) {
                    names.formUnion(AgentMCPLaunch.serverNames(data, key: file.key))
                }
            }
        }
    }

    private static func json(_ path: String) -> [String: Any]? {
        guard let data = FileManager.default.contents(atPath: path) else { return nil }
        return (try? JSONSerialization.jsonObject(with: data)) as? [String: Any]
    }

    private static func majorVersion(_ program: String) -> Int {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: program)
        process.arguments = ["--version"]
        let pipe = Pipe()
        process.standardOutput = pipe
        process.standardError = FileHandle.nullDevice
        guard (try? process.run()) != nil else { return 0 }
        process.waitUntilExit()
        return AgentMCPLaunch.majorVersion(String(decoding: pipe.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self))
    }
}
