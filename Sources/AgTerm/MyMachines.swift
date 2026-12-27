import AgTermCore
import AgTermSessionKit
import AppKit

/// My machines: this Mac's agent tabs and those on the user's other computers (Macs and Windows
/// PCs signed in to the same agterm Teams account) reach each other through consult's own
/// list_sessions, ask_session and send_message. No team needed; see docs/my-machines.md.
/// Reports and the inbox run while signed in with "Connect my other machines" on.
@MainActor
final class MyMachines: ObservableObject {
    static let shared = MyMachines()
    private static let enabledKey = "myMachinesEnabled"

    @Published private(set) var enabled = UserDefaults.standard.object(forKey: enabledKey) as? Bool ?? true
    /// The other machines' tabs from the last list, for sessions.list when the server is slow.
    private var cachedRows: [[String: Any]] = []
    private var timers: [Timer] = []
    private var checkingInbox = false

    private var token: String? { enabled ? TeamsAccount.shared.token : nil }
    private var sessions: TeamSessions { TeamSessions.shared }

    func start() {
        guard timers.isEmpty else { return }
        timers = [repeatEvery(TeamSessionsWire.reportInterval) { [weak self] in self?.report() },
                  repeatEvery(TeamSessionsWire.inboxInterval) { [weak self] in self?.checkInbox() }]
        report()
    }

    func setEnabled(_ on: Bool) {
        enabled = on
        UserDefaults.standard.set(on, forKey: Self.enabledKey)
        cachedRows = []
        // Turned off: an empty report takes this Mac's tabs off the list at once.
        if let signedIn = TeamsAccount.shared.token { put([], token: signedIn) }
        if on { report() } else { ComputerLinks.shared.refresh(olderThan: 0) }
    }

    private func repeatEvery(_ seconds: TimeInterval, _ work: @escaping @MainActor () -> Void) -> Timer {
        let timer = Timer(timeInterval: seconds, repeats: true) { _ in MainActor.assumeIsolated { work() } }
        RunLoop.main.add(timer, forMode: .common)
        return timer
    }

    // MARK: This Mac's tabs, for the other machines

    private func report() {
        if NSApp.isActive || !ComputerLinks.shared.hasLooked { ComputerLinks.shared.refresh(olderThan: 110) }
        guard let token else { return }
        // Cloud tabs stay out, as for team sessions: agterm can't promise a message lands in the agent.
        let rows = sessions.tabs().filter { !$0.isCloud }.compactMap { tab -> TeamSessionsWire.Session? in
            tab.pollProcess()
            return TeamSessionsWire.session(tabID: tab.tabID, agent: tab.agentName, topic: tab.topic, cwd: tab.cwd,
                                            branch: tab.git?.branch, status: tab.status, conversation: tab.agentConversationID)
        }
        put(rows, token: token)
    }

    private func put(_ rows: [TeamSessionsWire.Session], token: String) {
        Task {
            do {
                var body: [String: Any] = ["sessions": try rows.map { try JSONSerialization.jsonObject(with: JSONEncoder().encode($0)) }]
                // What the other computers list this one as; not when it was just turned off.
                if enabled { body["computer"] = ["system": "mac"] }
                let _: Ignored = try await TeamsAccount.send("PUT", "/api/me/live-sessions", body: body, token: token)
            } catch {
                handle(error)
            }
        }
    }

    private func checkInbox() {
        guard !checkingInbox, let token else { return }
        checkingInbox = true
        Task {
            defer { checkingInbox = false }
            do {
                let inbox: Inbox = try await TeamsAccount.send("POST", "/api/me/session-inbox", body: [:], token: token)
                guard enabled else { return }
                for request in inbox.requests { take(request, token: token) }
            } catch {
                handle(error)
            }
        }
    }

