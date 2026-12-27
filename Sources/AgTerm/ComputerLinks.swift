import AgTermCore
import AgTermSessionKit
import AppKit

/// Your other computers signed in to the same account, and pairing with one without a code: this
/// Mac asks through agterm Teams, you click Allow there, and its pairing code comes back sealed so
/// only this Mac can read it (`LinkSeal`, docs/my-machines.md). After that nothing goes through the server.
@MainActor
final class ComputerLinks: ObservableObject {
    static let shared = ComputerLinks()
    static let namesKey = "linkedComputerNames"
    private static let timeout: TimeInterval = 5 * 60
    private static let poll: UInt64 = 2_000_000_000

    struct Computer: Decodable, Equatable, Identifiable {
        let id: String
        let name: String
        let system: String
    }

    /// Lets other computers in and says how: this Mac's pairing code. A self-test has its own worker.
    var openUp: (@escaping (String) -> Void) -> Void = { done in MacWorker.setEnabled(true) { done(MacWorker.pairing.code) } }
    #if DEBUG
    /// Self-test: clicks Allow by itself.
    var allowsForTest = false
    #endif

    weak var controller: MainWindowController?
    @Published private var all: [Computer] = []
    private var fetched = Date.distantPast
    private var asking: Task<Void, Never>?
    /// A request is on screen; others wait their turn.
    private var answering = false

    var hasLooked: Bool { fetched != .distantPast }

    /// Those this Mac isn't paired with yet.
    var unpaired: [Computer] {
        LinkedNames.unpaired(all.map { ($0.id, $0.name) }, paired: MacPairings.names, linked: linked).map { all[$0] }
    }

    /// The paired name of each computer connected this way, by its id.
    private var linked: [String: String] { UserDefaults.standard.dictionary(forKey: Self.namesKey) as? [String: String] ?? [:] }

    /// Looks again unless the list is newer than `age` seconds.
    func refresh(olderThan age: TimeInterval) {
        guard MyMachines.shared.enabled, let token = TeamsAccount.shared.token else { return set([]) }
        guard Date().timeIntervalSince(fetched) > age else { return }
        fetched = Date()
        Task {
            struct List: Decodable { let computers: [Computer] }
            guard let list: List = try? await TeamsAccount.send("GET", "/api/me/computers", token: token) else { return }
            set(list.computers)
        }
    }

    func set(_ computers: [Computer]) {
        guard computers != all else { return }
        all = computers
        controller?.updateComputerButton()
    }

    // MARK: Asking

    func connect(to computer: Computer) {
        guard let window = controller?.window, window.attachedSheet == nil, let token = TeamsAccount.shared.token else { return }
        window.makeKeyAndOrderFront(nil)
        let asker = LinkSeal.Asker()
        let sheet = Self.waitingAlert(computer.name, code: LinkSeal.matchCode(asker.publicKey))
        sheet.beginSheetModal(for: window) { [weak self] _ in self?.asking?.cancel() }
        asking = Task { [weak self] in
            let result: Result<MacPairing, Error>
            do { result = .success(try await Self.pairing(from: computer, asker: asker, token: token)) } catch { result = .failure(error) }
            guard !Task.isCancelled else { return }
            window.endSheet(sheet.window)
            switch result {
            case .success(let pairing): self?.paired(pairing, with: computer)
            case .failure(let error):
                let alert = NSAlert()
                alert.messageText = "\(computer.name) isn't connected"
                alert.informativeText = error.localizedDescription
                alert.beginSheetModal(for: window) { _ in }
            }
        }
    }

    private static func pairing(from computer: Computer, asker: LinkSeal.Asker, token: String) async throws -> MacPairing {
        struct Created: Decodable { let id: String }
        struct State: Decodable { let status: String; let answer: String?; let error: String? }
        let created: Created = try await TeamsAccount.send("POST", "/api/me/computers/\(computer.id)/link", body: ["key": asker.publicKey], token: token)
        let deadline = Date().addingTimeInterval(timeout)
        while Date() < deadline {
            try await Task.sleep(nanoseconds: poll)
            let state: State = try await TeamsAccount.send("GET", "/api/me/session-requests/\(created.id)", token: token)
            switch state.status {
            case "answered":
                guard let sealed = state.answer, let code = try? asker.open(sealed), let pairing = MacPairing(code: code) else {
                    throw failure("Its answer couldn't be read. Update agterm on both computers and try again.")
                }
                return pairing
            case "failed": throw failure(state.error ?? "It didn't allow the connection.")
            default: continue
            }
        }
        throw failure("Nobody clicked Allow on \(computer.name). Try again when you're at it.")
    }

