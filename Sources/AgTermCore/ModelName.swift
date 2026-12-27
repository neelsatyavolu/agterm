import Foundation

/// A model ID as a tab shows it: "claude-opus-4-5-20251101" reads "Opus 4.5".
public enum ModelName {
    private static let claudeFamilies = ["opus", "sonnet", "haiku", "fable"]

    /// Claude IDs become family and version, GPT IDs read "GPT-5.1 Codex Max", Grok IDs
    /// "Grok 4.7 Build Fast", Gemini IDs "Gemini 4 Neon"; anything else (o3) stays as it is, minus a trailing date. Nil for an empty ID or a placeholder like "<synthetic>".
    public static func short(_ id: String) -> String? {
        let trimmed = id.trimmingCharacters(in: .whitespaces)
        guard !trimmed.isEmpty, !trimmed.hasPrefix("<") else { return nil }
        // Bedrock and Vertex wrap the ID: "us.anthropic.claude-…-v1:0", "claude-…@20250514".
        var core = trimmed.lowercased()
        if let range = core.range(of: "claude-") { core = String(core[range.lowerBound...]) }
        core = String(core.split(separator: "@").first ?? Substring(core))
        core = String(core.split(separator: ":").first ?? Substring(core))
        let parts = core.split(separator: "-").map(String.init).filter { !isDate($0) && !($0.hasPrefix("v") && $0.dropFirst().allSatisfy(\.isNumber)) }
        if parts.first == "gpt", parts.count > 1 { return gpt(parts) }
        if parts.first == "grok", parts.count > 1 { return grok(parts) }
        if parts.first == "gemini", parts.count > 1 { return parts.map { $0.prefix(1).uppercased() + $0.dropFirst() }.joined(separator: " ") }
        guard parts.first == "claude", let family = parts.first(where: claudeFamilies.contains) else {
            return parts.isEmpty ? trimmed : parts.joined(separator: "-")
        }
        let version = parts.filter { $0.allSatisfy(\.isNumber) }.joined(separator: ".")
        let name = family.prefix(1).uppercased() + family.dropFirst()
        return version.isEmpty ? name : "\(name) \(version)"
    }

    /// "gpt-6.1-sol" reads "GPT-6.1 Sol".
    private static func gpt(_ parts: [String]) -> String {
        let suffix = parts.dropFirst(2).map { $0.prefix(1).uppercased() + $0.dropFirst() }
        return (["GPT-" + parts[1]] + suffix).joined(separator: " ")
    }

    /// "grok-4.7-build-fast" reads "Grok 4.7 Build Fast"; "grok-4-1-fast" reads "Grok 4.1 Fast",
    /// and a release tag like "0309" is dropped.
    private static func grok(_ parts: [String]) -> String {
        let rest = parts.dropFirst()
        let version = rest.prefix { $0.first?.isNumber == true && $0.count <= 2 || $0.contains(".") }
        let words = rest.dropFirst(version.count)
            .filter { !$0.allSatisfy(\.isNumber) }
            .map { $0.prefix(1).uppercased() + $0.dropFirst() }
            .joined(separator: " ")
            .replacingOccurrences(of: "Non ", with: "Non-")
        return (["Grok", version.joined(separator: ".")] + (words.isEmpty ? [] : [words])).joined(separator: " ")
    }

    private static func isDate(_ part: String) -> Bool {
        part.count == 8 && part.allSatisfy(\.isNumber)
    }
}
