import AgTermCore
import SwiftTerm

extension InputBox {
    /// The live screen's rows, wherever you've scrolled to.
    public static func rows(_ terminal: Terminal, agent: String?) -> [Row] {
        let top = terminal.buffer.screenTop
        // Antigravity's placeholder is grey, not dim like the others'.
        let greyIsPlaceholder = agent == "agy"
        return (top..<top + terminal.rows).map { row in
            guard let line = terminal.getScrollInvariantLine(row: row) else { return .init(text: [], dim: []) }
            let cells = (0..<min(terminal.cols, line.count)).map { line[$0] }
            return .init(text: cells.map { terminal.getCharacter(for: $0) }, dim: cells.map {
                $0.attribute.style.contains(.dim) || greyIsPlaceholder && $0.attribute.fg == .ansi256(code: 8)
            })
        }
    }

    public static func read(_ terminal: Terminal, agent: String?) -> InputBox {
        let cursor = terminal.getCursorLocation()
        return read(rows(terminal, agent: agent), x: cursor.x, y: cursor.y, agent: agent)
    }
}
