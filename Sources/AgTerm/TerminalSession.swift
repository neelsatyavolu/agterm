import AgTermCore
import AgTermSessionKit
import AppKit
import SwiftTerm

/// One tab: a shell in a pty plus what we know about the program running in it.
final class TerminalSession: NSObject, AgentTerminalViewDelegate {
    let view: AgentTerminalView
    private(set) var rawTitle = ""
    private(set) var parsedTitle = ParsedTitle(topic: "", activity: .unknown)
    private(set) var cwd: String {
        didSet { if cwd != oldValue { FolderIndex.shared.visit(cwd) } }
    }
    private(set) var foregroundName: String?
    private var foregroundPid: pid_t?
    /// The latest look at the foreground; for a cloud tab, the cloud machine's last answer.
    private var foreground: ForegroundInfo?
    private(set) var git: GitSummary?
    /// The coding agent in the foreground (claude, codex, grok…), if any.
    private(set) var agentName: String?
    /// Working tree when that agent started; its changes are measured from here.
    var agentBaseline: GitPoller.AgentBaseline?
    var agentBaselineRequested = false
    private(set) var agentDiff: (added: Int, removed: Int)?
    /// The agent's model and spend so far (Claude Code and Codex); nil until its transcript is read.
    private(set) var agentUsage: AgentUsage?
    /// When the current agent started, and (for Claude) the conversation it's in.
    private(set) var agentStartedAt: Date?
    private(set) var claudeSessionID: String?
    /// The agent process and session last joined with its login for Teams, and when a Codex
    /// rollout was last looked for (reading open files is too slow to do on every poll).
    private var loginRecorded: String?
    private var codexRolloutCheckedAt: Date?
    /// The rollout Codex had open at that last look, and what its end said at the size it had then.
    private(set) var codexRolloutPath: String?
    private var codexTurn: (path: String, size: UInt64, busy: Bool?)?
    /// Claude's session name from its transcript, shown when its terminal title is generic.
    private var transcriptTitle: String?
    /// Whether `transcriptTitle` is the conversation's name, which beats what its agent reports.
    private var transcriptTitleIsName = false
    /// The conversation's name as its agent reports it (Antigravity, which sets no terminal title).
    private var reportedTitle: String?
    /// The screen changed since it was last read for a permission prompt.
    private var screenChanged = true
    /// The name given with Rename Tab…; when set it replaces the automatic title.
    var name: String? {
        didSet { if name != oldValue { onChange?() } }
    }
    /// Pinned to the top of the tab list.
    var pinned = false {
        didSet { if pinned != oldValue { onChange?() } }
    }
    /// Marked unread, to come back to; cleared when you next go to the tab.
    private(set) var markedUnread = false {
        didSet { if markedUnread != oldValue { onChange?() } }
    }
    /// Marked, or finished while you were in another tab.
    var isUnread: Bool { markedUnread || status == .done }

    func setUnread(_ on: Bool) {
        markedUnread = on
        guard !on else { return }
        signals.lastSeen = Date()
        tick(now: Date())
    }
    private(set) var signals = StatusSignals()
    /// The message being typed for you or another agent, and any waiting behind it (`AgentDelivery`).
    var delivery: Task<AgentDelivery.Outcome, Never>?

    /// A message from your phone counts as you typing here.
    func typedFromPhone() { signals.lastInput = Date() }
    /// When each recent stretch of typing in this tab stopped (the newest 64): a Grok
    /// conversation made just after one is this tab's `/new`, not one started elsewhere.
    private(set) var typingStops: [Date] = []
    private(set) var status: TabStatus = .idle
    let shellName: String
    private let shellPath: String
    /// The shell runs on the cloud machine.
    private(set) var isCloud = false

    /// Called when anything shown on the tab may have changed.
    var onChange: (() -> Void)?
    /// Called when the status changes (for notifications).
    var onStatusChange: ((TabStatus) -> Void)?
    /// Called when the screen changes right after a keystroke (the shell echoing what you type).
    var onTyped: (() -> Void)?
    /// Called when the shell exits on its own with status 0.
    var onCleanExit: (() -> Void)?
    /// Typed into the shell once its first prompt appears (resuming a restored agent).
    private var pendingCommand: String?

    /// `restoring` brings back a tab saved at the last quit: its history, then its agent.
    /// `command` is typed at the first prompt (starting an agent from the Shell menu).
    init(cwd: String, restoring saved: SavedTab? = nil, command: String? = nil) {
        // A tab coming back from the cloud keeps its id, as one reattached here does.
        tabID = saved?.tabID ?? UUID().uuidString
        self.cwd = cwd
        FolderIndex.shared.visit(cwd)
        shellPath = ProcInfo.loginShell()
        shellName = (shellPath as NSString).lastPathComponent
        view = Self.makeView()
        super.init()
        setUpView()
        restore(saved, command: command)
        view.attach(spawnShell())
    }

