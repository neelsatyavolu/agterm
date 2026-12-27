import Foundation

extension StringProtocol {
    /// `contains` by bytes. Swift's compares characters, which is many times slower and adds up
    /// over a transcript of hundreds of megabytes.
    func containsBytes(_ needle: StaticString) -> Bool {
        #if canImport(Darwin)
        let found = utf8.withContiguousStorageIfAvailable { text in
            text.baseAddress.map { memmem($0, text.count, needle.utf8Start, needle.utf8CodeUnitCount) != nil } ?? false
        }
        if let found { return found }
        #endif
        return contains(needle.description)
    }
}
