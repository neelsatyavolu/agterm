import Foundation

/// Which conversation Oh My Pi (omp, a fork of Pi) has open. It notes it for each terminal in
/// `<agent folder>/terminal-sessions/<tty>`, when it starts and on `/new` and `/resume`: the folder on
/// the first line, the session file on the second. Read off omp 19.8.
public enum OmpSessions {
    /// Where this run keeps its sessions. A named profile has a folder of its own.
    public static func agentDir(home: URL, argv: [String], env: [String: String] = ProcessInfo.processInfo.environment) -> URL {
        let given = argv.last { $0.hasPrefix("--profile=") }.map { String($0.dropFirst("--profile=".count)) }
        if let profile = PiSessions.value("--profile", in: argv) ?? given, !profile.isEmpty, profile != "default" {
            return home.appendingPathComponent(".omp/profiles/\(profile)/agent")
        }
        if let dir = env["PI_CODING_AGENT_DIR"], !dir.isEmpty { return URL(fileURLWithPath: (dir as NSString).expandingTildeInPath) }
        return home.appendingPathComponent(".omp/agent")
    }

    /// The session file of the omp that started at `since` on `tty` ("ttys004"). It doesn't exist until
    /// the first message. Terminals get reused, so an older run's note doesn't count.
    public static func current(agentDir: URL, tty: String, since: Date) -> String? {
        let note = agentDir.appendingPathComponent("terminal-sessions/\(tty)")
        guard let changed = TranscriptFile.attributes(note.path)?[.modificationDate] as? Date, changed >= since.addingTimeInterval(-2),
              let text = try? String(contentsOf: note, encoding: .utf8) else { return nil }
        let lines = text.split(separator: "\n", omittingEmptySubsequences: false)
        guard lines.count > 1, lines[1].hasPrefix("/"), lines[1].hasSuffix(".jsonl") else { return nil }
        return String(lines[1])
    }
}

/// Pi and omp title a terminal `π - Fix login - folder` and `π: Fix login`, or with just the folder
/// until the conversation has a name. Tabs show the folder on its own line.
public enum PiTitle {
    /// What the title says about the conversation, "" when that's nothing.
    public static func topic(_ parsed: String, cwd: String) -> String {
        let folder = (cwd as NSString).lastPathComponent
        if parsed == folder { return "" }
        let suffix = " - " + folder
        return withoutLabel(parsed.hasSuffix(suffix) ? String(parsed.dropLast(suffix.count)) : parsed)
    }

    /// omp's own titles start with an emoji and a label: "🌐 AGENT: Make the release".
    public static func withoutLabel(_ title: String) -> String {
        guard let space = title.firstIndex(of: " "), let colon = title.range(of: ": "), space < colon.lowerBound else { return title }
        let label = title[title.index(after: space)..<colon.lowerBound]
        let rest = title[colon.upperBound...].trimmingCharacters(in: .whitespaces)
        let isEmoji = title[..<space].allSatisfy { !$0.isASCII && !$0.isLetter && !$0.isNumber }
        guard isEmoji, label.contains(where: \.isLetter), label == label.uppercased(), !rest.isEmpty else { return title }
        return rest
    }
}