    /// Reconnects to a shell the helper kept. The helper's replay is the tab's history, so the saved
    /// one isn't shown and nothing is typed. If the shell is gone, opens a new one restoring `saved`.
    /// The tab keeps the id its shell was started with (from the save; a shell nobody saved gets a
    /// new one), since agents launched there report under it.
    init(attaching info: SessionInfo, saved: SavedTab?) {
        tabID = saved?.tabID ?? UUID().uuidString
        name = saved?.name
        pinned = saved?.pinned == true
        markedUnread = saved?.unread == true
        // The shell's folder now; the helper's is where it started.
        cwd = ProcInfo.cwd(pid: info.pid) ?? info.cwd
        FolderIndex.shared.visit(cwd)
        shellPath = ProcInfo.loginShell()
        shellName = (shellPath as NSString).lastPathComponent
        view = Self.makeView()
        super.init()
        setUpView()
        if let link = try? SessionHelper.shared()?.attach(id: info.id) {
            view.attach(link)
        } else {
            restore(saved, command: nil)
            // The agent may still be running in the helper's shell; don't start a second one.
            pendingCommand = nil
            view.attach(spawnShell())
        }
    }

    /// A new shell on a cloud machine (cloud sessions), or the one it already runs as `attaching`
    /// (`saved` is that tab as last saved). The machine picks its own login shell and environment;
    /// this tab sends only its terminal settings and id. `command` is typed at the first prompt.
    /// Throws if the machine can't be reached.
    init(cloud: CloudHost, cwd: String, attaching id: String? = nil, saved: SavedTab? = nil, command: String? = nil) throws {
        let tabID = saved?.tabID ?? UUID().uuidString
        let view = Self.makeView()
        let terminal = view.getTerminal()
        let env = ["TERM=xterm-256color", "COLORTERM=truecolor", "TERM_PROGRAM=agterm", "AGTERM_TAB_ID=\(tabID)",
                   "LANG=\(ProcessInfo.processInfo.environment["LANG"] ?? "en_US.UTF-8")"]
        let shellPath = ProcInfo.loginShell()
        let request = SpawnRequest(executable: shellPath, argv: ["-" + (shellPath as NSString).lastPathComponent], env: env,
                                   cwd: cwd, cols: UInt16(terminal.cols), rows: UInt16(terminal.rows))
        let link = try id.map(cloud.attach) ?? cloud.spawn(request)
        self.tabID = tabID
        self.cwd = cwd
        self.shellPath = shellPath
        shellName = (shellPath as NSString).lastPathComponent
        self.view = view
        isCloud = true
        name = saved?.name
        pinned = saved?.pinned == true
        markedUnread = saved?.unread == true
        super.init()
        setUpView()
        pendingCommand = command
        // A tab moved here keeps the history it had on the Mac.
        if id == nil, let saved, !saved.scrollback.isEmpty {
            view.feed(text: saved.scrollback + "\r\n\u{1b}[0;2m— moved to the cloud —\u{1b}[0m\r\n")
        }
        view.attach(link)
        link.onForeground = { [weak self] in self?.received($0) }
    }

    /// A tab on a paired PC, shown here while you look at that PC (`ViewedComputer`). It runs, and is
    /// saved and followed, there; letting go of this leaves it running.
    init(showing row: ComputerTabs.Row, link: HelperLink) {
        tabID = row.id
        cwd = row.cwd
        shellPath = ""
        shellName = row.shell
        view = Self.makeView()
        isCloud = true
        name = row.title
        super.init()
        setUpView()
        view.isRemoteView = true
        view.attach(link)
    }

    private static func makeView() -> AgentTerminalView {
        var options = TerminalOptions.default
        options.scrollback = Scrollback.maxLines
        return AgentTerminalView(frame: .zero, font: nil, options: options)
    }

    private func setUpView() {
        configure()
        applyAppearance()
        view.processDelegate = self
    }

    private func restore(_ saved: SavedTab?, command: String?) {
        if let saved {
            if !saved.scrollback.isEmpty {
                view.feed(text: saved.scrollback + "\r\n\u{1b}[0;2m— restored \(Self.restoredStamp()) —\u{1b}[0m\r\n")
            }
            pendingCommand = saved.resume
            name = saved.name
            pinned = saved.pinned == true
            markedUnread = saved.unread == true
        }
        if let command { pendingCommand = command }
    }

    /// A login shell in the sessions helper, or in-process if the helper can't be used.
    private func spawnShell() -> PtyLink {
        let terminal = view.getTerminal()
        let request = SpawnRequest(executable: shellPath, argv: ["-" + shellName], env: environment(), cwd: cwd,
                                   cols: UInt16(terminal.cols), rows: UInt16(terminal.rows))
        if let helper = SessionHelper.shared() {
            do {
                return try helper.spawn(request)
            } catch {
                NSLog("agterm: the sessions helper couldn't start a shell (%@); running it in-process", String(describing: error))
            }
        }
        return LocalLink(request, size: view.windowSize())
    }

    private static func restoredStamp() -> String {
        let formatter = DateFormatter()
        formatter.dateStyle = .medium
        formatter.timeStyle = .short
        return formatter.string(from: Date())
    }

