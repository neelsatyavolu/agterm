import AgTermCore
import AppKit

final class AppDelegate: NSObject, NSApplicationDelegate {
    private var controller: MainWindowController?
    private var shortcutObserver: NSObjectProtocol?
    /// Set by Quit and End Sessions: this quit ends the tabs' shells instead of leaving them running.
    private var endSessionsOnQuit = false

    func applicationDidFinishLaunching(_ notification: Notification) {
        // Read before anything this run could save tabs, so a first launch never looks like an update.
        let previousInstall = FileManager.default.fileExists(atPath: WorkspaceStore.fileURL.path)
        AgentIntegration.freeReopenShortcut()
        NSApp.mainMenu = buildMenu()
        AgentIntegration.installShellIntegration()
        AgentTerminalView.installScrollSmoothing()
        QuickCommandRunner.shared.warmUp()
        Notifier.shared.start()
        let controller = MainWindowController()
        self.controller = controller
        #if DEBUG
        if let outDir = ProcessInfo.processInfo.environment["AGTERM_SELFTEST"] {
            SelfTest.run(controller, outDir: outDir)
            return
        }
        #endif
        controller.showWindow(nil)
        NSApp.activate(ignoringOtherApps: true)
        WhatsNew.showIfUpdated(in: controller, previousInstall: previousInstall)
        askForDiskAccessIfNeeded()
        TeamsSync.shared.start()
        TeamSessions.shared.start()
        TeamAccounts.shared.start()
        SignInPrompt.showOnce(over: controller.window)
        UsageMonitor.shared.start()
        RemoteClient.shared.startIfEnabled()
        Analytics.start()
        KeepAwake.shared.start()
        PerchLink.shared.start()
        SharedTabs.shared.controller = controller
        ComputerLinks.shared.controller = controller
        MacWorker.update()
        // Read transcripts in the background once launch has settled, so Window → Usage opens ready.
        DispatchQueue.main.asyncAfter(deadline: .now() + 15) { UsageScanner.shared.scan { _ in } }
    }

    func applicationDidBecomeActive(_ notification: Notification) {
        MainActor.assumeIsolated { ComputerLinks.shared.refresh(olderThan: 60) }
    }

    /// Every other installed agent, listed when the menu opens (the PATH is found after launch).
    private let moreAgents = MoreAgentsMenu()
    private lazy var recentlyClosed = RecentlyClosedMenu { [weak self] in self?.controller?.closedTabs }

    private func moreAgentsItem() -> NSMenuItem {
        let item = NSMenuItem(title: "New Tab With Agent", action: nil, keyEquivalent: "")
        let menu = NSMenu(title: "New Tab With Agent")
        menu.delegate = moreAgents
        item.submenu = menu
        return item
    }

    private func recentlyClosedItem() -> NSMenuItem {
        let item = NSMenuItem(title: "Recently Closed", action: nil, keyEquivalent: "")
        let menu = NSMenu(title: "Recently Closed")
        menu.delegate = recentlyClosed
        item.submenu = menu
        return item
    }

