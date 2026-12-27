import AgTermCore
import SwiftUI
import UIKit

/// One tab: its live screen (or, for Claude Code, Codex and Pi, the conversation), any prompt
/// waiting for an answer, keys to press, and a reply box.
struct TabDetailView: View {
    let tabID: String
    @Environment(Remote.self) private var remote
    @AppStorage("detailMode") private var mode = Mode.screen
    private var draft: String {
        get { remote.drafts[tabID] ?? "" }
        nonmutating set { remote.drafts[tabID] = newValue.isEmpty ? nil : newValue }
    }
    @FocusState private var typing: Bool
    /// App Store 5.1.2(i): agreed that replies may reach a third-party AI through the Mac's agent.
    @AppStorage("aiReplyConsent") private var aiConsent = false
    @State private var askingConsent = false

    enum Mode: String { case screen, chat }

    private var tab: RemoteTabRow? { remote.tabs.first { $0.id == tabID } }
    private var status: TabStatus { tab?.displayStatus ?? .idle }
    private var hasChat: Bool { ["claude", "codex", "pi"].contains(tab?.agterm?.agent ?? "") }
    private var showsChat: Bool { hasChat && mode == .chat }

    var body: some View {
        VStack(spacing: 0) {
            if let tab {
                header(tab)
                Hairline()
                ConnectionBanner()
                if showsChat {
                    ChatView(entries: remote.timelines[tabID])
                } else {
                    ScreenView(snapshot: remote.screens[tabID])
                }
                Hairline()
                if let prompt = tab.agterm?.prompt {
                    let card = PromptCard(prompt: prompt) {
                        remote.press(text: $0, in: tabID)
                    } cancel: {
                        remote.press([.esc], in: tabID)
                    }
                    ViewThatFits(in: .vertical) {
                        card
                        ScrollView { card }.frame(maxHeight: 280)
                    }
                    .disabled(!remote.canControl)
                    Hairline()
                }
                HStack(spacing: 0) {
                    KeyBar { remote.press([$0], in: tabID) }
                        .disabled(!remote.canControl)
                    if typing {
                        Button { typing = false } label: {
                            Image(systemName: "keyboard.chevron.compact.down")
                                .frame(width: 44, height: 44)
                        }
                        .accessibilityLabel("Hide keyboard")
                    }
                }
                Hairline()
                if let failed = remote.unconfirmed[tabID]?.first {
                    recovery(failed)
                }
                composer
            } else {
                ConnectionBanner()
                Text(remote.canControl ? "This tab was closed on the Mac." : "Waiting for the Mac’s tabs…")
                    .font(.system(size: 15)).foregroundStyle(Ink.fg3)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .background(Ink.bg)
        .navigationTitle(tab?.displayTitle ?? "")
        .navigationBarTitleDisplayMode(.inline)
        .toolbarBackground(Ink.bg, for: .navigationBar)
        .toolbar {
            if hasChat {
                ToolbarItem(placement: .principal) {
                    Picker("View", selection: $mode) {
                        Text("Screen").tag(Mode.screen)
                        Text("Chat").tag(Mode.chat)
                    }
                    .pickerStyle(.segmented)
                    .frame(width: 180)
                }
            }
        }
        .overlay(alignment: .top) { NoticeBanner() }
        .alert("Replies go to your Mac", isPresented: $askingConsent) {
            Button("Continue") { aiConsent = true; send() }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("What you type here is typed into this tab on your Mac. If an AI coding agent runs there, it sends your reply to its AI provider (such as Anthropic, OpenAI or Google) under that provider's terms. agterm and its relay don't keep it.")
        }
        .onAppear { remote.watch(tabID, chat: showsChat) }
        .onDisappear { remote.stopWatching(tabID) }
        .onChange(of: showsChat) { _, chat in remote.watch(tabID, chat: chat) }
    }

    private func header(_ tab: RemoteTabRow) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            if hasChat {
                Text(tab.displayTitle).font(.headline).foregroundStyle(Ink.fg).lineLimit(1)
            }
            if !typing {
                TabMetadata(tab: tab)
                Text([tab.folderName, tab.agterm?.branch].compactMap { $0 }.joined(separator: "  /  "))
                    .font(Ink.label).foregroundStyle(Ink.fg3).lineLimit(1).truncationMode(.middle)
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, typing && !hasChat ? 0 : 8)
    }

    private func recovery(_ text: String) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("Delivery unconfirmed. Check the tab before resending.")
                .font(.footnote).foregroundStyle(Ink.danger)
            Text(text).font(.footnote).foregroundStyle(Ink.fg2).lineLimit(2).textSelection(.enabled)
            HStack {
                Button("Restore") {
                    draft = text
                    remote.unconfirmed[tabID]?.removeFirst()
                }
                .disabled(!draft.isEmpty)
                Button("Dismiss") { remote.unconfirmed[tabID]?.removeFirst() }
            }
            .buttonStyle(InkButtonStyle())
        }
        .padding(.horizontal, 12)
    }

    private var composer: some View {
        HStack(alignment: .bottom, spacing: 10) {
            TextField("Reply", text: Binding(get: { draft }, set: { draft = $0 }), axis: .vertical)
                .lineLimit(1...4)
                .font(.system(size: 16))
                .foregroundStyle(Ink.fg)
                .focused($typing)
                .accessibilityIdentifier("reply")
                .textInputAutocapitalization(tab?.agterm?.agent == nil ? .never : .sentences)
                .autocorrectionDisabled(tab?.agterm?.agent == nil)
                .padding(.horizontal, 12)
                .padding(.vertical, 8)
                .frame(minHeight: 44)
                .overlay(RoundedRectangle(cornerRadius: 4).stroke(typing ? Ink.accent : Ink.fg.opacity(0.5)))
            if status == .working && draft.isEmpty {
                Button("Stop") { remote.interrupt(tabID) }
                    .disabled(!remote.canControl)
                    .buttonStyle(InkButtonStyle(kind: .ghost))
            } else {
                Button("Send", action: send)
                    .buttonStyle(InkButtonStyle(kind: .primary))
                    .accessibilityIdentifier("send")
                    .disabled(draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || !remote.canControl)
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
    }

    private func send() {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        guard aiConsent else { return askingConsent = true }
        if remote.reply(text, to: tabID) { draft = "" }
    }
}

/// Return to live output after scrolling back in either Screen or Chat.
struct JumpToLatest: View {
    @Binding var position: ScrollPosition

    var body: some View {
        Button { position.scrollTo(edge: .bottom) } label: {
            Image(systemName: "arrow.down.to.line")
        }
        .buttonStyle(InkButtonStyle(kind: .primary))
        .accessibilityLabel("Jump to latest")
        .padding(8)
    }
}

/// The agent's question with its numbered answers as buttons.
struct PromptCard: View {
    let prompt: PromptInfo
    let choose: (String) -> Void
    let cancel: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(prompt.question ?? "The agent is waiting for an answer.")
                .font(.system(size: 15, weight: .medium))
                .foregroundStyle(Ink.fg)
                .padding(.horizontal, 16)
                .padding(.vertical, 12)
            ForEach(prompt.choices, id: \.key) { choice in
                Hairline()
                Button { tap(); choose(choice.key) } label: {
                    HStack(alignment: .firstTextBaseline, spacing: 12) {
                        Text(choice.key).font(Ink.mono(13, .medium)).foregroundStyle(Ink.accent)
                        Text(choice.label).font(.system(size: 15)).foregroundStyle(Ink.fg)
                            .multilineTextAlignment(.leading)
                        Spacer()
                    }
                    .padding(.horizontal, 16)
                    .padding(.vertical, 12)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
            Hairline()
            Button { tap(); cancel() } label: {
                HStack(spacing: 12) {
                    Text("esc").font(Ink.mono(13, .medium)).foregroundStyle(Ink.fg3)
                    Text("Cancel").font(.system(size: 15)).foregroundStyle(Ink.fg2)
                    Spacer()
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 12)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
        }
        .background(Ink.surface)
    }

    private func tap() { UIImpactFeedbackGenerator(style: .medium).impactOccurred() }
}

/// Keys a phone keyboard doesn't have.
struct KeyBar: View {
    let press: (TerminalKey) -> Void

    private static let keys: [(TerminalKey, String)] = [
        // Most used first, so they're on screen without scrolling.
        (.esc, "esc"), (.ctrlC, "^C"), (.enter, "⏎"), (.up, "↑"), (.down, "↓"), (.tab, "tab"),
        (.shiftTab, "⇧tab"), (.left, "←"), (.right, "→"), (.backspace, "⌫"),
    ]

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 6) {
                ForEach(Self.keys, id: \.0) { key, title in
                    Button {
                        UIImpactFeedbackGenerator(style: .light).impactOccurred()
                        press(key)
                    } label: {
                        Text(title)
                            .font(Ink.mono(14, .medium))
                            .foregroundStyle(Ink.fg)
                            .frame(minWidth: 44, minHeight: 44)
                            .padding(.horizontal, 4)
                            .overlay(RoundedRectangle(cornerRadius: 4).stroke(Ink.borderStrong, lineWidth: 1))
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(key.rawValue)
                }
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
        }
    }
}

/// Errors from the Mac, such as a tab that closed, for a few seconds.
struct NoticeBanner: View {
    @Environment(Remote.self) private var remote

    var body: some View {
        if let notice = remote.notice {
            Text(notice)
                .font(.system(size: 13))
                .foregroundStyle(Ink.fg)
                .padding(.horizontal, 14)
                .padding(.vertical, 10)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Ink.bg)
                .overlay(Rectangle().stroke(Ink.danger, lineWidth: 1))
                .padding(12)
                .task(id: notice) {
                    try? await Task.sleep(for: .seconds(4))
                    if remote.notice == notice { remote.notice = nil }
                }
        }
    }
}
