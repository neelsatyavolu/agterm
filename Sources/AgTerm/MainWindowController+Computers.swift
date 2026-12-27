import AgTermCore
import AppKit

/// Looking at a paired PC or Mac: the sidebar lists its tabs and the pane shows the one you pick, live,
/// while this Mac's tabs wait underneath as they were (docs/pc-tabs.md).
extension MainWindowController {
    // MARK: Switching

    @MainActor func updateComputerButton() {
        for button in [sidebar.computerButton, tabBar.computerButton] {
            button.name = viewed.map { $0.reconnecting ? "Reconnecting…" : $0.name } ?? "This Mac"
            button.isHidden = viewed == nil && MacPairings.names.isEmpty && ComputerLinks.shared.unpaired.isEmpty
        }
    }

    @MainActor func computerMenu() -> NSMenu {
        let menu = NSMenu()
        for name in [nil] + MacPairings.names.map(Optional.some) {
            let item = NSMenuItem(title: name ?? "This Mac", action: #selector(switchComputer(_:)), keyEquivalent: "")
            item.target = self
            item.representedObject = name
            item.state = viewed?.name == name ? .on : .off
            // Only what's known without asking a computer nobody is looking at.
            if name == nil {
                item.badge = tabCount(sessions.map(\.status))
            } else if let viewed, viewed.name == name, viewed.connected {
                item.badge = tabCount(viewed.rows.map(\.tabStatus))
            }
            menu.addItem(item)
        }
        let others = ComputerLinks.shared.unpaired
        if !others.isEmpty { menu.addItem(.separator()) }
        for computer in others {
            let item = NSMenuItem(title: "Connect to \(computer.name)…", action: #selector(runMenuAction(_:)), keyEquivalent: "")
            item.target = self
            item.representedObject = MenuAction { MainActor.assumeIsolated { ComputerLinks.shared.connect(to: computer) } }
            menu.addItem(item)
        }
        return menu
    }

    private func tabCount(_ statuses: [TabStatus]) -> NSMenuItemBadge {
        let waiting = statuses.filter { $0 == .waiting }.count
        let tabs = statuses.count == 1 ? "1 tab" : "\(statuses.count) tabs"
        return NSMenuItemBadge(string: waiting == 0 ? tabs : "\(tabs) · \(waiting) \(waiting == 1 ? "needs" : "need") you")
    }

    /// The window's title and the strip above the terminal, for the other computer's tab.
    func showComputerTitle(_ computer: ViewedComputer) {
        let row = computer.rows.first { $0.id == computer.selectedID }
        window?.title = row?.title ?? computer.name
        titleStrip.title = row?.title ?? ""
        titleStrip.logo = row?.agent.flatMap(AgentLogo.image(for:))
        titleStrip.chatMode = nil
        titleStrip.chatInfo = nil
    }

    @objc func switchComputer(_ sender: NSMenuItem) {
        guard let name = sender.representedObject as? String else { return leaveComputer() }
        guard viewed?.name != name, let pairing = MacPairings.find(name) else { return }
        view(pairing)
    }

    /// ⌃⌘M: the first paired computer, or back to this Mac.
    @objc func toggleComputer() {
        if viewed != nil { return leaveComputer() }
        guard let pairing = MacPairings.find(nil) else {
            return SettingsWindowController.shared.show(pane: "Macs & PCs")
        }
        view(pairing)
    }

    func view(_ pairing: MacPairing) {
        viewed?.stop()
        let computer = ViewedComputer(pairing)
        computer.onChange = { [weak self] in
            self?.updateComputerNotice()
            self?.render()
        }
        computer.onShow = { [weak self] in self?.showComputerTab() }
        viewed = computer
        cancelLocalOverlays()
        showComputerTab()
        render()
    }

    /// Back to this Mac's tabs.
    func leaveComputer() {
        guard let computer = viewed else { return }
        computer.stop()
        container.subviews.filter { $0 is PcTerminalPane }.forEach { $0.removeFromSuperview() }
        viewed = nil
        container.isBlank = false
        computerNotice.removeFromSuperview()
        select(selected)
    }

    // MARK: Showing

    /// Puts its tab in the pane, over this Mac's hidden ones.
    private func showComputerTab() {
        guard let viewed else { return }
        let now = Date()
        for session in sessions {
            session.view.isHidden = true
            chats[session.tabID]?.isHidden = true
            session.setFocused(false, now: now)
        }
        panePicker.isHidden = true
        let shown = viewed.session?.view.superview as? PcTerminalPane
        container.subviews.filter { $0 is PcTerminalPane && $0 !== shown }.forEach { $0.removeFromSuperview() }
        if let session = viewed.session {
            let pane = shown ?? PcTerminalPane(session.view)
            if pane.superview !== container { container.addSubview(pane) }
            container.show(.pane(session.tabID), views: [session.tabID: pane], focused: session.tabID)
            container.needsLayout = true // A reattached tab can have the same id and a new view.
            container.layoutSubtreeIfNeeded()
            session.setFocused(window?.isKeyWindow ?? true, now: now)
            window?.makeFirstResponder(session.view)
        }
        updateComputerNotice()
    }

    /// What the pane says when it has no tab to show.
    private func updateComputerNotice() {
        guard let viewed else { return }
        container.isBlank = viewed.session == nil
        let text: String? = if let problem = viewed.problem { "\(viewed.name) can't show its tabs right now: \(problem)" }
            else if !viewed.connected { "Connecting to \(viewed.name)…" }
            else if viewed.rows.isEmpty { "No tabs are open on \(viewed.name). Press ⌘T to open one." }
            else if viewed.session == nil { "Opening the tab…" }
            else { nil }
        // A break in the connection leaves the last screen up; the sidebar says so.
        guard let text, viewed.session == nil || viewed.session?.signals.exited == true else { return computerNotice.removeFromSuperview() }
        computerNotice.stringValue = text
        computerNotice.textColor = Theme.fg2
        guard computerNotice.superview == nil else { return }
        container.addSubview(computerNotice)
        NSLayoutConstraint.activate([
            computerNotice.centerXAnchor.constraint(equalTo: container.centerXAnchor),
            computerNotice.centerYAnchor.constraint(equalTo: container.centerYAnchor),
            computerNotice.widthAnchor.constraint(lessThanOrEqualToConstant: 420),
            computerNotice.leadingAnchor.constraint(greaterThanOrEqualTo: container.leadingAnchor, constant: 20),
        ])
    }

    func computerModels(_ computer: ViewedComputer) -> [TabModel] {
        computer.rows.map { row in
            let selected = row.id == computer.selectedID
            var model = TabModel(topic: row.title, folder: row.folder, git: row.branch.map { GitSummary(branch: $0) },
                                 agentDiff: row.agent == nil ? nil : DiffCount(added: row.added ?? 0, removed: row.removed ?? 0),
                                 status: row.tabStatus, selected: selected)
            model.focused = selected
            model.agent = row.agent.map { AgentKind.named($0)?.title ?? $0 }
            model.model = row.model
            let spent = [UsageText.cost(row.costUSD ?? 0, incomplete: row.costIsPartial ?? false), UsageText.tokens(row.tokens ?? 0)].compactMap { $0 }
            model.usage = row.agent == nil || spent.isEmpty ? nil : spent.joined(separator: " · ")
            model.need = row.need
            model.program = row.agent == nil && row.shell != row.title ? row.shell : nil
            model.logo = row.agent.flatMap(AgentLogo.image(for:))
            model.unread = row.unread == true
            return model
        }
    }

    // MARK: Menus

    /// The + button's right-click menu there: its shells, then its agents.
    func newTabMenu(_ computer: ViewedComputer) -> NSMenu {
        let menu = NSMenu()
        func add(_ title: String, _ open: @escaping () -> Void) {
            let item = NSMenuItem(title: title, action: #selector(runMenuAction(_:)), keyEquivalent: "")
            item.target = self
            item.representedObject = MenuAction(run: open)
            menu.addItem(item)
        }
        for shell in computer.shells { add("New \(shell) Tab") { [weak computer] in computer?.open(shell: shell) } }
        if !computer.shells.isEmpty, !computer.agents.isEmpty { menu.addItem(.separator()) }
        for agent in computer.agents { add("New \(agent.title) Tab") { [weak computer] in computer?.open(command: agent.command) } }
        return menu
    }

    func tabMenu(_ computer: ViewedComputer, _ index: Int) -> NSMenu {
        let menu = NSMenu()
        guard computer.rows.indices.contains(index) else { return menu }
        let row = computer.rows[index]
        for (title, action) in [
            ("Copy Folder Path", { NSPasteboard.general.clearContents(); NSPasteboard.general.setString(row.cwd, forType: .string) }),
            ("Close Tab", { [weak self, weak computer] in if let computer { self?.confirmClose(computer, row.id) } }),
        ] as [(String, () -> Void)] {
            let item = NSMenuItem(title: title, action: #selector(runMenuAction(_:)), keyEquivalent: "")
            item.target = self
            item.representedObject = MenuAction(run: action)
            menu.addItem(item)
        }
        return menu
    }

    @objc func runMenuAction(_ sender: NSMenuItem) { (sender.representedObject as? MenuAction)?.run() }

    /// Closing another computer's tab ends it there, so it asks first when something is running.
    func confirmClose(_ computer: ViewedComputer, _ id: String?) {
        guard let row = computer.rows.first(where: { $0.id == id }), let window, window.attachedSheet == nil else { return }
        computer.close(row.id) { [weak self, weak computer] in
            guard let self, let computer, self.viewed === computer else { return }
            self.askToEnd(row, on: computer, in: window)
        }
    }

    private func askToEnd(_ row: ComputerTabs.Row, on computer: ViewedComputer, in window: NSWindow) {
        guard window.attachedSheet == nil else { return }
        let what = row.agent.map { AgentKind.named($0)?.title ?? $0 } ?? "A program"
        let alert = NSAlert()
        alert.messageText = "Close this tab on \(computer.name)?"
        alert.informativeText = "\(what) is still running in \(row.folder). Closing the tab ends it."
        alert.addButton(withTitle: "Close")
        alert.addButton(withTitle: "Cancel")
        alert.beginSheetModal(for: window) { response in
            if response == .alertFirstButtonReturn { computer.close(row.id, force: true) }
        }
    }

    /// The menu commands that make sense for a tab on another computer; the rest act on files,
    /// panes and conversations on this Mac.
    func worksOnComputer(_ action: Selector?) -> Bool {
        let works: [Selector] = [
            #selector(newTab), #selector(closeTab), #selector(nextTab), #selector(previousTab), #selector(selectTabFromMenu(_:)),
            #selector(biggerFont), #selector(smallerFont), #selector(resetFont), #selector(toggleTabsOnLeft), #selector(showUsage),
            #selector(toggleComputer), #selector(switchComputer(_:)), #selector(runMenuAction(_:)), #selector(searchConversations),
        ]
        return action.map(works.contains) ?? false
    }
}

private final class MenuAction {
    let run: () -> Void
    init(run: @escaping () -> Void) { self.run = run }
}
