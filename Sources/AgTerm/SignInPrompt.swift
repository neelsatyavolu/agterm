import AgTermCore
import AppKit
import SwiftUI

/// "Connect your computers": shown once to someone who isn't signed in, with what
/// signing in adds and what it shares. Also in the agterm menu.
final class SignInPrompt: NSWindowController {
    static let shared = SignInPrompt()
    private static let shownKey = "signInPromptShown"
    static let width: CGFloat = 480

    private init() {
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: Self.width, height: 460),
                              styleMask: [.titled, .closable, .fullSizeContentView], backing: .buffered, defer: true)
        window.titlebarAppearsTransparent = true
        window.titleVisibility = .hidden
        window.isReleasedWhenClosed = false
        window.title = "Sign in to agterm"
        super.init(window: window)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    /// Waits for a launch without another window or question of agterm's own.
    @MainActor
    static func showOnce(over parent: NSWindow?) {
        guard !UserDefaults.standard.bool(forKey: shownKey), !TeamsAccount.shared.isSignedIn, parent?.attachedSheet == nil,
              DiskAccessMonitor.shared.status != .denied, WelcomeWindowController.shared.window?.isVisible != true else { return }
        UserDefaults.standard.set(true, forKey: shownKey)
        shared.show(over: parent)
    }

    @MainActor
    func show(over parent: NSWindow?) {
        present(AnyView(SignInPromptLive(account: .shared, close: { [weak self] in self?.close() })), over: parent)
    }

    func present(_ view: AnyView, over parent: NSWindow?) {
        guard let window else { return }
        window.appearance = Theme.appearance
        window.backgroundColor = Theme.color(Theme.palette.bg)
        let host = NSHostingController(rootView: view)
        window.contentViewController = host
        window.setContentSize(host.sizeThatFits(in: NSSize(width: Self.width, height: 2000)))
        if let frame = parent?.frame {
            window.setFrameOrigin(NSPoint(x: frame.midX - window.frame.width / 2, y: frame.midY - window.frame.height / 2))
        } else {
            window.center()
        }
        showWindow(nil)
        window.makeKeyAndOrderFront(nil)
    }
}

private struct SignInPromptLive: View {
    @ObservedObject var account: TeamsAccount
    let close: () -> Void

    var body: some View {
        SignInPromptView(state: account.state, error: account.lastError, signIn: account.startLinking,
                         cancel: account.cancelLinking, close: close)
    }
}

struct SignInPromptView: View {
    let state: TeamsAccount.State
    let error: String?
    let signIn: () -> Void
    let cancel: () -> Void
    let close: () -> Void
    @State var showsShared = false

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(title)
                .font(.system(size: 22, weight: .semibold))
                .foregroundStyle(color(Theme.fg))
            Text(subtitle)
                .font(.system(size: 13))
                .foregroundStyle(color(Theme.fg2))
                .fixedSize(horizontal: false, vertical: true)
                .padding(.top, 6)
            VStack(alignment: .leading, spacing: 16) {
                row("arrow.left.arrow.right", "Your agents work across computers",
                    "An agent here can see, ask and message the agents on your other Macs and PCs.")
                row("person.2", "Work with a team",
                    "See what teammates' agents are doing, and the team's usage and cost. You can sign in without a team.")
                row("desktopcomputer", "Use another computer's tabs from this Mac",
                    "Open a PC's or another Mac's tabs here. Click Allow on it once, or pair with a code if you don't want an account.") {
                    Button("Pair…") {
                        close()
                        SettingsWindowController.shared.show(pane: "Macs & PCs")
                    }
                }
            }
            .padding(.top, 22)
            if !isSignedIn { sharing.padding(.top, 20) }
            if let error {
                Text(error).font(.system(size: 12)).foregroundStyle(.red).fixedSize(horizontal: false, vertical: true).padding(.top, 12)
            }
            footer.padding(.top, 24)
        }
        .padding(EdgeInsets(top: 14, leading: 28, bottom: 20, trailing: 28))
        .frame(width: SignInPrompt.width)
        .background(color(Theme.color(Theme.palette.bg)))
        .tint(color(Theme.accent))
    }

    private var isSignedIn: Bool { if case .signedIn = state { true } else { false } }

    private var title: String { isSignedIn ? "You're signed in" : "Connect your computers" }

    private var subtitle: String {
        switch state {
        case .signedOut: "Sign in with Xanom, GitHub or Google here and on each of your other computers."
        case .linking(let code, _): "Finish signing in in your browser. Code: \(code)"
        case .signedIn(let name, _): "This Mac is linked to \(name == "Signed in" ? "your account" : name). Sign in on your other computers too, and they show up in the menu at the top left."
        }
    }

    private func row(_ symbol: String, _ title: String, _ detail: String, @ViewBuilder control: () -> some View = { EmptyView() }) -> some View {
        HStack(alignment: .center, spacing: 14) {
            Image(systemName: symbol).font(.system(size: 16)).foregroundStyle(color(Theme.accent)).frame(width: 24)
            VStack(alignment: .leading, spacing: 3) {
                Text(title).font(.system(size: 13, weight: .medium)).foregroundStyle(color(Theme.fg))
                Text(detail).font(.system(size: 12)).foregroundStyle(color(Theme.fg2)).fixedSize(horizontal: false, vertical: true)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            control()
        }
    }

    private var sharing: some View {
        VStack(alignment: .leading, spacing: 8) {
            Divider().overlay(color(Theme.border))
            Button { showsShared.toggle() } label: {
                HStack(spacing: 6) {
                    Image(systemName: showsShared ? "chevron.down" : "chevron.right").font(.system(size: 9, weight: .semibold)).frame(width: 10)
                    Text("Shares usage totals, tab titles and messages between your agents.").font(.system(size: 12))
                }
                .foregroundStyle(color(Theme.fg2))
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .padding(.top, 4)
            if showsShared {
                list("Uploaded for your team", TeamsSection.shared)
                list("Sent to your own computers", ["Each agent tab's title, folder name, branch and status, and what your agents ask and tell each other"])
                list("Never shared with your team", TeamsSection.never)
            }
        }
    }

    private func list(_ title: String, _ items: [String]) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(title).font(.system(size: 11, weight: .semibold)).foregroundStyle(color(Theme.fg))
            ForEach(items, id: \.self) {
                Text("• " + $0).font(.system(size: 11)).foregroundStyle(color(Theme.fg2)).fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(.leading, 16)
    }

    private var footer: some View {
        HStack {
            Spacer()
            switch state {
            case .signedOut:
                Button("Not Now", action: close).keyboardShortcut(.cancelAction)
                Button("Sign In", action: signIn).keyboardShortcut(.defaultAction).buttonStyle(.borderedProminent)
            case .linking(_, let url):
                Button("Cancel", action: cancel).keyboardShortcut(.cancelAction)
                Button("Open Browser Again") { NSWorkspace.shared.open(url) }
            case .signedIn:
                Button("Done", action: close).keyboardShortcut(.defaultAction).buttonStyle(.borderedProminent)
            }
        }
        .controlSize(.large)
    }
}

private func color(_ ns: NSColor) -> Color { Color(nsColor: ns) }
