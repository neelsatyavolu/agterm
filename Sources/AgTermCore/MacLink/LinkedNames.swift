import Foundation

/// Pairings are kept by name, and two computers can have the same one: `linked` has the paired name
/// of each computer connected through your account, by its id. Same rules as `windows/src/teams/links.rs`.
public enum LinkedNames {
    /// Positions in `computers` of those not paired yet.
    public static func unpaired(_ computers: [(id: String, name: String)], paired: [String], linked: [String: String]) -> [Int] {
        computers.indices.filter { index in
            let computer = computers[index]
            if let name = linked[computer.id], paired.contains(name) { return false }
            guard let name = paired.first(where: { $0.caseInsensitiveCompare(computer.name) == .orderedSame }) else { return true }
            // Paired, unless that name belongs to another computer that is here too.
            return computers.contains { $0.id != computer.id && linked[$0.id] == name }
        }
    }

    /// Whether `name` is the pairing of a computer other than `id`.
    public static func isAnothers(_ name: String, id: String, linked: [String: String]) -> Bool {
        linked[id] != name && linked.values.contains(name)
    }
}
