import AgTermCore
import AgTermSessionKit
import Foundation

/// The calls behind agterm's own MCP tools (docs/agterm-mcp.md): this app and the caller's tab,
/// opening, reading, typing into and closing tabs, notifications and usage. An agent can read any
/// tab but only types into and closes tabs agents opened from its own tab, so it can't answer
/// another agent's permission prompts.
extension TeamSessions {
    static let features = ["tabs", "notify", "usage"]

    /// Answers the app calls; false for anything else.
    func serveTabs(_ method: String, _ params: [String: Any], _ reply: @escaping LineRPCServer.Reply) -> Bool {
        let result: () throws -> Any
        switch method {
        case "app.status": result = { self.appStatus(params) }
        case "tabs.list": result = { ["tabs": self.tabs().map(self.describe)] }
        case "tabs.open": result = { try self.openTab(params) }
        case "tabs.read": result = { try self.readTab(params) }
        case "tabs.type": result = { try self.type(params) }
        case "tabs.close": result = { try self.closeTab(params) }
        case "user.notify": result = { try self.notify(params) }
        case "usage.get": result = { self.usage() }
        default: return false
        }
        do { reply(.success(try result())) } catch { reply(.failure(error)) }
        return true
    }

    private func appStatus(_ params: [String: Any]) -> [String: Any] {
        var status: [String: Any] = [
            "app": "agterm", "system": "macOS", "computer": Host.current().localizedName ?? "this Mac",
            "version": Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "dev",
            "features": Self.features, "signed_in_to_teams": TeamsAccount.shared.token != nil,
            "paired_computers": MacPairings.all.map(\.name),
        ]
        if let tab = callerTab(params) { status["tab"] = describe(tab) }
        return status
    }

    private func describe(_ tab: TerminalSession) -> [String: Any] {
        tab.pollProcess()
        var row: [String: Any] = ["tab_id": tab.tabID, "title": tab.topic, "cwd": tab.cwd]
        row["agent"] = tab.agentName
        row["branch"] = tab.git?.branch
        if tab.agentName != nil { row["status"] = TeamSessionsWire.reportedStatus(tab.status) } else { row["running"] = tab.isRunningProgram }
        if openedTabs[tab.tabID] != nil { row["opened_by_agent"] = true }
        return row
    }

    private func find(_ params: [String: Any]) throws -> TerminalSession {
        let id = params["tab_id"] as? String ?? ""
        guard let tab = tabs().first(where: { $0.tabID == id }) else {
            throw LineRPCServer.Failure("No tab \(id) on this Mac; read_tab without tab_id lists them.")
        }
        return tab
    }

    /// The tab, if the caller's tab opened it.
    private func findOwn(_ params: [String: Any]) throws -> TerminalSession {
        let tab = try find(params)
        guard let caller = callerTab(params), openedTabs[tab.tabID] == caller.tabID else {
            throw LineRPCServer.Failure("You didn't open that tab. For another agent's tab use send_message.")
        }
        return tab
    }

