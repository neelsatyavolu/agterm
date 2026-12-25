#if DEBUG
import AgTermCore
import Foundation

/// `AGTERM_RECORDS_CHECK=<list>` separated by commas: reads this Mac's own agent records the way a
/// tab does and prints the figures, to compare with the agent's. `opencode:/some/folder` (or `kilo`,
/// `pi`, `gemini`, `kimi`, `droid`) reads the newest conversation there, `claude:<session ID>` one of
/// Claude Code's.
extension SelfTest {
    static func recordsCheck(_ list: String) {
        setbuf(stdout, nil)
        let transcripts = TranscriptDiff()
        let wanted = list.split(separator: ",").map { $0.split(separator: ":", maxSplits: 1).map(String.init) }.filter { $0.count == 2 }
        var left = wanted.count
        func show(_ name: [String], _ usage: AgentUsage?) {
            let figures = usage.map { "\($0.model ?? "-") \($0.tokens) tokens $\($0.costUSD)\($0.costIncomplete ? "+" : "") +\($0.added) -\($0.removed)" }
            print("records:", name[0], name[1], figures ?? "nothing")
            left -= 1
            if left == 0 { exit(0) }
        }
        for name in wanted {
            if name[0] == "claude" {
                transcripts.claude(sessionID: name[1]) { show(name, $0) }
            } else {
                transcripts.other(tabID: name.joined(), .init(agent: name[0], cwd: name[1], since: .distantPast)) { show(name, $0?.usage) }
            }
        }
    }
}
#endif