    private func take(_ request: TeamSessionsWire.InboxRequest, token: String) {
        let finish: (Result<String, Error>) -> Void = { result in
            Task {
                var body: [String: Any] = [:]
                switch result {
                case .success(let answer): body["answer"] = answer
                case .failure(let error): body["error"] = error.localizedDescription
                }
                let _: Ignored? = try? await TeamsAccount.send("POST", "/api/me/session-requests/\(request.id)/answer", body: body, token: token)
            }
        }
        if request.kind == "link" { return ComputerLinks.shared.asked(by: request.from, key: request.body, finish: finish) }
        guard let tab = sessions.tabs().first(where: { $0.tabID == request.sessionKey && !$0.isCloud }) else {
            return finish(.failure(Self.failure("That tab was closed.")))
        }
        switch request.kind {
        case "message":
            sessions.deliver(TeamSessionsWire.machineMessage(from: request.from, body: request.body), to: tab,
                             allowed: { [weak self] in self?.enabled == true }, finish: finish)
        case "ask":
            sessions.answerAsk(request, in: tab, finish: finish)
        default:
            finish(.failure(Self.failure("This version of agterm doesn't know that request.")))
        }
    }

    // MARK: The other machines' tabs, for agents on this Mac

    /// The other machines' tabs in list_sessions' shape; the cached list if the server doesn't answer.
    func remoteRows() async -> [[String: Any]] {
        guard let token else { return [] }
        do {
            let list: LiveList = try await TeamsAccount.send("GET", "/api/me/live-sessions", token: token)
            cachedRows = list.sessions.map { s in
                var row: [String: Any] = ["session_id": s.session_id, "machine": s.machine, "agent": s.agent, "status": s.status,
                                          "remote": true, "can_ask": s.can_ask, "last_active": s.last_reported]
                row["title"] = s.title
                row["cwd"] = s.project
                row["branch"] = s.branch
                return row
            }
        } catch {
            handle(error)
        }
        return cachedRows
    }

    static func isRemote(_ sessionID: String) -> Bool { sessionID.hasPrefix("mm-") }

    /// sessions.send to another machine's tab.
    func send(to sessionID: String, text: String) async throws -> [String: Any] {
        guard let token else { throw Self.failure(Self.offMessage) }
        let created: Created = try await TeamsAccount.send("POST", "/api/me/live-sessions/\(sessionID)/requests",
                                                           body: ["kind": "message", "body": text], token: token)
        return ["agent": created.agent, "machine": created.machine, "status": "sent"]
    }

    /// machine.ask: the other machine makes the read-only copy and sends back the answer.
    func ask(_ sessionID: String, question: String, effort: String?) async throws -> [String: Any] {
        guard let token else { throw Self.failure(Self.offMessage) }
        var body: [String: Any] = ["kind": "ask", "body": question]
        body["effort"] = effort
        let started = Date()
        let created: Created = try await TeamsAccount.send("POST", "/api/me/live-sessions/\(sessionID)/requests", body: body, token: token)
        let deadline = started.addingTimeInterval(TeamSessionsWire.askTimeout)
        while Date() < deadline {
            try await Task.sleep(nanoseconds: UInt64(TeamSessionsWire.answerPollInterval * 1_000_000_000))
            let state: RequestState = try await TeamsAccount.send("GET", "/api/me/session-requests/\(created.id)", token: token)
            switch state.status {
            case "answered":
                return ["answer": state.answer ?? "", "machine": created.machine, "agent": created.agent,
                        "durationMs": Int(Date().timeIntervalSince(started) * 1000)]
            case "failed": throw Self.failure(state.error ?? "\(created.machine) couldn't answer.")
            default: continue
            }
        }
        throw Self.failure("No answer came back in time.")
    }

    private static let offMessage = "Sign in to agterm and turn on Connect my other machines in agterm Settings → Teams & Phone."

    private func handle(_ error: Error) {
        if case TeamsAccount.TeamsError.unauthorized = error { return TeamsAccount.shared.tokenRejected() }
        NSLog("agterm: my machines: %@", error.localizedDescription)
    }

    private nonisolated static func failure(_ message: String) -> LineRPCServer.Failure { LineRPCServer.Failure(message) }

    // MARK: Wire

    private struct Inbox: Decodable { let requests: [TeamSessionsWire.InboxRequest] }
    private struct Created: Decodable { let id: String; let machine: String; let agent: String }
    private struct RequestState: Decodable { let status: String; let answer: String?; let error: String? }
    private struct Ignored: Decodable {}
    private struct LiveList: Decodable { let sessions: [LiveSession] }
    private struct LiveSession: Decodable {
        let session_id: String
        let machine: String
        let agent: String
        let title: String?
        let project: String?
        let branch: String?
        let status: String
        let can_ask: Bool
        let last_reported: String
    }
}