    /// The live screen as plain text, wherever you've scrolled to, trailing blank rows dropped.
    func screenText() -> String {
        let terminal = view.getTerminal()
        let top = terminal.buffer.screenTop
        var rows = (top..<top + terminal.rows).compactMap { terminal.getScrollInvariantLine(row: $0)?.plainText() }
        while rows.last?.isEmpty == true { rows.removeLast() }
        return rows.joined(separator: "\n")
    }

    /// The last `rows` lines of the tab as plain text, scrollback included, so ⌘K sees earlier
    /// commands and their output. A full-screen program (alternate screen) has only its screen.
    func recentText(rows: Int) -> String {
        let terminal = view.getTerminal()
        guard !terminal.isCurrentBufferAlternate else { return screenText() }
        let top = terminal.buffer.totalLinesTrimmed
        let end = Self.endRow(terminal, top: top)
        var lines = (max(top, end - rows)..<end).compactMap { terminal.getScrollInvariantLine(row: $0)?.plainText() }
        while lines.last?.isEmpty == true { lines.removeLast() }
        return lines.joined(separator: "\n")
    }

    /// What to save so this tab can be reopened: folder, history and, for agents that can
    /// resume a conversation, the command that brings them back.
    func snapshot() -> SavedTab {
        pollProcess()
        return SavedTab(cwd: cwd, scrollback: Scrollback.capture(view.getTerminal()), resume: resumeCommand() ?? pendingCommand,
                        sessionID: signals.exited ? nil : view.link.sessionID, tabID: tabID, name: name,
                        inCloud: isCloud ? true : nil, pinned: pinned ? true : nil, unread: markedUnread ? true : nil)
    }

    /// The command that brings back the agent in the foreground, with `prompt` as its first
    /// message where the agent takes one; nil if nothing resumable runs. Call `pollProcess` first.
    func resumeCommand(prompt: String? = nil) -> String? {
        guard let info = foreground, !info.isShell, !signals.exited else { return nil }
        // Node can replace its argv with just "pi", hiding --no-session.
        if agentName == "pi", !isCloud, let record = currentPiRecord() {
            guard let file = record.file else { return nil }
            return AgentResume.continueCommandLine(agent: "pi", argv: info.argv, conversation: file)
        }
        // One it hasn't written yet has nothing to come back to.
        if agentName == "omp", !isCloud, let file = currentOmpSession(), !FileManager.default.fileExists(atPath: file) { return nil }
        let codexID = isCloud ? info.codexSessionID : codexRollout.flatMap(ProcInfo.firstLine).flatMap(AgentResume.codexSessionID)
        return AgentResume.commandLine(argv: info.argv, claudeSessionID: info.claudeSessionID, prompt: prompt)
            ?? codexResume(argv: info.argv, sessionID: codexID, prompt: prompt)
            ?? aglResume(argv: info.argv)
            ?? agentName.flatMap { AgentResume.continueCommandLine(agent: $0, argv: info.argv, conversation: resumableConversation) }
    }

    /// The conversation another agent (not Claude, Codex or agl) is in, when agterm knows.
    private var resumableConversation: String? {
        guard !isCloud else { return nil }
        switch agentName {
        case "agy": return foregroundGroup.flatMap(AgyConversations.open)?.deletingPathExtension().lastPathComponent
        case "pi": return piSessionFile ?? agentRecordID
        case "omp": return currentOmpSession()
        case "grok": return agentConversationID
        default: return agentRecordID
        }
    }

    /// `agl --resume <id>` for the session this tab's agl is writing (named in `~/.agl/run/<pid>.json`).
    private func aglResume(argv: [String]) -> String? {
        guard !isCloud, agentName == "agl", let group = foregroundGroup,
              let session = AglSessions.running(pid: group) else { return nil }
        return AgentResume.aglCommandLine(argv: argv, session: session)
    }

    /// `codex resume <id>` for the conversation this tab's Codex has open (it keeps its rollout
    /// file open), with the options it was started with.
    private func codexResume(argv: [String], sessionID: String?, prompt: String?) -> String? {
        guard agentName == "codex", let id = sessionID else { return nil }
        // The wrapper recorded your arguments for this very run; else read them off the process.
        let launch = AccountStore.launch(tabID: tabID, provider: .codex)
        let args = launch.flatMap { launch in agentStartedAt.map { abs(launch.startedAt.timeIntervalSince($0)) < 20 } == true ? launch.args : nil }
            ?? argv.firstIndex { ($0 as NSString).lastPathComponent.hasPrefix("codex") }.map { Array(argv[($0 + 1)...]) } ?? []
        return AgentResume.codexCommandLine(userArgs: args, sessionID: id, prompt: prompt)
    }

    /// The rollout file this tab's Codex holds open (a local tab only).
    var codexRollout: String? {
        guard !isCloud, agentName == "codex", let group = foregroundGroup else { return nil }
        return ProcInfo.codexRollout(group: group)
    }

