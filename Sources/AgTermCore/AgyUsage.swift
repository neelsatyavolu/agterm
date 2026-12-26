import Foundation

/// An Antigravity conversation's model, tokens, cost and lines changed, from its database: one
/// `gen_metadata` row per model call and the `steps` that edited files. Field numbers were read
/// off real conversations (agy 1.5 and 1.6): in field 1, 19 is the model and 4 its token counts
/// (2 input, 3 output with thinking, 5 cache reads).
public struct AgyUsage: Equatable, Sendable {
    public struct Generation: Equatable, Sendable {
        public let model: String
        public let input: Int
        public let output: Int
        public let cacheRead: Int
        /// The steps this call made: its reply, then the tools it ran.
        let steps: [Int]

        /// Nil while the call has no counts yet.
        public init?(_ data: Data) {
            let row = ProtoFields(data)
            guard let call = row.message(1), let counts = call.message(4) else { return nil }
            model = call.string(19) ?? ""
            input = max(counts.int(2) ?? 0, 0)
            output = max(counts.int(3) ?? 0, 0)
            cacheRead = max(counts.int(5) ?? 0, 0)
            steps = row.ints(2)
        }
    }

    /// By row, so one read again while it's still being written replaces itself.
    private(set) var generations: [Int: Generation] = [:]
    /// By step, for Teams (`events`).
    private(set) var facts: [Int: StepFact] = [:]
    private var edits: [Int: Lines] = [:]
    private struct Lines: Equatable, Sendable { var added: Int; var removed: Int }

    /// Your first message, for the tab's title until Antigravity names the conversation.
    public private(set) var firstPrompt: String?

    /// Calls seen without counts, among the last few: they can finish after a later one.
    private var uncounted: Set<Int> = []
    private static let lookBack = 8

    /// Where to read each table from next: the last call can still change, and so can any call
    /// without counts, and any step from the first unsettled one on.
    public var nextGeneration: Int { min(uncounted.min() ?? lastGeneration, lastGeneration) }
    private var lastGeneration = 0
    public private(set) var nextStep = 0

    public init() {}

    public mutating func add(generation index: Int, _ data: Data) {
        generations[index] = Generation(data)
        lastGeneration = max(lastGeneration, index)
        if generations[index] == nil { uncounted.insert(index) } else { uncounted.remove(index) }
        // One that failed never gets counts; it mustn't have the rest read again forever.
        uncounted = uncounted.filter { $0 > lastGeneration - Self.lookBack }
    }

    public mutating func add(steps: [AgyStep]) {
        for step in steps {
            let entries = AgyTimeline.entries([step])
            facts[step.index] = StepFact(step, entries: entries)
            if firstPrompt == nil { firstPrompt = entries.first { $0.kind == "user" }?.text.flatMap(ConversationParser.promptTitle) }
            let done = entries.filter { $0.kind == "tool" && $0.status == "ok" }
            let lines = Lines(added: done.reduce(0) { $0 + ($1.additions ?? 0) }, removed: done.reduce(0) { $0 + ($1.deletions ?? 0) })
            edits[step.index] = lines == Lines(added: 0, removed: 0) ? nil : lines
        }
        if let next = steps.first(where: { !$0.isSettled })?.index ?? steps.last.map({ $0.index + 1 }) { nextStep = next }
    }

    public var added: Int { edits.values.reduce(0) { $0 + $1.added } }
    public var removed: Int { edits.values.reduce(0) { $0 + $1.removed } }
    public var tokens: Int { generations.values.reduce(0) { $0 + $1.input + $1.output } }
    public var model: String? { generations.filter { !$0.value.model.isEmpty }.max { $0.key < $1.key }?.value.model }

    public func cost(_ prices: PriceCatalog) -> (usd: Double, incomplete: Bool) {
        generations.values.reduce((0, false)) { total, call in
            switch prices.cost(model: call.model, TokenCostSpec(pureInput: call.input, pureOutput: call.output, cacheRead: call.cacheRead)) {
            case .success(let usd): (total.0 + usd, total.1)
            case .failure: (total.0, true)
            }
        }
    }
}