    private func paired(_ pairing: MacPairing, with computer: Computer) {
        let known = MacPairings.all.first { $0.name == pairing.name }
        if let known, known.secret != pairing.secret, LinkedNames.isAnothers(pairing.name, id: computer.id, linked: linked) {
            let alert = NSAlert()
            alert.messageText = "Another computer is called \(pairing.name)"
            alert.informativeText = "This Mac is already connected to it. Rename one of them, or remove it in Settings → Macs & PCs, then connect again."
            if let window = controller?.window { alert.beginSheetModal(for: window) { _ in } }
            return
        }
        let isNew = known == nil
        MacPairings.add(pairing)
        UserDefaults.standard.set(linked.filter { $0.value != pairing.name }.merging([computer.id: pairing.name]) { $1 }, forKey: Self.namesKey)
        if isNew { TeamSessions.shared.announcePaired(pairing) }
        objectWillChange.send()
        controller?.view(pairing)
    }

    // MARK: Being asked

    /// Another of your computers asks to use this Mac: `key` is what its answer is sealed to.
    func asked(by name: String, key: String, finish: @escaping (Result<String, Error>) -> Void) {
        ask(name, key: key, until: Date().addingTimeInterval(Self.timeout), notify: true, finish: finish)
    }

    private func ask(_ name: String, key: String, until deadline: Date, notify: Bool, finish: @escaping (Result<String, Error>) -> Void) {
        let left = deadline.timeIntervalSinceNow
        guard left > 0 else { return finish(.failure(Self.failure("Nobody answered in time."))) }
        if notify {
            Notifier.shared.post(title: "\(name) wants to connect", body: "Open agterm to allow it or not.", tabID: "computer-link")
            NSApp.requestUserAttention(.informationalRequest)
        }
        guard !answering, let window = controller?.window, window.attachedSheet == nil else {
            DispatchQueue.main.asyncAfter(deadline: .now() + 1) { self.ask(name, key: key, until: deadline, notify: false, finish: finish) }
            return
        }
        answering = true
        let sheet = Self.allowAlert(name, code: LinkSeal.matchCode(key))
        let expiry = DispatchWorkItem { window.endSheet(sheet.window, returnCode: .abort) }
        DispatchQueue.main.asyncAfter(deadline: .now() + left, execute: expiry)
        #if DEBUG
        if allowsForTest { DispatchQueue.main.asyncAfter(deadline: .now() + 1) { sheet.buttons[0].performClick(nil) } }
        #endif
        sheet.beginSheetModal(for: window) { response in
            expiry.cancel()
            self.answering = false
            guard response == .alertFirstButtonReturn else { return finish(.failure(Self.failure("It wasn't allowed on \(MacWorker.computerName)."))) }
            self.openUp { code in
                let sealed = Result { try LinkSeal.seal(code, to: key) }
                DispatchQueue.main.async { finish(sealed) }
            }
        }
    }

    // MARK: The sheets

    static func waitingAlert(_ name: String, code: String) -> NSAlert {
        let alert = NSAlert()
        alert.messageText = "Click Allow on \(name)"
        alert.informativeText = "agterm on \(name) is asking whether this Mac may use it. Check that it shows this code:"
        alert.accessoryView = codeView(code, waiting: true)
        alert.addButton(withTitle: "Cancel").keyEquivalent = "\u{1b}"
        return alert
    }

    static func allowAlert(_ name: String, code: String) -> NSAlert {
        let alert = NSAlert()
        alert.messageText = "Allow \(name) to use this Mac?"
        alert.informativeText = """
            It will be able to open and type in this Mac's tabs and run commands here as you, until you \
            make a new pairing code in Settings → Macs & PCs. Only allow it if you just asked from \
            \(name) and it shows this code:
            """
        alert.accessoryView = codeView(code, waiting: false)
        // Return does nothing, so a key meant for a tab can't allow it.
        alert.addButton(withTitle: "Allow").keyEquivalent = ""
        alert.addButton(withTitle: "Not Now").keyEquivalent = "\u{1b}"
        return alert
    }

    private static func codeView(_ code: String, waiting: Bool) -> NSView {
        let label = NSTextField(labelWithString: code)
        label.font = .monospacedSystemFont(ofSize: 22, weight: .semibold)
        label.isSelectable = true
        label.setAccessibilityLabel("Code \(code.map(String.init).joined(separator: " "))")
        let stack = NSStackView(views: [label])
        stack.orientation = .horizontal
        stack.spacing = 10
        if waiting {
            let spinner = NSProgressIndicator()
            spinner.style = .spinning
            spinner.controlSize = .small
            spinner.startAnimation(nil)
            stack.addArrangedSubview(spinner)
        }
        stack.frame = NSRect(origin: .zero, size: stack.fittingSize)
        return stack
    }

    private nonisolated static func failure(_ message: String) -> LineRPCServer.Failure { LineRPCServer.Failure(message) }
}
