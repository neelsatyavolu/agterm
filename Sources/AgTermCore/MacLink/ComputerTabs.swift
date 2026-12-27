import Foundation

/// A paired PC's tabs as its agterm describes them (`windows/src/mac_view.rs`), for showing them in
/// this window. Asked with `WireMessage.call` and answered with `reply`, both JSON.
public enum ComputerTabs {
    public struct Row: Decodable, Equatable {
        public var id: String
        public var title: String
        /// "PowerShell", "Ubuntu".
        public var shell: String
        public var cwd: String
        public var branch: String?
        public var agent: String?
        public var status: String
        public var need: String?
        public var unread: Bool?
        public var model: String?
        public var tokens: Int?
        public var costUSD: Double?
        public var costIsPartial: Bool?
        public var added: Int?
        public var removed: Int?

        enum CodingKeys: String, CodingKey {
            case id = "tab_id", title, shell, cwd, branch, agent, status, need, unread, model, tokens
            case costUSD = "cost_usd", costIsPartial = "cost_is_partial", added, removed
        }

        public var tabStatus: TabStatus {
            switch status {
            case "working": .working
            case "needs_you": .waiting
            case "done": .done
            default: .idle
            }
        }

        /// The folder's last part, on Windows or in WSL.
        public var folder: String {
            cwd.split(whereSeparator: { $0 == "/" || $0 == "\\" }).last.map(String.init) ?? shell
        }
    }

    /// Something the + menu there offers: a shell by name, or an agent by its command.
    public struct Agent: Decodable, Equatable {
        public var title: String
        public var command: String
    }

    public struct List: Decodable, Equatable {
        /// Sent back with the next question, which waits until the tabs differ from these.
        public var stamp: String
        public var tabs: [Row]
        public var shells: [String]?
        public var agents: [Agent]?
    }

    public struct Failure: Error, Equatable, CustomStringConvertible {
        public var description: String
        public init(_ description: String) { self.description = description }
    }

    public static func call(id: Int, _ method: String, _ params: [String: Any]) -> Data {
        // Only strings, numbers and booleans go in, which always encode.
        (try? JSONSerialization.data(withJSONObject: ["id": id, "method": method, "params": params])) ?? Data()
    }

    /// The result in `reply`, or the reason it was refused.
    public static func result<T: Decodable>(_ reply: Data, as type: T.Type = T.self) throws -> T {
        guard let envelope = try? JSONDecoder().decode(Envelope<T>.self, from: reply) else { throw Failure("agterm there sent something this Mac can't read") }
        if let error = envelope.error { throw Failure(error) }
        guard let result = envelope.result else { throw Failure("agterm there sent an empty answer") }
        return result
    }

    private struct Envelope<T: Decodable>: Decodable {
        var result: T?
        var error: String?
    }
}
