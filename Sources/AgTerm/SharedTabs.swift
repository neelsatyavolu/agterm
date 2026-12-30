import AgTermCore
import AgTermSessionKit
import AppKit
import CryptoKit

/// This Mac's tabs on another of your Macs (docs/pc-tabs.md): answers what the worker passes on from
/// a paired Mac (`WindowSocket`), as `mac_view.rs` does on a PC. The window is the only client the
/// sessions helper has for a tab, so a tab's output is copied from its terminal here and what the
/// other Mac types goes in the way your keys do. Listens only while other Macs may use this one,
/// and looks at the tabs only while one of them is watching. Main queue.
final class SharedTabs {
    static let shared = SharedTabs()
    /// How long `window.tabs` waits for something to change, and how often it looks meanwhile.
    private static let hold: TimeInterval = 25
    private static let look: TimeInterval = 0.5

    static var socketPath: String {
        SessionPaths.socket(stateDir: WorkspaceStore.fileURL.deletingLastPathComponent().path + "/window")
    }

    weak var controller: MainWindowController?
    private var listener: WireListener?
    private var clients: [ObjectIdentifier: WireConnection] = [:]
    private var viewers: [ObjectIdentifier: TabViewer] = [:]
    private var waiting: [(connection: WireConnection, id: Any, after: String, until: Date)] = []
    private var timer: Timer?

    /// Starts or stops listening, as Settings → Macs & PCs says.
    func update() {
        if MacWorker.isEnabled { listen() } else { stop() }
    }

    func listen() {
        guard listener == nil else { return }
        do {
            listener = try WireListener(path: Self.socketPath, queue: .main) { [weak self] in self?.accept($0) }
        } catch {
            NSLog("agterm: other Macs can't show this Mac's tabs: %@", "\(error)")
        }
    }

    func stop() {
        listener?.stop()
        listener = nil
        clients.values.forEach { $0.close() }
        clients.keys.forEach(gone)
    }

    private func accept(_ connection: WireConnection) {
        let key = ObjectIdentifier(connection)
        clients[key] = connection
        connection.onMessage = { [weak self, weak connection] message in
            guard let self, let connection else { return }
            self.received(message, from: connection)
        }
        connection.onClose = { [weak self] in self?.gone(key) }
        connection.startReading(queue: .main)
    }

    private func gone(_ key: ObjectIdentifier) {
        clients[key] = nil
        viewers.removeValue(forKey: key)?.leave()
        waiting.removeAll { ObjectIdentifier($0.connection) == key }
    }

    private func received(_ message: WireMessage, from connection: WireConnection) {
        let key = ObjectIdentifier(connection)
        switch message {
        case .call(let data): answer(data, to: connection)
        case .attach(let id):
            guard let tab = tab(id) else { return _ = try? connection.send(.error("That tab just closed.")) }
            viewers.removeValue(forKey: key)?.leave()
            viewers[key] = TabViewer(tab, connection)
        case .input(let bytes): viewers[key]?.type(bytes)
        case .resize(let size): viewers[key]?.resize(size)
        default: break
        }
    }

    // MARK: Calls

    private var tabs: [TerminalSession] { controller?.sessions.filter { !$0.isCloud } ?? [] }
    private func tab(_ id: String?) -> TerminalSession? { tabs.first { $0.tabID == id } }

