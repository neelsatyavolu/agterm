import Foundation

/// The agent sessions that started in agterm, the only ones agterm may report to agterm Teams.
/// Claude Code, Grok and Antigravity conversation ids are recorded as tabs see them; Codex sessions
/// carry `originator: agterm` in their own header, set by the codex wrapper.
final class TeamsClaims {
    enum Agent: String { case claude, grok, agy }

    static let shared = TeamsClaims()

    private var claims: [String: [String: Date]] = [:]
    private let url = AgentIntegration.supportDir.appendingPathComponent("teams-claims.json")

    private init() {
        guard let data = try? Data(contentsOf: url),
              let saved = try? JSONDecoder().decode([String: [String: Date]].self, from: data) else { return }
        claims = saved
    }

    /// `since`: when the agent started in the tab. Grok and Antigravity usage from before it isn't
    /// reported: it's from a resumed conversation that started elsewhere.
    func record(_ agent: Agent, _ sessionID: String, since: Date = Date()) {
        guard claims[agent.rawValue]?[sessionID] == nil else { return }
        claims[agent.rawValue, default: [:]][sessionID] = since
        save()
    }

    /// Each agent's sessions and when they were claimed.
    var sessions: [Agent: [String: Date]] {
        Dictionary(uniqueKeysWithValues: [Agent.claude, .grok, .agy].map { ($0, claims[$0.rawValue] ?? [:]) })
    }

    private func save() {
        do {
            try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try JSONEncoder().encode(claims).write(to: url, options: .atomic)
        } catch {
            NSLog("agterm: couldn't save Teams session claims: %@", error.localizedDescription)
        }
    }
}
