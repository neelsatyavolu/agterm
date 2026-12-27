import AgTermCore
import AppKit
import SwiftUI

/// Settings → Macs & PCs: let your other Macs use this one, and pick the Macs and
/// Windows PCs this one's agents can send tasks to with `agterm-remote`.
struct MacsPane: View {
    @ObservedObject private var links = ComputerLinks.shared
    @State private var workerOn = MacWorker.isEnabled
    @State private var paired = MacPairings.all
    @State private var code = ""
    @State private var addError: String?
    @State private var copied = false
    @State private var confirmingNewCode = false
    /// What the last check found for each Mac: nil while checking, "" when it answered.
    @State private var checks: [String: String?] = [:]

    var body: some View {
        Form {
            Section {
                Toggle("Let my other Macs use this Mac", isOn: $workerOn)
                    .onChange(of: workerOn) { _, on in if on != MacWorker.isEnabled { MacWorker.setEnabled(on) } }
                    // Allowing another computer turns it on too.
                    .onReceive(NotificationCenter.default.publisher(for: UserDefaults.didChangeNotification).receive(on: DispatchQueue.main)) { _ in
                        workerOn = MacWorker.isEnabled
                    }
                if workerOn {
                    LabeledContent("Pairing code") {
                        HStack {
                            Button(copied ? "Copied" : "Copy Pairing Code") { copyCode() }
                            Button("New Code…") { confirmingNewCode = true }
                        }
                    }
                    LabeledContent("Shown to other Macs as", value: MacWorker.computerName)
                }
            } header: {
                Text("This Mac")
            } footer: {
                Footnote("Paired Macs can show this Mac's tabs and type in them, and run commands here as you, in a copy of their project under ~/\(MacTask.tasksFolder), even while agterm is closed. Treat the pairing code like a password. A new code unpairs every Mac that has the old one.")
            }
            .confirmationDialog("Make a new pairing code?", isPresented: $confirmingNewCode) {
                Button("New Code", role: .destructive) {
                    MacWorker.newCode()
                    copied = false
                }
            } message: {
                Text("Macs paired with the old code can't run tasks here until you add the new one on them. Tasks running now are stopped.")
            }

            Section {
                LabeledContent("agterm for Windows") {
                    Button("Download") { NSWorkspace.shared.open(Self.windowsAppURL) }
                }
            } header: {
                Text("Windows PCs")
            } footer: {
                Footnote("On the PC, unzip and open agterm (Windows may warn that it's from an unknown publisher: More info → Run anyway). In its Settings, turn on \"Let my other computers use this PC\", copy the pairing code and paste it below. It keeps working with agterm closed. A PC that already runs agterm-worker stays paired. If Windows Firewall asks, allow it on private networks. Commands sent to a PC run in PowerShell.")
            }

            Section {
                ForEach(paired, id: \.name) { mac in row(mac) }
                ForEach(links.unpaired) { computer in
                    LabeledContent {
                        Button("Connect…") { links.connect(to: computer) }
                    } label: {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(computer.name)
                            Text((computer.system == "windows" ? "Windows PC" : "Mac") + " · signed in to your account").font(.caption).foregroundStyle(.secondary)
                        }
                    }
                }
                LabeledContent {
                    Button("Add") { add() }.disabled(code.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                } label: {
                    TextField("Paste a pairing code", text: $code).onSubmit(add)
                }
                if let addError {
                    Text(addError).foregroundStyle(.red)
                }
            } header: {
                Text("Computers this Mac can use")
            } footer: {
                Footnote("Computers signed in to your account appear here by themselves: click Connect, then Allow on the other one. Without an account, paste a code from the other Mac's Settings → Macs & PCs, or from agterm's Settings on a PC. Switch to a computer's tabs with the menu at the top left. Agents in agterm tabs are told about these computers, including agents already running when you add one, and run heavy commands there with agterm-remote run -- <command>, which copies the repo over (git-ignored files stay here), runs the command there and shows its output in the tab. You can use it too. The first one is the default.")
            }
        }
        .onAppear {
            paired = MacPairings.all
            links.refresh(olderThan: 10)
        }
        .onReceive(links.objectWillChange) { _ in DispatchQueue.main.async { paired = MacPairings.all } }
    }

    private func row(_ mac: MacPairing) -> some View {
        LabeledContent {
            HStack {
                Button("Check") { check(mac) }.disabled(checks[mac.name] == .some(nil))
                Button("Remove") {
                    MacPairings.remove(named: mac.name)
                    paired = MacPairings.all
                }
            }
        } label: {
            VStack(alignment: .leading, spacing: 2) {
                Text(mac.name)
                Text((mac.isWindows ? "Windows PC · " : "Mac · ") + status(mac)).font(.caption).foregroundStyle(.secondary)
            }
        }
    }

    private func status(_ mac: MacPairing) -> String {
        switch checks[mac.name] {
        case .none: return "\(mac.host):\(mac.port)"
        case .some(.none): return "Checking…"
        case .some(.some(let problem)): return problem.isEmpty ? "Ready" : "Not reachable: \(problem)"
        }
    }

    private func check(_ mac: MacPairing) {
        checks[mac.name] = .some(nil)
        DispatchQueue.global(qos: .userInitiated).async {
            let problem = MacHost(mac).check() ?? ""
            DispatchQueue.main.async { checks[mac.name] = .some(problem) }
        }
    }

    private func add() {
        guard let pairing = MacPairing(code: code) else {
            addError = "That isn't a pairing code. Copy it from the other Mac's Settings → Macs & PCs, or from agterm's Settings on a PC."
            return
        }
        let isNew = MacPairings.find(pairing.name)?.name != pairing.name
        MacPairings.add(pairing)
        if isNew { TeamSessions.shared.announcePaired(pairing) }
        paired = MacPairings.all
        code = ""
        addError = nil
        check(pairing)
    }

    static let windowsAppURL = URL(string: "https://github.com/neelsatyavolu/agterm/releases/latest/download/agterm-windows.zip")!

    private func copyCode() {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(MacWorker.pairing.code, forType: .string)
        copied = true
    }
}