    private func updatesItem() -> NSMenuItem {
        let item = NSMenuItem(title: "Check for Updates…", action: #selector(Updater.checkForUpdates(_:)), keyEquivalent: "")
        item.target = Updater.shared
        item.isHidden = !Updater.shared.isAvailable
        return item
    }

    private func keepAwakeItem() -> NSMenuItem {
        let item = NSMenuItem(title: "Keep Mac Awake While Agents Run", action: #selector(KeepAwake.toggleEnabled(_:)), keyEquivalent: "")
        item.target = KeepAwake.shared
        return item
    }

    @objc func showSettings() {
        SettingsWindowController.shared.show()
    }

    @objc func showTeamDashboard() {
        MainActor.assumeIsolated { TeamsWindowController.shared.show() }
    }

    @objc func showWelcome() {
        WelcomeWindowController.shared.show(over: controller)
    }

    @objc func showSignIn() { MainActor.assumeIsolated { SignInPrompt.shared.show(over: controller?.window) } }

    @objc func showWhatsNew() {
        guard let controller else { return }
        controller.window?.makeKeyAndOrderFront(nil)
        WhatsNew.showAll(in: controller)
    }

    /// Asked on every launch until granted; "Later" keeps the app usable for this session.
    private func askForDiskAccessIfNeeded() {
        if SessionHelper.lostPermissions { return offerToEndOldSessions() }
        guard DiskAccessMonitor.shared.status == .denied, let window = controller?.window else { return }
        let alert = NSAlert()
        alert.messageText = "Give agterm Full Disk Access"
        alert.informativeText = """
            Agents and tools you run in agterm get the same access as agterm. Without Full Disk Access, \
            macOS blocks them from Desktop, Documents, Mail and other apps' data, or asks again and again.

            In System Settings, turn on agterm under Full Disk Access. If it isn't listed, drag agterm \
            from the Finder window into the list. agterm asks again at launch until it has access.
            """
        alert.addButton(withTitle: "Open System Settings")
        alert.addButton(withTitle: "Later")
        alert.beginSheetModal(for: window) { response in
            if response == .alertFirstButtonReturn { DiskAccessMonitor.openSystemSettings() }
        }
    }

    /// The kept tabs run in a helper whose file an update replaced, so macOS blocks them from
    /// Documents and other protected folders; only a new helper gets the permissions back.
    private func offerToEndOldSessions() {
        guard let window = controller?.window else { return }
        let alert = NSAlert()
        alert.messageText = "Your tabs have lost Full Disk Access"
        alert.informativeText = """
            The tabs kept from before this update run in a session helper started by the old version \
            of agterm. macOS stopped honoring its permissions when the update replaced it, so agents \
            in these tabs get "Operation not permitted" in Documents and other protected folders.

            Quit and End Sessions ends these tabs' programs; tabs you open after relaunching have \
            agterm's permissions again. Future updates don't do this.
            """
        alert.addButton(withTitle: "Quit and End Sessions")
        alert.addButton(withTitle: "Later")
        alert.beginSheetModal(for: window) { [weak self] response in
            if response == .alertFirstButtonReturn { self?.quitAndEndSessions() }
        }
    }

    /// Quitting (⌘Q, an update's relaunch) leaves the tabs' shells running in the helper for the
    /// next launch; Quit and End Sessions ends them. Agents on a team login keep it only across
    /// an update's relaunch: nothing renews the loan while agterm is closed.
    func applicationWillTerminate(_ notification: Notification) {
        // Read the tabs before the quit lets go of them.
        let keptTabs = endSessionsOnQuit || !Updater.shared.isRelaunchingForUpdate ? nil : controller?.keptTabIDs
        controller?.quit(endingSessions: endSessionsOnQuit)
        KeepAwake.shared.stop()
        TeamAccounts.shared.giveBackAll(keepingAgentsIn: keptTabs)
        Analytics.flushAtQuit()
    }

    @objc func quitAndEndSessions() {
        endSessionsOnQuit = true
        NSApp.terminate(nil)
    }

    /// Asks only about programs the quit would stop: those in in-process tabs, or every one when
    /// ending sessions, and agents on a team login unless an update is relaunching agterm.
    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        let reply = shouldTerminate()
        if reply == .terminateCancel { endSessionsOnQuit = false }
        return reply
    }

    private func shouldTerminate() -> NSApplication.TerminateReply {
        if controller?.window?.attachedSheet != nil { return .terminateCancel }
        let running = controller?.runningPrograms(endingSessions: endSessionsOnQuit) ?? []
        // Ending sessions lists every program already; an update's relaunch keeps team logins.
        let stopsKeptTeamAgents = !endSessionsOnQuit && !Updater.shared.isRelaunchingForUpdate
        let teamAgents = stopsKeptTeamAgents ? controller?.teamAgentsStopping(TeamAccounts.shared.teamAgentsByTab) ?? [] : []
        // Agents kept in the helper don't stop on a plain quit, but they do when the Mac turns off.
        // An update's relaunch is back in seconds, so it doesn't offer the cloud.
        let moving = endSessionsOnQuit || Updater.shared.isRelaunchingForUpdate ? [] : cloudMoveItems()
        guard !running.isEmpty || !teamAgents.isEmpty || !moving.isEmpty else { return .terminateNow }
        let alert = NSAlert()
        alert.messageText = "Quit agterm?"
        alert.informativeText = [running.isEmpty ? nil : "Still running:\n" + running.joined(separator: "\n"),
                                 teamAgents.isEmpty ? nil : teamAgents.joined(separator: "\n"),
                                 moving.isEmpty ? nil : "Agents are working. Move them to the cloud instead? They keep working while this Mac is off."]
            .compactMap { $0 }.joined(separator: "\n\n")
        alert.addButton(withTitle: "Quit")
        alert.addButton(withTitle: "Cancel")
        if !moving.isEmpty { alert.addButton(withTitle: "Move to Cloud, Then Quit") }
        switch alert.runModal() {
        case .alertFirstButtonReturn: return .terminateNow
        case .alertThirdButtonReturn: return moveThenQuit(moving)
        default: return .terminateCancel
        }
    }

    /// Local tabs a quit could move to the cloud instead, when a cloud machine is set and an agent runs in one.
    private func cloudMoveItems() -> [CloudMove.Item] {
        guard CloudAccount.isEnabled, CloudHost.configured != nil, let controller else { return [] }
        let items = CloudMove.preflight(controller.sessions)
        return items.contains { $0.agent != nil } ? items : []
    }

    /// Quits once the tabs are in the cloud; stays open if that fails (a notification says why).
    private func moveThenQuit(_ items: [CloudMove.Item]) -> NSApplication.TerminateReply {
        guard let controller, let cloud = CloudHost.configured else { return .terminateCancel }
        CloudReturn.movedAway = true
        controller.moveToCloud(items, cloud: cloud) { outcome in
            if case .moved = outcome { return NSApp.reply(toApplicationShouldTerminate: true) }
            NSApp.reply(toApplicationShouldTerminate: false)
        }
        return .terminateLater
    }

    private func buildMenu() -> NSMenu {
        let main = NSMenu()
        main.addItem(submenu("agterm", [
            item("About agterm", #selector(NSApplication.orderFrontStandardAboutPanel(_:))),
            item("What's New…", #selector(AppDelegate.showWhatsNew)),
            item("Welcome to agterm 1.2…", #selector(AppDelegate.showWelcome)),
            item("Connect Your Computers…", #selector(AppDelegate.showSignIn)),
            .separator(),
            item("Settings…", #selector(AppDelegate.showSettings), ","),
            updatesItem(),
            keepAwakeItem(),
            .separator(),
            item("Hide agterm", #selector(NSApplication.hide(_:)), "h"),
            item("Quit agterm", #selector(NSApplication.terminate(_:)), "q"),
            // No shortcut: ⌥⌘Q means "quit and keep windows" in macOS apps.
            item("Quit and End Sessions", #selector(AppDelegate.quitAndEndSessions)),
        ]))
        main.addItem(submenu("Shell", [
            item("New Tab", #selector(MainWindowController.newTab), "t"),
            item("Reopen Closed Tab", #selector(MainWindowController.reopenClosedTab), "t", [.command, .shift]),
            recentlyClosedItem(),
        ] + (!CloudAccount.isEnabled ? [] : [
            item("New Cloud Tab", #selector(MainWindowController.newCloudTab)),
            item("Move All Tabs to Cloud…", #selector(MainWindowController.moveAllToCloud)),
        ]) + [
            newAgentTabItem(),
        ] + Self.agentItems([.claude, .codex, .grok]) + [
            moreAgentsItem(),
            .separator(),
            item("Write a Command…", #selector(MainWindowController.toggleCommandBar), "k"),
            item("Search Conversations…", #selector(MainWindowController.searchConversations), "f", [.command, .shift]),
            .separator(),
            item("Split Right", #selector(MainWindowController.splitRight), "d"),
            item("Split Down", #selector(MainWindowController.splitDown), "d", [.command, .shift]),
            item("Unsplit", #selector(MainWindowController.unsplitTab)),
            .separator(),
            item("Rename Tab…", #selector(MainWindowController.renameTab)),
            item("Mark Tab as Unread", #selector(MainWindowController.toggleUnread as (MainWindowController) -> () -> Void), "u", [.command, .option]),
            item("Close Tab", #selector(MainWindowController.closeTab), "w"),
        ]))
        main.addItem(submenu("Git", [
            item("Show Changes", #selector(MainWindowController.toggleChanges), "e", [.command, .shift]),
            item("Commit…", #selector(MainWindowController.showCommit), "c", [.command, .option]),
            item("Open Pull Request", #selector(MainWindowController.openPullRequest)),
            .separator(),
            item("New Worktree Tab…", #selector(MainWindowController.newWorktreeTab), "n", [.command, .shift]),
            item("Remove This Worktree…", #selector(MainWindowController.removeWorktree)),
            .separator(),
            handOffItem(),
        ]))
        main.addItem(submenu("Edit", [
            item("Copy", #selector(NSText.copy(_:)), "c"),
            item("Paste", #selector(NSText.paste(_:)), "v"),
            item("Select All", #selector(NSText.selectAll(_:)), "a"),
        ]))
        main.addItem(submenu("View", [
            item("Command Palette…", #selector(MainWindowController.toggleCommandPalette), "p", [.command, .shift]),
            .separator(),
            item("Bigger", #selector(MainWindowController.biggerFont), "="),
            item("Smaller", #selector(MainWindowController.smallerFont), "-"),
            item("Actual Size", #selector(MainWindowController.resetFont), "0"),
            .separator(),
            item("Session Timeline", #selector(MainWindowController.toggleSessionTimeline), "l", [.command, .shift]),
            item("Tabs on the Left", #selector(MainWindowController.toggleTabsOnLeft), "s", [.command, .control]),
            item("Switch Computer", #selector(MainWindowController.toggleComputer), "m", [.command, .control]),
            .separator(),
            item("Chat", #selector(MainWindowController.toggleChat), "`", [.control]),
        ]))
        var windowItems: [NSMenuItem] = [
            item("Minimize", #selector(NSWindow.performMiniaturize(_:)), "m"),
            .separator(),
            item("Team Dashboard", #selector(AppDelegate.showTeamDashboard)),
            item("Usage", #selector(MainWindowController.showUsage), "u", [.command, .shift]),
            item("Project Memory", #selector(MainWindowController.showProjectMemory)),
            .separator(),
            item("Show Next Tab", #selector(MainWindowController.nextTab), "]", [.command, .shift]),
            item("Show Previous Tab", #selector(MainWindowController.previousTab), "[", [.command, .shift]),
            item("Move Tab Left", #selector(MainWindowController.moveTabLeft), String(UnicodeScalar(NSLeftArrowFunctionKey)!), [.command, .shift]),
            item("Move Tab Right", #selector(MainWindowController.moveTabRight), String(UnicodeScalar(NSRightArrowFunctionKey)!), [.command, .shift]),
            item("Next Tab", #selector(MainWindowController.nextTab), "\t", [.control]),
            item("Previous Tab", #selector(MainWindowController.previousTab), "\t", [.control, .shift]),
            .separator(),
            item("Select Next Pane", #selector(MainWindowController.nextPane), "]"),
            item("Select Previous Pane", #selector(MainWindowController.previousPane), "["),
            item("Select Pane Left", #selector(MainWindowController.selectPaneLeft), arrow(NSLeftArrowFunctionKey), [.command, .option]),
            item("Select Pane Right", #selector(MainWindowController.selectPaneRight), arrow(NSRightArrowFunctionKey), [.command, .option]),
            item("Select Pane Above", #selector(MainWindowController.selectPaneAbove), arrow(NSUpArrowFunctionKey), [.command, .option]),
            item("Select Pane Below", #selector(MainWindowController.selectPaneBelow), arrow(NSDownArrowFunctionKey), [.command, .option]),
            .separator(),
        ]
        for n in 1...9 {
            let tab = item(n == 9 ? "Last Tab" : "Tab \(n)", #selector(MainWindowController.selectTabFromMenu(_:)), "\(n)")
            tab.tag = n
            windowItems.append(tab)
        }
        let windowMenu = submenu("Window", windowItems)
        NSApp.windowsMenu = windowMenu.submenu
        main.addItem(windowMenu)
        return main
    }

    /// "New <agent> Tab" items. Claude Code, Codex and Grok keep ⌥⌘1–3 wherever they appear.
    static func agentItems(_ agents: [AgentKind], target: AnyObject? = nil, shortcuts: Bool = true) -> [NSMenuItem] {
        agents.map { agent in
            let item = NSMenuItem(title: "New \(agent.title) Tab", action: #selector(MainWindowController.newAgentTabFromMenu(_:)),
                                  keyEquivalent: "")
            if shortcuts, let index = [AgentKind.claude, .codex, .grok].firstIndex(of: agent) {
                item.keyEquivalent = "\(index + 1)"
                item.keyEquivalentModifierMask = [.command, .option]
            }
            item.representedObject = agent.id
            item.target = target
            return item
        }
    }

    private func submenu(_ title: String, _ items: [NSMenuItem]) -> NSMenuItem {
        let menu = NSMenu(title: title)
        items.forEach(menu.addItem)
        let holder = NSMenuItem(title: title, action: nil, keyEquivalent: "")
        holder.submenu = menu
        return holder
    }

    /// Its shortcut is set in Settings → Agents and follows changes there.
    private func newAgentTabItem() -> NSMenuItem {
        let item = item("New Agent Tab", #selector(MainWindowController.newDefaultAgentTab))
        item.setShortcut(AgentIntegration.newAgentTabShortcut)
        shortcutObserver = NotificationCenter.default.addObserver(forName: .agtermShortcutChanged, object: nil, queue: .main) { [weak item] _ in
            item?.setShortcut(AgentIntegration.newAgentTabShortcut)
        }
        return item
    }

    /// Git → Hand Off To: the agents that can pick up a conversation.
    private func handOffItem() -> NSMenuItem {
        submenu("Hand Off To", HandoffTarget.allCases.map { target in
            let entry = item(target.title, #selector(MainWindowController.handOffFromMenu(_:)))
            entry.representedObject = target.rawValue
            return entry
        })
    }

    private func arrow(_ key: Int) -> String { String(UnicodeScalar(key)!) }

    private func item(_ title: String, _ action: Selector, _ key: String = "",
                      _ modifiers: NSEvent.ModifierFlags = [.command]) -> NSMenuItem {
        let item = NSMenuItem(title: title, action: action, keyEquivalent: key)
        item.keyEquivalentModifierMask = modifiers
        return item
    }
}

private final class MoreAgentsMenu: NSObject, NSMenuDelegate {
    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
        guard let agents = AgentIntegration.installedAgents() else {
            menu.addItem(NSMenuItem(title: "Looking for installed agents…", action: nil, keyEquivalent: ""))
            return
        }
        AppDelegate.agentItems(agents, shortcuts: false).forEach(menu.addItem)
    }
}
