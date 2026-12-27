import AgTermCore
import SwiftUI

/// Filter without changing the Mac's tab order.
struct TabListView: View {
    @Environment(Remote.self) private var remote
    @State private var confirmForget = false
    @State private var newTab = false
    @State private var path: [String] = []

    @State private var query = ""
    @State private var filter: TabStatus?
    @FocusState private var searching: Bool

    private var matches: [RemoteTabRow] {
        let term = query.trimmingCharacters(in: .whitespacesAndNewlines)
        return remote.tabs.filter { tab in
            guard filter == nil || tab.displayStatus == filter else { return false }
            return term.isEmpty || [tab.title, tab.folderName, tab.agentName, tab.agterm?.branch ?? ""]
                .contains { $0.localizedStandardContains(term) }
        }
    }

    var body: some View {
        NavigationStack(path: $path) {
            ScrollView {
                LazyVStack(spacing: 0) {
                    ConnectionBanner()
                    if !remote.tabs.isEmpty {
                        controls
                        let rows = matches
                        ForEach(rows) { tab in
                            NavigationLink(value: tab.id) { TabRowView(tab: tab) }
                                .buttonStyle(.plain)
                                .accessibilityIdentifier("tab-row")
                            Hairline()
                        }
                        if rows.isEmpty {
                            empty("No matching tabs.")
                            Button("Show all tabs") { query = ""; filter = nil }
                                .buttonStyle(InkButtonStyle())
                        }
                    } else if remote.link == .online {
                        empty(remote.receivedTabs ? "No tabs open in agterm." : "Loading tabs…")
                    }
                }
            }
            .scrollDismissesKeyboard(.immediately)
            .background(Ink.bg)
            .navigationTitle(remote.macName.map(Self.shortName) ?? "agterm")
            .navigationBarTitleDisplayMode(.inline)
            .toolbarBackground(Ink.bg, for: .navigationBar)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    Button { newTab = true } label: { Label("New Tab", systemImage: "plus") }
                        .disabled(remote.newTabOptions == nil || !remote.canControl)
                        .accessibilityLabel("New Tab")
                }
                ToolbarItem(placement: .topBarTrailing) {
                    Menu {
                        if remote.isDemo {
                            Button("Exit Demo") { remote.forget() }
                        } else {
                            Button("Forget This Mac", role: .destructive) { confirmForget = true }
                        }
                        Link("Privacy Policy", destination: privacyPolicyURL)
                    } label: {
                        Image(systemName: "ellipsis").foregroundStyle(Ink.fg2).accessibilityLabel("More")
                    }
                }
            }
            .confirmationDialog("Forget this Mac?", isPresented: $confirmForget, titleVisibility: .visible) {
                Button("Forget This Mac", role: .destructive) { remote.forget() }
            } message: {
                Text("This iPhone stops showing the Mac's tabs until you pair it again.")
            }
            .overlay(alignment: .top) {
                if path.isEmpty && !newTab { NoticeBanner() }
            }
            .navigationDestination(for: String.self) { TabDetailView(tabID: $0) }
            // Once paired: ask (iOS asks only once) so "needs you" and "finished" reach a closed app.
            .task { if !remote.isDemo { await Push.shared.requestPermission() } }
            .sheet(isPresented: $newTab) {
                if let options = remote.newTabOptions { NewTabSheet(options: options) }
            }
            // The Mac opened the tab asked for: show it.
            // `initial`: a notification tap can launch the app before this view exists.
            .onChange(of: remote.openedTab, initial: true) { _, opened in
                guard let opened else { return }
                newTab = false
                searching = false
                path = [opened]
                remote.openedTab = nil
            }
        }
    }

    private func empty(_ message: String) -> some View {
        Text(message)
            .font(.system(.headline, design: .serif))
            .foregroundStyle(Ink.fg2)
            .padding(24)
    }

    private var controls: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("Tabs").font(.system(.largeTitle, design: .serif))
                Spacer()
                if remote.link == .online {
                    Text(remote.isDemo ? "DEMO" : "CONNECTED").font(Ink.label).foregroundStyle(Ink.fg3)
                }
            }
            HStack(spacing: 8) {
                Image(systemName: "magnifyingglass").foregroundStyle(Ink.fg3)
                TextField("Search tabs", text: $query,
                          prompt: Text("Search tabs, folders or branches").foregroundColor(Ink.fg3))
                    .font(.subheadline)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .focused($searching)
                    .submitLabel(.search)
                    .accessibilityIdentifier("search-tabs")
                if !query.isEmpty {
                    Button { query = "" } label: {
                        Image(systemName: "xmark.circle.fill").frame(width: 44, height: 44)
                    }
                    .accessibilityLabel("Clear search")
                }
            }
            .padding(.leading, 12)
            .frame(minHeight: 44)
            .background(Ink.surface)
            .overlay(RoundedRectangle(cornerRadius: 4).stroke(searching ? Ink.accent : Ink.fg.opacity(0.5)))
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 12) {
                    scope("All", nil)
                    scope("Needs you", .waiting)
                    scope("Working", .working)
                    scope("Done", .done)
                    scope("Idle", .idle)
                    if filter == .exited || remote.tabs.contains(where: { $0.displayStatus == .exited }) {
                        scope("Exited", .exited)
                    }
                }
            }
        }
        .foregroundStyle(Ink.fg)
        .padding(.horizontal, 16)
        .padding(.top, 12)
        .overlay(alignment: .bottom) { Hairline() }
    }

    private func scope(_ title: String, _ status: TabStatus?) -> some View {
        let selected = filter == status
        let count = remote.tabs.count { status == nil || $0.displayStatus == status }
        return Button {
            searching = false
            filter = status
        } label: {
            HStack(spacing: 6) {
                Text(title).font(.subheadline.weight(.medium))
                Text(count.formatted()).font(Ink.label)
            }
            .foregroundStyle(selected ? Ink.accent : Ink.fg2)
            .frame(minWidth: 44, minHeight: 44)
            .contentShape(Rectangle())
            .overlay(alignment: .bottom) {
                if selected { Rectangle().fill(Ink.accent).frame(height: 2) }
            }
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityIdentifier("filter-" + (status?.wireName ?? "all"))
    }

    /// "agterm on Neel's MacBook Pro" → "Neel's MacBook Pro".
    static func shortName(_ name: String) -> String {
        name.hasPrefix("agterm on ") ? String(name.dropFirst("agterm on ".count)) : name
    }
}

