/// The prices a transcript's events were costed with, so one already read is read again when a
/// new price list changes them (a model that had no price yet, most often).
public struct PricedModels: Equatable, Sendable {
    private var signatures: [String: String] = [:]

    public init() {}

    public init(_ events: [UsageEvent], prices: PriceCatalog) {
        for model in Set(events.map(\.model)) { signatures[model] = prices.signature(model: model) ?? "" }
    }

    /// A model whose price is gone (its list expired offline) keeps what it was costed with.
    public func isOutdated(by prices: PriceCatalog) -> Bool {
        signatures.contains { model, before in prices.signature(model: model).map { $0 != before } ?? false }
    }
}
