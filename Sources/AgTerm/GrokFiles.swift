import Foundation

/// Grok's conversation folders (`~/.grok/sessions/<folder>/<id>/`), shared by every login.
enum GrokFiles {
    struct Summary {
        let cwd: String
        let model: String
        /// A conversation of yours, not a one-shot run (`grok -p`) or another conversation's subagent.
        let interactive: Bool
    }

    static func summary(_ dir: URL) -> Summary? {
        guard let data = try? Data(contentsOf: dir.appendingPathComponent("summary.json")),
              let json = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] else { return nil }
        return Summary(cwd: (json["info"] as? [String: Any])?["cwd"] as? String ?? "", model: json["current_model_id"] as? String ?? "",
                       interactive: json["session_kind"] as? String == nil)
    }

    /// Where these conversations are.
    static func folders(of ids: Set<String>) -> [String: URL] {
        let sessions = AccountStore.nativeGrokHome.appendingPathComponent("sessions")
        var found: [String: URL] = [:]
        for folder in (try? FileManager.default.contentsOfDirectory(atPath: sessions.path)) ?? [] {
            let dir = sessions.appendingPathComponent(folder, isDirectory: true)
            for id in ids where found[id] == nil {
                let conversation = dir.appendingPathComponent(id, isDirectory: true)
                if FileManager.default.fileExists(atPath: conversation.path) { found[id] = conversation }
            }
        }
        return found
    }
}