/// Says why nothing is moving when the phone isn't talking to the Mac.
struct ConnectionBanner: View {
    @Environment(Remote.self) private var remote

    var body: some View {
        if let text {
            HStack(spacing: 10) {
                Circle().fill(remote.link == .macOffline ? Ink.fg3 : Ink.accent).frame(width: 7, height: 7)
                Text(text).font(.system(size: 13)).foregroundStyle(Ink.fg2)
                Spacer()
            }
            .padding(.horizontal, 20)
            .padding(.vertical, 12)
            .background(Ink.surface)
            Hairline()
        }
    }

    private var text: String? {
        switch remote.link {
        case .online, .unpaired: nil
        case .connecting: "Connecting…"
        case .macOffline: "The Mac is offline. Open agterm, and check the phone is on in Settings → Teams & Phone."
        }
    }
}

extension RemoteTabRow {
    var displayStatus: TabStatus {
        agterm?.tabStatus ?? (needsApproval ? .waiting : processing ? .working : .idle)
    }

    var folderName: String { agterm?.folder ?? projectName ?? "" }
    var agentName: String { agterm?.agent ?? "Shell" }
    var displayTitle: String { title.isEmpty ? "Terminal" : title }
}

struct TabRowView: View {
    @Environment(Remote.self) private var remote
    let tab: RemoteTabRow

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            TabMetadata(tab: tab)
            Text(tab.displayTitle)
                .font(.body.weight(.medium))
                .foregroundStyle(Ink.fg)
                .lineLimit(2)
            HStack(spacing: 8) {
                Text(tab.folderName).truncationMode(.middle)
                if let branch = tab.agterm?.branch {
                    Image(systemName: "arrow.triangle.branch").accessibilityHidden(true)
                    Text(branch).truncationMode(.middle)
                }
            }
            .font(Ink.label)
            .foregroundStyle(Ink.fg3)
            .lineLimit(1)
            if remote.unconfirmed[tab.id]?.isEmpty == false {
                Label("Delivery unconfirmed", systemImage: "exclamationmark.circle")
                    .font(Ink.label).foregroundStyle(Ink.danger)
            } else if remote.drafts[tab.id] != nil {
                Label("Draft", systemImage: "pencil").font(Ink.label).foregroundStyle(Ink.fg2)
            }
            if let question = tab.agterm?.prompt?.question {
                Text(question)
                    .font(.subheadline)
                    .foregroundStyle(Ink.fg2)
                    .lineLimit(2)
                    .padding(.leading, 12)
                    .overlay(alignment: .leading) { Rectangle().fill(Ink.accent).frame(width: 2) }
            }
        }
        .padding(16)
        .contentShape(Rectangle())
    }
}

struct TabMetadata: View {
    let tab: RemoteTabRow

    var body: some View {
        let status = tab.displayStatus
        HStack(spacing: 8) {
            StatusDot(status: status)
            Text(status.label.uppercased()).foregroundStyle(status == .idle ? Ink.fg3 : status.color)
            Text(tab.agentName.uppercased()).foregroundStyle(Ink.fg3)
            Spacer(minLength: 0)
            if let added = tab.linesAdded, let removed = tab.linesRemoved {
                DiffText(added: added, removed: removed)
            }
        }
        .font(Ink.label)
        .lineLimit(1)
    }
}

struct StatusDot: View {
    let status: TabStatus

    var body: some View {
        if status == .idle {
            Circle().stroke(Ink.fg4, lineWidth: 1).frame(width: 7, height: 7)
        } else {
            Circle().fill(status.color).frame(width: 7, height: 7)
        }
    }
}

struct DiffText: View {
    let added: Int
    let removed: Int

    var body: some View {
        HStack(spacing: 4) {
            Text("+\(added)").foregroundStyle(Ink.ok)
            Text("−\(removed)").foregroundStyle(Ink.danger)
        }
        .font(Ink.mono(12))
        .monospacedDigit()
    }
}