    private func openTab(_ params: [String: Any]) throws -> [String: Any] {
        guard let caller = callerTab(params) else { throw LineRPCServer.Failure("agterm can't tell which tab you run in, so it can't open one for you.") }
        let live = Set(tabs().map(\.tabID))
        openedTabs = openedTabs.filter { live.contains($0.key) }
        guard openedTabs.count < AgtermMCP.maxOpenedTabs else {
            throw LineRPCServer.Failure("Agents already have \(openedTabs.count) tabs open; close some with close_tab first.")
        }
        let cwd = params["cwd"] as? String ?? caller.cwd
        var isFolder: ObjCBool = false
        guard cwd.hasPrefix("/"), FileManager.default.fileExists(atPath: cwd, isDirectory: &isFolder), isFolder.boolValue else {
            throw LineRPCServer.Failure("\(cwd) isn't a folder on this Mac.")
        }
        var command = params["command"] as? String
        if let name = params["agent"] as? String {
            guard let agent = AgentKind.named(name) else {
                throw LineRPCServer.Failure("agterm doesn't know the agent \(name). It knows \(AgentKind.all.map(\.id).joined(separator: ", ")).")
            }
            let prompt = (params["prompt"] as? String).flatMap { $0.isEmpty ? nil : $0 }
            guard let line = AgtermMCP.startLine(agent: agent, promptFile: try prompt.map(Self.savePrompt)) else {
                throw LineRPCServer.Failure("agterm can't give \(agent.title) a first prompt. Open it without one, then use send_message once it's ready.")
            }
            command = line
        }
        guard let tab = openTabInWindow?(cwd, command, params["focus"] as? Bool ?? false) else { throw LineRPCServer.Failure("agterm's window is closed.") }
        if let title = (params["title"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines), !title.isEmpty { tab.name = title }
        openedTabs[tab.tabID] = caller.tabID
        return ["tab_id": tab.tabID, "cwd": tab.cwd]
    }

    /// Writes a first prompt where only you can read it, and drops ones a day old.
    private static func savePrompt(_ text: String) throws -> String {
        let dir = AgentIntegration.supportDir.appendingPathComponent("mcp/prompts", isDirectory: true)
        let files = FileManager.default
        try files.createDirectory(at: dir, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
        for old in (try? files.contentsOfDirectory(at: dir, includingPropertiesForKeys: [.contentModificationDateKey])) ?? [] {
            if let date = try? old.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate, date < Date().addingTimeInterval(-86_400) {
                try? files.removeItem(at: old)
            }
        }
        let file = dir.appendingPathComponent(UUID().uuidString + ".txt")
        try Data(text.utf8).write(to: file, options: .atomic)
        try files.setAttributes([.posixPermissions: 0o600], ofItemAtPath: file.path)
        return file.path
    }

    private func readTab(_ params: [String: Any]) throws -> [String: Any] {
        let tab = try find(params)
        let lines = min(max((params["lines"] as? NSNumber)?.intValue ?? 100, 1), AgtermMCP.maxReadLines)
        var row = describe(tab)
        // A screen more than asked, since the rows below the last line of text are empty.
        let text = tab.recentText(rows: lines + tab.view.getTerminal().rows)
        row["text"] = text.split(separator: "\n", omittingEmptySubsequences: false).suffix(lines).joined(separator: "\n")
        return row
    }

    private func type(_ params: [String: Any]) throws -> [String: Any] {
        let tab = try findOwn(params)
        if let name = params["key"] as? String {
            guard let key = AgtermMCP.key(name) else { throw LineRPCServer.Failure("Unknown key \(name).") }
            tab.view.send(txt: key)
        } else if let text = params["text"] as? String, !text.isEmpty {
            let enter = params["enter"] as? Bool ?? true
            let typed = enter && tab.agentName != nil ? ChatInput.closingList(text) : text
            tab.view.send(txt: DropText.wrap(typed, bracketed: tab.view.getTerminal().bracketedPasteMode))
            if enter {
                // Apart from the text, so an agent takes it as Enter rather than part of the paste.
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) { tab.view.send(txt: "\r") }
            }
        } else {
            throw LineRPCServer.Failure("Nothing to type.")
        }
        return ["ok": true]
    }

    private func closeTab(_ params: [String: Any]) throws -> [String: Any] {
        let tab = try findOwn(params)
        openedTabs[tab.tabID] = nil
        closeTabInWindow?(tab)
        return ["ok": true]
    }

    private func notify(_ params: [String: Any]) throws -> [String: Any] {
        guard let tab = callerTab(params) else { throw LineRPCServer.Failure("agterm can't tell which tab you run in.") }
        let message = (params["message"] as? String ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        guard !message.isEmpty else { throw LineRPCServer.Failure("The message is empty.") }
        Notifier.shared.post(title: params["title"] as? String ?? tab.topic, body: String(message.prefix(300)), tabID: tab.tabID)
        return ["ok": true]
    }

    private func usage() -> [String: Any] {
        let iso = ISO8601DateFormatter()
        let rows = tabs().compactMap { tab -> [String: Any]? in
            guard let agent = tab.agentName, let usage = tab.agentUsage else { return nil }
            var row: [String: Any] = ["tab_id": tab.tabID, "agent": agent, "title": tab.topic, "tokens": usage.tokens,
                                      "cost_usd": (usage.costUSD * 100).rounded() / 100]
            row["model"] = usage.model
            if usage.costIncomplete { row["cost_is_partial"] = true }
            return row
        }
        let limits = AccountProvider.allCases.flatMap { provider in
            UsageMonitor.shared.ids(provider).compactMap { id -> [String: Any]? in
                guard let reading = UsageMonitor.shared.reading(provider, id) else { return nil }
                return ["agent": provider.rawValue, "plan": reading.plan ?? "", "checked_at": iso.string(from: reading.checkedAt),
                        "windows": reading.windows.map { window -> [String: Any] in
                            var row: [String: Any] = ["name": window.name, "used_percent": window.usedPercent.rounded()]
                            row["resets_at"] = window.resetsAt.map(iso.string)
                            return row
                        }]
            }
        }
        return ["tabs": rows, "limits": limits]
    }
}
