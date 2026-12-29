import Foundation

public enum TabStatus: Equatable, Sendable {
    case idle
    case working
    /// Finished working while you were in another tab.
    case done
    /// Rang the bell while you were in another tab; usually a permission prompt.
    case waiting
    case exited

    public var label: String {
        switch self {
        case .idle: "idle"
        case .working: "working"
        case .done: "done"
        case .waiting: "needs you"
        case .exited: "exited"
        }
    }
}

/// Raw observations about one tab. Dates are wall-clock times of the last event.
public struct StatusSignals: Equatable, Sendable {
    public var titleActivity: TitleActivity = .unknown
    /// The title says when the agent needs you (`TitleParser.reportsWaiting`), so a bell doesn't.
    public var titleReportsWaiting = false
    public var lastOutput: Date?
    public var lastInput: Date?
    /// Shells and TUIs redraw when the window resizes; that output isn't work.
    public var lastResize: Date?
    public var lastBell: Date?
    /// When the title last changed. Spinners animate (Claude Code's ◐/◑ about once a second),
    /// so a spinner glyph that stopped changing is stale, not work.
    public var lastTitleChange: Date?
    /// When the tab's agent was first seen running.
    public var agentStarted: Date?
    /// When the tab's agent was last seen to have quit.
    public var agentEnded: Date?
    /// Last Esc or Ctrl-C sent to the tab (by you or from the phone).
    public var lastInterrupt: Date?
    /// Last time the tab was judged to be working.
    public var lastWorking: Date?
    /// Last time the tab was on screen.
    public var lastSeen: Date?
    public var focused = false
    /// A plain command (not an agent) still holds the terminal. Its quiet spells, like `brew
    /// upgrade` between casks, aren't it finishing; that's when the shell gets the prompt back.
    public var commandRunning = false
    public var exited = false
    /// An agent's permission prompt or other choice is on screen (see `PermissionPrompt`).
    public var promptVisible = false
    /// The agent's own report of whether it's in a turn (Claude Code's session file), when it has one.
    public var agentBusy: Bool?
    public var lastBusyChange: Date?
    /// What the program says it's doing (OSC 7501), when it does.
    public var program = ProgramStatus()

    public init() {}

    /// It's in a turn, or something it started in the background still runs: a shell Claude Code
    /// left going isn't the tab working, but it would die with the agent.
    public var hasWorkRunning: Bool { agentBusy == true || program.busy == true }

    /// Its agent can't go on until you answer: it says so, or its question is on screen.
    public func needsAnswer(now: Date) -> Bool {
        promptVisible || titleActivity == .waiting || program.waiting(now: now) != nil
    }
}

public enum StatusRules {
    /// Output this recent counts as activity for programs with no title marker.
    public static let outputWindow: TimeInterval = 1.5
    /// Output this soon after a keystroke or resize is treated as echo, not work.
    public static let echoWindow: TimeInterval = 0.5
    /// Output until this long after an agent started is its first screen, not work, unless you've typed to it.
    public static let startWindow: TimeInterval = 8.0
    /// Output until this long after an agent quit is its goodbye and the shell's prompt, not work.
    public static let endWindow: TimeInterval = 1.0
    /// A bell this close to the last working tick still counts as the latest event.
    public static let bellGrace: TimeInterval = 1.0
    /// A spinner title that hasn't changed for this long no longer counts as working.
    public static let spinnerWindow: TimeInterval = 3.0
    /// Esc usually ends the turn, so a tab stops showing as working at once; an agent that reports
    /// its state and still says it's working after this long is.
    public static let interruptWindow: TimeInterval = 3.0

    /// A bare Esc or a Ctrl-C: what stops an agent's turn.
    public static func isInterrupt(_ bytes: [UInt8]) -> Bool {
        bytes == [0x1b] || bytes.contains(0x03)
    }

    public static func status(_ s: StatusSignals, now: Date) -> TabStatus {
        if s.exited { return .exited }
        // Shown even on the tab you're looking at: the agent is stopped until you answer.
        if s.needsAnswer(now: now) { return .waiting }
        if isWorking(s, now: now) { return .working }
        let workSinceBell = s.lastWorking.map { $0.addingTimeInterval(-bellGrace) }
        // A program that reports its state says when it needs you; its bell means something else.
        if !s.focused, !s.titleReportsWaiting, s.program.busy == nil, isAfterSeen(s.lastBell, s), isAfter(s.lastBell, workSinceBell) { return .waiting }
        // Work you stopped yourself isn't "finished while you were away".
        let stoppedByYou = s.lastInterrupt.map { interrupt in s.lastWorking.map { interrupt >= $0.addingTimeInterval(-bellGrace) } ?? true } ?? false
        if !s.focused, !stoppedByYou, !s.commandRunning || s.program.busy != nil, isAfterSeen(s.lastWorking, s) { return .done }
        return .idle
    }

