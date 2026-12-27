import AgTermCore
import AppKit

/// The PC or Mac whose tabs the window is showing: its list, the tab you're in and that tab's terminal.
/// Only the tab on screen is streamed. Main queue.
final class ViewedComputer {
    let name: String
    private(set) var rows: [ComputerTabs.Row] = []
    private(set) var shells: [String] = []
    private(set) var agents: [ComputerTabs.Agent] = []
    private(set) var selectedID: String?
    private(set) var session: TerminalSession?
    /// Why there is nothing to show, until there is.
    private(set) var problem: String?
    private(set) var connected = false
    /// It was connected and isn't now; the last screen stays up meanwhile.
    var reconnecting: Bool { !connected && !rows.isEmpty }

    /// The list or the selection changed.
    var onChange: (() -> Void)?
    /// `session` is another one (or gone).
    var onShow: (() -> Void)?

    private let link: PcLink
    /// The tab being connected to, so a slow answer for one you've left is dropped.
    private var attaching: String?
    /// A tab just opened, shown once it's in the list.
    private var awaited: String?
    private var toldSeen: String?

    init(_ pairing: MacPairing) {
        name = pairing.name
        link = PcLink(pairing)
        link.onUpdate = { [weak self] in self?.update($0) }
        link.start()
    }

    /// Lets go of the PC; its tabs keep running.
    func stop() {
        link.stop()
        session?.detach()
        session = nil
        onChange = nil
        onShow = nil
        attaching = nil
    }

    private func update(_ result: Result<ComputerTabs.List, Error>) {
        switch result {
        case .success(let list):
            connected = true
            problem = nil
            let index = rows.firstIndex { $0.id == selectedID } ?? 0
            (rows, shells, agents) = (list.tabs, list.shells ?? shells, list.agents ?? agents)
            if let awaited, rows.contains(where: { $0.id == awaited }) {
                self.awaited = nil
                show(awaited)
            } else if !rows.contains(where: { $0.id == selectedID }) {
                show(rows.isEmpty ? nil : rows[min(index, rows.count - 1)].id)
            } else if needsSession, let selectedID {
                show(selectedID)
            }
            markSeen()
        case .failure(let error):
            connected = false
            problem = MacHost.explain(error)
        }
        onChange?()
    }

    /// The tab you're in has no live terminal and none is on its way: connecting to it failed, or
    /// its link gave up. Tried again when the list next answers (25 s at most) or you click it.
    private var needsSession: Bool { attaching == nil && session?.signals.exited != false }

    #if DEBUG
    func loseSessionForTest() {
        session?.detach()
        session = nil
        onShow?()
    }
    #endif

    // MARK: What you do

    func select(at index: Int) {
        guard rows.indices.contains(index) else { return }
        if rows[index].id != selectedID || needsSession { show(rows[index].id) }
        markSeen()
        onChange?()
    }

    func step(by step: Int) {
        guard !rows.isEmpty else { return }
        let current = rows.firstIndex { $0.id == selectedID } ?? 0
        select(at: (current + step + rows.count) % rows.count)
    }

    /// A new tab on the PC, like the one you're in unless `shell` names another kind.
    func open(shell: String? = nil, command: String? = nil) {
        var params: [String: Any] = ["start": true]
        params["like"] = selectedID
        params["profile"] = shell
        params["command"] = command
        link.call("window.new", params) { [weak self] result in
            guard let self else { return }
            switch result {
            case .success(let answer):
                let id = answer.tab_id
                if self.rows.contains(where: { $0.id == id }) { self.show(id) } else { self.awaited = id }
            case .failure(let error): self.problem = MacHost.explain(error)
            }
            self.onChange?()
        }
    }

    /// Closes a tab there. If something is running in it, it stays and `busy` is called, unless `force`.
    func close(_ id: String, force: Bool = false, busy: @escaping () -> Void = {}) {
        link.call("window.close", ["tab_id": id, "force": force]) { result in
            if case .success(let answer) = result, answer.running == true { busy() }
        }
    }

    /// The PC marks a tab you're looking at here as read, as if you were at it.
    private func markSeen() {
        guard let row = rows.first(where: { $0.id == selectedID }), row.unread == true || row.tabStatus == .done else { return toldSeen = nil }
        guard toldSeen != row.id, NSApp.isActive else { return }
        toldSeen = row.id
        link.call("window.seen", ["tab_id": row.id])
    }

    private func show(_ id: String?) {
        selectedID = id
        session?.detach()
        attaching = id
        guard let id, let row = rows.first(where: { $0.id == id }) else {
            session = nil
            onShow?()
            return
        }
        link.attach(id) { [weak self] result in
            guard let self, self.attaching == id else {
                if case .success(let link) = result { link.detach() }
                return
            }
            self.attaching = nil
            switch result {
            case .success(let link): self.session = TerminalSession(showing: row, link: link)
            case .failure(let error):
                self.session = nil
                self.problem = MacHost.explain(error)
            }
            self.onShow?()
            self.onChange?()
        }
    }
}