    /// Re-reads font and colors from `Theme`; called when Settings change.
    func applyAppearance() {
        let font = Theme.terminalFont
        if view.font != font {
            let pane = view.superview as? PcTerminalPane
            // At zero size SwiftTerm changes the font without resizing and soft-resetting
            // the PC's grid, which can lose cells on the alternate screen.
            if pane?.grid != nil { view.frame.size = .zero }
            view.font = font
            pane?.fit()
        }
        view.nativeBackgroundColor = Theme.bg
        view.nativeForegroundColor = Theme.fg
        view.caretColor = Theme.accent
        view.selectedTextBackgroundColor = Theme.accentMuted
        view.minimumContrast = Theme.minimumContrast
        view.installColors(Theme.palette.ansi.map {
            SwiftTerm.Color(red: UInt16($0.r) * 257, green: UInt16($0.g) * 257, blue: UInt16($0.b) * 257)
        })
        // Programs that asked (mode 2031), like Claude Code with its theme on "auto", follow light and dark.
        view.getTerminal().colorSchemeChanged()
        view.needsDisplay = true
    }

    private func configure() {
        view.enableDrops()
        view.onOutput = { [weak self] in
            guard let self else { return }
            self.signals.lastOutput = Date()
            self.screenChanged = true
            self.runPendingCommand()
            if let input = self.signals.lastInput, Date().timeIntervalSince(input) < 1 { self.onTyped?() }
        }
        view.onInput = { [weak self] bytes in
            guard let self, !StatusRules.isReply(bytes) else { return }
            let now = Date()
            let sameStretch = self.typingStops.last.map { now.timeIntervalSince($0) < 2 } ?? false
            self.typingStops = Array(((sameStretch ? self.typingStops.dropLast() : self.typingStops[...]) + [now]).suffix(64))
            self.signals.lastInput = now
            // Esc or Ctrl-C to an agent ends its turn now, not when a spinner happens to go stale.
            if StatusRules.isInterrupt(bytes), self.agentName != nil || self.status == .working {
                self.signals.lastInterrupt = now
                self.tick(now: now)
            }
        }
        view.getTerminal().registerOscHandler(code: ProgramStatus.osc) { [weak self] in self?.reported($0) }
        view.onBell = { [weak self] in
            self?.signals.lastBell = Date()
            self?.tick(now: Date())
        }
    }