    /// Whether the agent was started with something to do, as in `opencode --prompt "Fix the login"`:
    /// its first screen is work then.
    public static func startsWithPrompt(_ argv: [String]) -> Bool {
        argv.dropFirst().contains { arg in
            ["-i", "--prompt", "--prompt-interactive"].contains(arg) || arg.hasPrefix("--prompt=")
                // Words, not a path, an option or JSON.
                || arg.contains(where: \.isWhitespace) && arg.first!.isLetter && arg.dropFirst().first != ":"
        }
    }

    /// Whether these bytes are only the terminal answering a program's questions (cursor position, colors,
    /// features) or telling it about focus. They travel the way keystrokes do, but nobody typed them.
    public static func isReply(_ bytes: [UInt8]) -> Bool {
        var rest = bytes[...]
        guard !rest.isEmpty else { return false }
        while !rest.isEmpty {
            guard rest.count > 2, rest.removeFirst() == 0x1B else { return false }
            switch rest.removeFirst() {
            case UInt8(ascii: "["):
                let parameters = rest.prefix { (0x20...0x3F).contains($0) }
                rest = rest.dropFirst(parameters.count)
                guard let final = rest.popFirst() else { return false }
                // A key in the kitty protocol ends in "u" too; the answer about it starts with "?".
                let isKey = final == UInt8(ascii: "u") && parameters.first != UInt8(ascii: "?")
                guard "cnRytuIO".utf8.contains(final), !isKey else { return false }
            case UInt8(ascii: "]"), UInt8(ascii: "P"), UInt8(ascii: "_"):
                guard let end = rest.firstIndex(where: { $0 == 0x07 || $0 == 0x1B }) else { return false }
                rest = rest[end...].dropFirst(rest[end] == 0x07 ? 1 : 2)
            default: return false
            }
        }
        return true
    }

    public static func isWorking(_ s: StatusSignals, now: Date) -> Bool {
        if s.needsAnswer(now: now) { return false }
        if let busy = s.agentBusy {
            // The agent's own word beats the title, which pauses between subagents.
            guard busy else { return false }
            // After Esc/Ctrl-C, wait for a sign of a new turn: the flag flipping or the title moving again.
            let lastSign = max(s.lastBusyChange ?? .distantPast, s.lastTitleChange ?? .distantPast)
            if let interrupt = s.lastInterrupt, interrupt >= lastSign {
                return s.program.busy == true && now.timeIntervalSince(interrupt) >= interruptWindow
            }
            return true
        }
        switch s.titleActivity {
        case .working:
            // An interrupt ends the turn until the spinner moves again.
            if let interrupt = s.lastInterrupt, interrupt >= (s.lastTitleChange ?? .distantPast) { return false }
            guard let changed = s.lastTitleChange else { return true }
            return now.timeIntervalSince(changed) < spinnerWindow
        case .idle, .waiting: return false
        case .unknown:
            guard let out = s.lastOutput, now.timeIntervalSince(out) < outputWindow else { return false }
            if let interrupt = s.lastInterrupt, interrupt >= out.addingTimeInterval(-echoWindow) { return false }
            if let ended = s.agentEnded, out <= ended.addingTimeInterval(endWindow), (s.lastInput ?? .distantPast) <= ended { return false }
            // No keystroke yet means this is shell startup noise, not work you asked for.
            guard let input = s.lastInput else { return false }
            if let started = s.agentStarted, input <= started, out <= started.addingTimeInterval(startWindow) { return false }
            if let resize = s.lastResize, (0...echoWindow).contains(out.timeIntervalSince(resize)) { return false }
            return out.timeIntervalSince(input) > echoWindow
        }
    }

    /// True when `date` is set and later than `other` (or `other` is unset).
    private static func isAfter(_ date: Date?, _ other: Date?) -> Bool {
        guard let date else { return false }
        guard let other else { return true }
        return date > other
    }

    private static func isAfterSeen(_ date: Date?, _ s: StatusSignals) -> Bool {
        guard let date else { return false }
        guard let seen = s.lastSeen else { return true }
        return date > seen
    }
}
