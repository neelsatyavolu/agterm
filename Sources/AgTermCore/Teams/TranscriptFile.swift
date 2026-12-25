import Foundation

/// Reads what an agent appended to its transcript since the last read, a few MB at a time, so a
/// long transcript is never held in memory whole and a growing one is never read from the start.
public enum TranscriptFile {
    /// The file's attributes, or those of the file it links to. `attributesOfItem` describes a link
    /// itself, and a forked Claude session's subagent transcripts are links to the original's.
    public static func attributes(_ path: String) -> [FileAttributeKey: Any]? {
        try? FileManager.default.attributesOfItem(atPath: URL(fileURLWithPath: path).resolvingSymlinksInPath().path)
    }

    /// Calls `line` with each complete line from `offset` on (without its newline or a trailing
    /// `\r`) and returns the offset just past the last one. A trailing partial line is left for
    /// the next read. Nil when the file can't be opened or read.
    ///
    /// Embedded files (long base64 strings) arrive cut to their ends: screenshots can be most of
    /// a transcript, and nothing that reads one here wants them.
    public static func read(_ path: String, from offset: UInt64, chunkSize: Int = 4 << 20,
                            line: (String) -> Void) -> UInt64? {
        let (end, complete) = readBytes(path, from: offset, chunkSize: chunkSize) { line(text($0)) }
        return complete ? end : nil
    }

    /// `read`, with each line's bytes as they are, only valid during the call. Also returns
    /// whether it got to the end of the file.
    static func readBytes(_ path: String, from offset: UInt64, chunkSize: Int = 4 << 20,
                          line: (UnsafeRawBufferPointer) -> Void) -> (end: UInt64, complete: Bool) {
        let file = open(path, O_RDONLY | O_CLOEXEC)
        guard file >= 0 else { return (offset, false) }
        defer { close(file) }
        guard lseek(file, off_t(offset), SEEK_SET) >= 0 else { return (offset, false) }
        var position = offset
        // `buffer[..<filled]` is what's read and not used yet; `buffer[..<searched]` has no newline.
        var buffer = [UInt8](repeating: 0, count: chunkSize)
        var filled = 0, searched = 0
        while true {
            if filled == buffer.count { buffer.append(contentsOf: repeatElement(0, count: buffer.count)) }
            let count = buffer.withUnsafeMutableBytes { systemRead(file, $0.baseAddress! + filled, $0.count - filled) }
            if count < 0 {
                if errno == EINTR { continue }
                return (position, false)
            }
            guard count > 0 else { return (position, true) }
            filled += count
            // Per chunk, so what parsing leaves behind is freed as it goes.
            let used = freeingAsItGoes {
                buffer.withUnsafeBytes { eachLine(in: UnsafeRawBufferPointer(rebasing: $0[..<filled]), searched: searched, line) }
            }
            position += UInt64(used)
            buffer.withUnsafeMutableBytes { bytes in
                if used > 0, used < filled { memmove(bytes.baseAddress!, bytes.baseAddress! + used, filled - used) }
            }
            filled -= used
            searched = filled
        }
    }

    /// Calls `body` with each complete line's bytes and returns how many bytes that used. The
    /// first `searched` are known to hold no newline.
    static func eachLine(in bytes: UnsafeRawBufferPointer, searched: Int = 0, _ body: (UnsafeRawBufferPointer) -> Void) -> Int {
        guard let base = bytes.baseAddress else { return 0 }
        var start = 0, from = searched
        while from < bytes.count, let newline = memchr(base + from, 0x0A, bytes.count - from) {
            let end = UnsafeRawPointer(newline) - base
            let trimmed = end > start && bytes[end - 1] == 0x0D ? end - 1 : end
            body(UnsafeRawBufferPointer(rebasing: bytes[start..<trimmed]))
            start = end + 1
            from = start
        }
        return start
    }

    /// A base64 string longer than this is an embedded file.
    private static let embedded = 4096
    /// How much of each end is kept, so two different ones still differ.
    private static let keptEnd = 64

    /// The line as text, with embedded files cut to their ends.
    public static func text(_ line: UnsafeRawBufferPointer) -> String {
        guard line.count > embedded, let base = line.baseAddress else { return String(decoding: line, as: UTF8.self) }
        var kept: [UInt8] = []
        // `copied` is the end of what's in `kept`; `at` is just past the last quote.
        var copied = 0, at = 0
        while at < line.count, let next = memchr(base + at, 0x22, line.count - at) {
            let quote = UnsafeRawPointer(next) - base
            if quote - at > embedded, isBase64(line[at..<quote]) {
                kept.append(contentsOf: line[copied..<(at + keptEnd)])
                copied = quote - keptEnd
            }
            at = quote + 1
        }
        guard copied > 0 else { return String(decoding: line, as: UTF8.self) }
        kept.append(contentsOf: line[copied...])
        return String(decoding: kept, as: UTF8.self)
    }

    /// No byte of JSON's own punctuation is one of these, so a run between two quotes is a string.
    private static func isBase64(_ bytes: Slice<UnsafeRawBufferPointer>) -> Bool {
        base64Bytes.withUnsafeBufferPointer { table in bytes.allSatisfy { table[Int($0)] } }
    }

    private static let base64Bytes: [Bool] = (0...255).map { byte in
        let c = Character(UnicodeScalar(UInt8(byte)))
        return c.isASCII && (c.isLetter || c.isNumber || "+/=-_".contains(c))
    }
}

/// `read(2)`: inside `TranscriptFile` the name is taken.
private func systemRead(_ file: Int32, _ into: UnsafeMutableRawPointer, _ count: Int) -> Int { read(file, into, count) }

private func freeingAsItGoes<T>(_ body: () -> T) -> T {
    #if canImport(ObjectiveC)
    autoreleasepool(invoking: body)
    #else
    body()
    #endif
}