    private func answer(_ data: Data, to connection: WireConnection) {
        guard let call = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any], let method = call["method"] as? String else { return }
        let id = call["id"] ?? NSNull(), params = call["params"] as? [String: Any] ?? [:]
        func reply(_ body: [String: Any]) { Self.send(body, id: id, to: connection) }
        let closed: [String: Any] = ["error": "That tab just closed."]
        switch method {
        case "window.tabs":
            waiting.append((connection, id, params["after"] as? String ?? "", Date().addingTimeInterval(Self.hold)))
            answerWaiting()
        case "window.new":
            let folder = tab(params["like"] as? String)?.cwd ?? NSHomeDirectory()
            guard let opened = controller?.openAgentTab(cwd: folder, command: params["command"] as? String, forward: false) else {
                return reply(["error": "agterm is still starting on that Mac."])
            }
            reply(["result": ["tab_id": opened.tabID]])
        case "window.close":
            guard let tab = tab(params["tab_id"] as? String) else { return reply(closed) }
            if tab.isRunningProgram, params["force"] as? Bool != true { return reply(["result": ["tab_id": tab.tabID, "running": true]]) }
            reply(["result": ["tab_id": tab.tabID]])
            controller?.removePane(tab)
        case "window.seen":
            guard let tab = tab(params["tab_id"] as? String) else { return reply(closed) }
            tab.setUnread(false)
            reply(["result": ["tab_id": tab.tabID]])
        default: reply(["error": "This agterm doesn't know \(method)."])
        }
    }

    private static func send(_ body: [String: Any], id: Any, to connection: WireConnection) {
        guard let data = try? JSONSerialization.data(withJSONObject: body.merging(["id": id]) { mine, _ in mine }) else { return }
        try? connection.send(.reply(data))
    }

    /// Answers those whose tabs have changed or who have waited long enough.
    private func answerWaiting() {
        if !waiting.isEmpty {
            let rows = tabs.map(row), now = Date()
            let json = (try? JSONSerialization.data(withJSONObject: rows, options: .sortedKeys)) ?? Data()
            let stamp = SHA256.hash(data: json).prefix(8).map { String(format: "%02x", $0) }.joined()
            let due = waiting.filter { $0.after != stamp || now >= $0.until }
            waiting.removeAll { $0.after != stamp || now >= $0.until }
            for one in due {
                Self.send(["result": ["stamp": stamp, "tabs": rows, "shells": [Self.shell], "agents": Self.agents]], id: one.id, to: one.connection)
            }
        }
        if waiting.isEmpty {
            timer?.invalidate()
            timer = nil
        } else if timer == nil {
            let timer = Timer(timeInterval: Self.look, repeats: true) { [weak self] _ in self?.answerWaiting() }
            RunLoop.main.add(timer, forMode: .common)
            self.timer = timer
        }
    }

    private static var shell: String { (ProcInfo.loginShell() as NSString).lastPathComponent }
    private static var agents: [[String: String]] {
        (AgentIntegration.installedAgents() ?? []).map { ["title": $0.title, "command": $0.command] }
    }

    private func row(_ tab: TerminalSession) -> [String: Any] {
        var row: [String: Any] = ["tab_id": tab.tabID, "title": tab.topic, "shell": tab.shellName, "cwd": tab.cwd,
                                  "status": TeamSessionsWire.reportedStatus(tab.status), "unread": tab.isUnread]
        row["branch"] = tab.git?.branch
        row["agent"] = tab.agentName
        row["need"] = tab.waitingFor
        if let usage = tab.agentUsage {
            row["model"] = usage.model.flatMap(ModelName.short)
            row["tokens"] = usage.tokens
            row["cost_usd"] = usage.costUSD
            row["cost_is_partial"] = usage.costIncomplete
        }
        if let diff = tab.agentDiff { (row["added"], row["removed"]) = (diff.added, diff.removed) }
        return row
    }
}

/// One tab on another Mac's screen. It draws at this window's grid until that Mac asks for its own; the
/// terminal here then takes that grid, scaled to fit, until you type here or the other Mac leaves.
private final class TabViewer {
    /// Past this many unsent bytes the other Mac is too far behind: it gets a fresh screen once it catches up.
    private static let tooFar = 4 * 1024 * 1024

    private weak var tab: TerminalSession?
    private let connection: WireConnection
    private var behind = false
    private var ownsGrid = false
    private var settingGrid = false

    init(_ tab: TerminalSession, _ connection: WireConnection) {
        self.tab = tab
        self.connection = connection
        send(.attached(SessionInfo(id: tab.tabID, pid: 0, cwd: tab.cwd, startedAt: Date(), attached: true)))
        sendScreen()
        tab.view.observers[ObjectIdentifier(self)] = AgentTerminalView.Observer(
            output: { [weak self] in self?.output($0) }, grid: { [weak self] in self?.gridChanged() },
            ended: { [weak self] in self?.ended($0) })
    }

    func type(_ bytes: Data) {
        tab?.view.sendFromElsewhere([UInt8](bytes))
    }

    func resize(_ size: WindowSize) {
        guard let view = tab?.view, (2...2000).contains(size.cols), (1...1000).contains(size.rows) else { return }
        settingGrid = true
        view.fixedGrid = (Int(size.cols), Int(size.rows))
        settingGrid = false
        ownsGrid = true
        // The view says nothing when the size is the one it had, from another viewer.
        for (id, other) in view.observers where id != ObjectIdentifier(self) { other.grid() }
    }

    /// Gives the tab back this window's size, if the other Mac's is the one it has.
    func leave() {
        guard let view = tab?.view else { return }
        view.observers[ObjectIdentifier(self)] = nil
        if ownsGrid { view.releaseGrid() }
    }

    private func output(_ bytes: ArraySlice<UInt8>) {
        guard !behind else { return }
        send(.output(Data(bytes)))
        guard connection.backlogBytes > Self.tooFar else { return }
        behind = true
        connection.whenBacklog(atMost: 0) { [weak self] in
            self?.behind = false
            self?.sendScreen()
        }
    }

    private func gridChanged() {
        guard !settingGrid else { return }
        ownsGrid = false
        if !behind { sendGrid() }
    }

    private func ended(_ status: Int32?) {
        guard let tab else { return }
        send(.exited(id: tab.tabID, status: status ?? 0))
    }

    private func sendGrid() {
        guard let terminal = tab?.view.getTerminal() else { return }
        send(.resize(WindowSize(cols: UInt16(clamping: terminal.cols), rows: UInt16(clamping: terminal.rows))))
    }

    private func sendScreen() {
        guard let terminal = tab?.view.getTerminal() else { return }
        if !ownsGrid { sendGrid() }
        send(.replay(ScreenReplay.bytes(terminal)))
    }

    private func send(_ message: WireMessage) { try? connection.send(message) }
}