    /// Runs the restored command shortly after the shell's first output (its prompt).
    private func runPendingCommand() {
        guard let command = pendingCommand else { return }
        pendingCommand = nil
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) { [weak self] in
            self?.view.send(txt: command + "\r")
        }
    }

    /// Stable for the tab's life (and across a reattach); agmux memory uses it to tell this tab's
    /// sessions apart.
    let tabID: String

    private func environment() -> [String] {
        var env = ProcessInfo.processInfo.environment
        AgentIntegration.shellEnvironment(&env, tabID: tabID)
        env["TERM"] = "xterm-256color"
        env["COLORTERM"] = "truecolor"
        env["TERM_PROGRAM"] = "agterm"
        env["LANG"] = env["LANG"] ?? "en_US.UTF-8"
        return env.map { "\($0.key)=\($0.value)" }
    }

    // MARK: What the tab shows

    var topic: String {
        if let name { return name }
        if transcriptTitleIsName, let transcriptTitle { return transcriptTitle }
        if let reportedTitle { return reportedTitle }
        if needsTranscriptTitle, let transcriptTitle { return transcriptTitle }
        let said = switch agentName {
        case "codex": CodexSessionTitle.withoutFolder(parsedTitle.topic, cwd: cwd)
        case "pi", "omp": PiTitle.topic(parsedTitle.topic, cwd: cwd)
        default: parsedTitle.topic
        }
        if !said.isEmpty { return said }
        // Not its program's name, which can be "grok-1.0.120-macos-aarch64" or "node".
        if let agentName { return agentName }
        if let name = foregroundName, name != shellName { return name }
        return shellName
    }

    var folder: String { PathDisplay.folder(cwd, home: NSHomeDirectory()) }

    /// The conversation id of the Claude Code, Codex or Grok agent in this local tab, which consult
    /// can copy read-only to answer a question about it. Call `pollProcess` first.
    var agentConversationID: String? {
        guard !isCloud, !signals.exited else { return nil }
        switch agentName {
        case "claude": return claudeSessionID.flatMap { claudeTranscriptExists($0) ? $0 : nil }
        case "codex": return codexRollout.flatMap(ProcInfo.firstLine).flatMap(AgentResume.codexSessionID)
        case "grok":
            // Grok doesn't say which conversation it's in; agterm gave it one when it started.
            return launchRecord(.grok)?.sessionID
        default: return nil
        }
    }

    /// Whether Claude has written this conversation yet. A session with no messages has a record but
    /// no transcript, and consult can't copy it ("No conversation found"). Looks in the tab's own
    /// login folder (CLAUDE_CONFIG_DIR) and then ~/.claude.
    private func claudeTranscriptExists(_ id: String) -> Bool {
        var configDirs = [NSHomeDirectory() + "/.claude"]
        if let launch = launchRecord(.claude) { configDirs.insert(AccountStore.home(launch.account).path, at: 0) }
        let files = FileManager.default
        return configDirs.contains { dir in
            let projects = dir + "/projects/"
            return ((try? files.contentsOfDirectory(atPath: projects)) ?? []).contains { files.fileExists(atPath: projects + $0 + "/" + id + ".jsonl") }
        }
    }

    /// What agterm recorded when it started the agent in the foreground (login, arguments, Grok's
    /// conversation), if it belongs to this very process: recorded just before the agent started,
    /// so it survives agterm restarting while the agent keeps running.
    func launchRecord(_ provider: AccountProvider) -> TabLaunch? {
        guard let launch = AccountStore.launch(tabID: tabID, provider: provider) else { return nil }
        let started = foregroundJob.flatMap(ProcInfo.startTime(pid:)) ?? agentStartedAt
        guard let started, abs(launch.startedAt.timeIntervalSince(started)) < 20 else { return nil }
        return launch
    }

    /// The foreground program is something other than the shell, e.g. an agent.
    /// Reads the kernel directly so a program started under a second ago still counts.
    var isRunningProgram: Bool {
        pollProcess()
        guard !signals.exited, let fg = foregroundPid else { return false }
        return fg != view.link.shellPid
    }

    // MARK: Polling

    func setFocused(_ focused: Bool, now: Date) {
        signals.focused = focused
        if focused { signals.lastSeen = now }
    }

    /// Recomputes status from signals. Cheap; runs twice a second.
    func tick(now: Date) {
        if signals.focused { signals.lastSeen = now }
        if StatusRules.isWorking(signals, now: now) { signals.lastWorking = now }
        let next = StatusRules.status(signals, now: now)
        if next != status {
            status = next
            onChange?()
            onStatusChange?(next)
        }
    }

    /// Reads the foreground process and its folder from the kernel. A cloud tab asks the cloud
    /// machine and uses its latest answer, a poll behind.
    func pollProcess() {
        guard !signals.exited else { return }
        if isCloud {
            (view.link as? HelperLink)?.requestForeground()
            if let foreground { apply(foreground) }
            return
        }
        let shellPid = view.link.shellPid
        guard shellPid > 0 else { return }
        let fg = ProcInfo.foregroundPid(ptyFd: view.link.ptyFd) ?? shellPid
        let isShell = fg == shellPid
        let argv = isShell ? [] : ProcInfo.arguments(pid: fg)
        let claude = !isShell && AgentCatalog.agent(argv: argv) == "claude" ? ProcInfo.claudeSession(pid: fg) : nil
        let info = ForegroundInfo(pid: fg, isShell: isShell, name: ProcInfo.name(pid: fg) ?? "", argv: argv,
                                  cwd: ProcInfo.cwd(pid: fg) ?? ProcInfo.cwd(pid: shellPid),
                                  claudeSessionID: claude?.id, claudeBusy: claude?.busy)
        foreground = info
        if isShell { programEnded() }
        apply(info)
    }

    /// A cloud machine's answer to `inspect`.
    private func received(_ info: ForegroundInfo) {
        guard isCloud else { return }
        foreground = info
        if info.isShell { programEnded() }
        apply(info)
    }

    private func apply(_ info: ForegroundInfo) {
        let shellPid = view.link.shellPid
        let fg = info.isShell ? shellPid : info.pid
        foregroundPid = fg
        let name = info.name.isEmpty ? nil : info.name
        updateAgent(info.isShell ? nil : AgentCatalog.agent(argv: info.argv), pid: fg)
        updateCommandRunning(!info.isShell && agentName == nil)
        updatePrompt()
        let claudeID = agentName == "claude" ? info.claudeSessionID : nil
        if let claudeID {
            claudeSessionID = claudeID
            TeamsClaims.shared.record(.claude, claudeID, since: agentRunningSince ?? Date())
            recordLogin(.claude, pid: fg, sessionID: claudeID)
        } else if agentName == "codex", !isCloud {
            recordCodexLogin(pid: fg)
        }
        claudeBusy = claudeID != nil ? info.claudeBusy : nil
        updateBusy()
        let dir = info.cwd ?? cwd
        guard name != foregroundName || dir != cwd else { return }
        // Back at the prompt: forget the agent's title so a stale spinner or topic doesn't stick.
        if info.isShell, foregroundName != nil, foregroundName != shellName {
            rawTitle = ""
            parsedTitle = ParsedTitle(topic: "", activity: .unknown)
            signals.titleActivity = .unknown
            signals.titleReportsWaiting = false
        }
        foregroundName = name
        cwd = dir
        onChange?()
    }

    /// Joins this run's launch record (which login the wrapper started it on) with the session it
    /// turned out to be, once per process and session, for Teams usage by login.
    private func recordLogin(_ provider: AccountProvider, pid: pid_t, sessionID: String) {
        guard !isCloud else { return }
        let key = "\(pid)|\(sessionID)"
        guard loginRecorded != key else { return }
        loginRecorded = key
        if let launch = launchRecord(provider) { TeamsLoginSpans.shared.record(provider, sessionID: sessionID, launch: launch) }
    }

    /// Codex names its conversation only through the rollout file it holds open; look every 5 s
    /// until it has one, then every 10 s (it may start a new one with /new).
    private func recordCodexLogin(pid: pid_t) {
        let now = Date()
        let interval: TimeInterval = loginRecorded?.hasPrefix("\(pid)|") == true ? 10 : 5
        if let last = codexRolloutCheckedAt, now.timeIntervalSince(last) < interval { return }
        codexRolloutCheckedAt = now
        let rollout = codexRollout
        // Twice in a row, so one look that fails doesn't blank the tab: /new has let go of the old
        // conversation, and the next has no file until its first message.
        codexRolloutMisses = rollout == nil ? codexRolloutMisses + 1 : 0
        if let old = codexRolloutPath, rollout.map({ $0 != old }) ?? (codexRolloutMisses > 1) {
            codexRolloutPath = nil
            codexTurn = nil
            transcriptTitle = nil
            agentUsage = nil
            agentDiff = nil
            onChange?()
        }
        guard let rollout else { return }
        codexRolloutPath = rollout
        recordLogin(.codex, pid: pid, sessionID: ((rollout as NSString).lastPathComponent as NSString).deletingPathExtension)
    }

    private var codexRolloutMisses = 0

    private func updateCommandRunning(_ running: Bool) {
        guard running != signals.commandRunning else { return }
        signals.commandRunning = running
        tick(now: Date())
    }

    /// Codex's own word on whether it's in a turn, from its rollout; re-read only when the file grows.
    /// Its screen redraws now and then while idle, which would otherwise look like work finishing.
    private func codexBusy() -> Bool? {
        guard let path = codexRolloutPath,
              let size = (try? FileManager.default.attributesOfItem(atPath: path))?[.size] as? UInt64 else { return nil }
        if let turn = codexTurn, turn.path == path, turn.size == size { return turn.busy }
        // A long turn's start can be further back than the part read: it's as it was.
        let busy = CodexTurn.busy(rolloutAt: path) ?? (codexTurn?.path == path ? codexTurn?.busy : nil)
        codexTurn = (path, size, busy)
        return busy
    }

    /// The agent's own busy/idle word: Claude Code's session file (it stays busy while subagents
    /// run, so one finishing doesn't look like the session finishing), else what it reports to the
    /// terminal, else Codex's rollout.
    private func updateBusy() {
        let busy = claudeBusy ?? signals.program.busy ?? (agentName == "codex" ? codexBusy() : nil)
        guard busy != signals.agentBusy else { return }
        signals.agentBusy = busy
        signals.lastBusyChange = Date()
        tick(now: Date())
    }

    /// Claude's session file's word, as of the last look.
    private var claudeBusy: Bool?

    /// A program's question about the protocol, or its report of what it's doing.
    private func reported(_ body: ArraySlice<UInt8>) {
        if ProgramStatus.isQuery(body) { return view.sendPastHold(ProgramStatus.queryReply) }
        let now = Date()
        let shown = (topic, waitingFor), first = signals.program.busy == nil
        guard signals.program.apply(body, now: now) else { return }
        // Until now its output was all there was to go by, and drawing itself isn't a turn to call done.
        if first, signals.program.busy == false { signals.lastWorking = nil }
        // A report without a title mid-turn doesn't rename the tab; one at rest does (a new conversation).
        if let title = signals.program.root?.title, !TitleParser.isUntitled(title) {
            reportedTitle = title
        } else if signals.program.busy != true {
            reportedTitle = nil
        }
        updateBusy()
        // Its question is usually drawn by now, for the notification.
        if let waiting = signals.program.waiting(now: now), waiting.message == nil { updatePrompt() }
        tick(now: now)
        if shown != (topic, waitingFor) { onChange?() }
    }

    /// The shell has the terminal back, so nothing that reported is running.
    private func programEnded() {
        guard !signals.program.records.isEmpty || reportedTitle != nil else { return }
        signals.program.programEnded()
        reportedTitle = nil
        onChange?()
    }

    /// What its agent says it needs from you ("Do you prefer tea or coffee?"), or, from one that
    /// doesn't say (Codex), what its screen asks.
    var waitingFor: String? {
        guard status == .waiting else { return nil }
        let said = signals.program.waiting(now: Date())?.message
        // OpenCode only says "Permission needs input".
        return agentName == "opencode" ? askedOnScreen ?? said : said ?? askedOnScreen
    }

    private var askedOnScreen: String?

    /// Its agent is waiting for you to pick an answer, right now.
    var isAsking: Bool {
        // omp's list of answers has no numbers to go by, but it reports every question.
        if agentName == "omp", signals.program.waiting(now: Date()) != nil { return true }
        return agentName != nil && PermissionPrompt.isVisible(screenText().components(separatedBy: "\n"))
    }

    /// An agent waiting on a permission prompt is "needs you", even in the tab you're looking at.
    private func updatePrompt() {
        // Reading the whole screen costs too much to do every second for a tab that hasn't changed.
        guard screenChanged || agentName == nil else { return }
        screenChanged = false
        let lines = agentName == nil ? [] : screenText().components(separatedBy: "\n")
        let visible = PermissionPrompt.isVisible(lines), shown = waitingFor
        askedOnScreen = visible ? PermissionPrompt.summary(lines) : nil
        if visible != signals.promptVisible {
            signals.promptVisible = visible
            tick(now: Date())
        }
        if shown != waitingFor { onChange?() }
    }

    private func updateAgent(_ agent: String?, pid: pid_t) {
        // The same agent quit and started again between two looks is a new run.
        guard agent != agentName || agent != nil && pid != agentPid else { return }
        signals.agentStarted = agent == nil || StatusRules.startsWithPrompt(foreground?.argv ?? []) ? nil : Date()
        // What it printed before agterm saw it start was its first screen, not work that has ended.
        if agent != nil { signals.lastWorking = nil }
        if agent == nil { signals.agentEnded = Date() }
        agentName = agent
        agentPid = pid
        screenChanged = true
        if let agent { Analytics.record(.agentStarted(agent)) }
        agentStartedAt = agent == nil ? nil : Date()
        claudeSessionID = nil
        codexRolloutCheckedAt = nil
        codexRolloutPath = nil
        codexRolloutMisses = 0
        codexTurn = nil
        (transcriptTitle, transcriptTitleIsName) = (nil, false)
        agentRecordID = nil
        agentRecordFile = nil
        piRecord = nil
        ompSession = nil
        agentBaseline = nil
        agentBaselineRequested = false
        agentDiff = nil
        agentUsage = nil
        onChange?()
    }

    private var agentPid: pid_t = 0
    /// The conversation `AgentRecords` found this tab in, so no other tab takes it.
    private(set) var agentRecordID: String?
    /// The file that conversation is in, for the Chat view.
    private(set) var agentRecordFile: URL?

    /// Written atomically by the Pi extension, including after /new and /resume.
    private struct PiRecord: Decodable {
        let pid: pid_t
        let file: String?
        let model: String?
        let used: Int?
        let window: Int?
    }
    private var piRecord: PiRecord?
    private func currentPiRecord() -> PiRecord? {
        guard let data = try? Data(contentsOf: AgentIntegration.piRecord(tabID)),
              let record = try? JSONDecoder().decode(PiRecord.self, from: data), record.pid == agentPid else { return nil }
        return record
    }

    /// The session file omp has open, which exists from its first message on.
    private var ompSession: String?
    private func currentOmpSession() -> String? {
        guard let since = agentRunningSince, let pid = foregroundJob, let tty = ProcInfo.terminal(pid: pid) else { return nil }
        let folder = OmpSessions.agentDir(home: URL(fileURLWithPath: NSHomeDirectory()), argv: foreground?.argv ?? [])
        return OmpSessions.current(agentDir: folder, tty: tty, since: since)
    }

    var piSessionFile: String? { piRecord?.file ?? ompSession }
    var piModel: String? { piRecord?.model }
    var piContext: ContextUse? {
        guard let used = piRecord?.used, let window = piRecord?.window, window > 0 else { return nil }
        return ContextUse(used: used, window: window)
    }

    /// What to look for in the records of an agent that doesn't say which conversation it's in.
    func agentRecordTarget(taken: Set<String>) -> AgentConversation.Target? {
        guard !isCloud, let agentName, AgentRecords.agents.contains(agentName), let since = agentRunningSince else { return nil }
        var target = AgentConversation.Target(agent: agentName, cwd: cwd, since: since, argv: foreground?.argv ?? [], title: parsedTitle.topic, taken: taken)
        if agentName == "pi", let record = currentPiRecord() {
            if record.file != piSessionFile {
                agentRecordID = nil
                agentUsage = nil
                agentDiff = nil
            }
            piRecord = record
            guard record.file != nil else { return nil }
            target.piSessionFile = record.file
        }
        if agentName == "omp" {
            let file = currentOmpSession()
            if file != ompSession {
                (agentRecordID, agentUsage, agentDiff, ompSession) = (nil, nil, nil, file)
                updateTranscriptTitle(nil)
            }
            guard let file else { return nil }
            target.piSessionFile = file
        }
        return target
    }

    /// Return presses in this tab, with the agent's own start: after a relaunch there may be no others.
    func agentReturns(since: Date) -> [Date] { ([since] + view.returns).sorted() }

    func updateAgentRecord(_ read: (id: String, file: URL?, usage: AgentUsage?)?) {
        guard let read else { return }
        agentRecordID = read.id
        agentRecordFile = read.file
        if let usage = read.usage { updateAgentUsage(usage) }
        if needsTranscriptTitle { updateTranscriptTitle(read.usage?.transcriptTitle) }
    }

    var needsTranscriptTitle: Bool {
        switch agentName {
        case "claude": ClaudeSessionTitle.isGeneric(parsedTitle.topic)
        case "codex": CodexSessionTitle.isGeneric(parsedTitle.topic, cwd: cwd)
        case "agy": parsedTitle.topic.isEmpty
        case "pi", "omp": PiTitle.topic(parsedTitle.topic, cwd: cwd).isEmpty
        default: false
        }
    }

    func updateTranscriptTitle(_ title: String?, isName: Bool = false) {
        guard title != transcriptTitle || isName != transcriptTitleIsName else { return }
        (transcriptTitle, transcriptTitleIsName) = (title, isName)
        onChange?()
    }

    func updateAgentDiff(_ diff: (added: Int, removed: Int)?) {
        guard diff?.added != agentDiff?.added || diff?.removed != agentDiff?.removed else { return }
        agentDiff = diff
        onChange?()
    }

    /// Claude Code, Codex and Grok: lines changed, plus the model and spend, from the transcript.
    func updateAgentUsage(_ usage: AgentUsage) {
        let sameLines = !usage.countsLines || (agentDiff?.added == usage.added && agentDiff?.removed == usage.removed)
        guard usage != agentUsage || !sameLines else { return }
        agentUsage = usage
        if usage.countsLines { agentDiff = (usage.added, usage.removed) }
        onChange?()
    }

    func updateGit(_ summary: GitSummary?) {
        guard summary != git else { return }
        git = summary
        onChange?()
    }

    /// The program in the foreground, if it isn't the shell: its process group here, or on the cloud machine.
    var foregroundJob: pid_t? {
        guard !signals.exited, let foreground, !foreground.isShell else { return nil }
        return foreground.pid
    }

    /// When the agent's process started, so a tab reattached after a relaunch still counts from
    /// then. A cloud tab's pid is on the cloud machine, so it counts from when agterm saw the agent.
    var agentRunningSince: Date? {
        guard agentName != nil else { return nil }
        guard !isCloud, let pid = foregroundJob else { return agentStartedAt }
        if agentProcessStart?.pid != pid { agentProcessStart = ProcInfo.startTime(pid: pid).map { (pid, $0) } }
        return agentProcessStart?.started ?? agentStartedAt
    }
    private var agentProcessStart: (pid: pid_t, started: Date)?

    /// The process group in the foreground, if it isn't the shell (an agent, say).
    var foregroundGroup: pid_t? {
        guard !signals.exited, let group = ProcInfo.foregroundPid(ptyFd: view.link.ptyFd),
              group != view.link.shellPid else { return nil }
        return group
    }

    /// Signals the job in the foreground (an agent), leaving the shell running.
    func signalForeground(_ signal: Int32) {
        if isCloud { return (view.link as? HelperLink)?.signalForeground(signal) ?? () }
        let shell = view.link.shellPid
        guard let group = ProcInfo.foregroundPid(ptyFd: view.link.ptyFd), group != shell, group > 0 else { return }
        killpg(group, signal)
    }

    /// Ends the shell the way Terminal.app does: SIGHUP to the shell and to the foreground job
    /// (so an agent running in the tab exits too), SIGKILL if the shell is still there after 2 s.
    func terminate() {
        guard !signals.exited else { return }
        view.link.end()
    }

    /// The shell lives in the helper, so quitting agterm leaves it running.
    var isKeptByHelper: Bool { view.link.sessionID != nil }

    /// Leaves the shell running in the helper for the next launch (a local shell ends).
    func detach() {
        view.link.detach()
    }

    /// Tells the shell the screen's size, e.g. once a reattached tab is laid out, so a full-screen
    /// program redraws to fit.
    func pushSize() {
        view.link.resize(view.windowSize())
    }

    // MARK: AgentTerminalViewDelegate

    func sizeChanged(source: AgentTerminalView, newCols: Int, newRows: Int) {
        signals.lastResize = Date()
        screenChanged = true
    }

    func setTerminalTitle(source: AgentTerminalView, title: String) {
        guard TitleParser.isNews(title, previous: rawTitle) else { return }
        rawTitle = title
        signals.lastTitleChange = Date()
        let shown = topic
        parsedTitle = TitleParser.parse(title)
        signals.titleActivity = parsedTitle.activity
        signals.titleReportsWaiting = TitleParser.reportsWaiting(title)
        tick(now: Date())
        // Spinners animate about ten times a second, and every change redraws the tab list.
        if topic != shown { onChange?() }
    }

    func hostCurrentDirectoryUpdate(source: TerminalView, directory: String?) {
        guard let directory, let url = URL(string: directory), url.isFileURL else { return }
        cwd = url.path
        onChange?()
    }

    func processTerminated(source: TerminalView, exitCode: Int32?) {
        signals.exited = true
        tick(now: Date())
        onChange?()
        if exitCode == 0 { onCleanExit?() }
    }
}
