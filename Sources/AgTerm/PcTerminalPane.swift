import AgTermCore
import AppKit

/// SwiftTerm reflows its grid whenever its frame changes. Fit a PC's grid by scaling its
/// parent instead, so moving a divider here doesn't rewrap output or resize the PC.
final class PcTerminalPane: NSView {
    private let view: AgentTerminalView
    private(set) var grid: WindowSize?

    init(_ view: AgentTerminalView) {
        self.view = view
        super.init(frame: .zero)
        addSubview(view)
        view.allowMouseReporting = false
        guard let link = view.link as? HelperLink else { return }
        link.onPeerSize = { [weak self] size in
            guard let self else { return }
            self.view.allowMouseReporting = false
            self.grid = size
            self.fit()
        }
        link.takeSize = { [weak self] in
            guard let self else { return nil }
            self.grid = nil
            self.fit()
            self.view.allowMouseReporting = true
            return self.view.windowSize()
        }
    }

    required init?(coder: NSCoder) { fatalError() }

    /// The PC's grid can be narrower or shorter than this window. The window leaves this area to the
    /// terminal, so a see-through one would show the desktop beside it.
    override func draw(_ dirtyRect: NSRect) {
        let around = NSBezierPath(rect: bounds)
        around.appendRect(view.frame)
        around.windingRule = .evenOdd
        Theme.bg.setFill()
        around.fill()
    }

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        fit()
    }

    func fit() {
        guard frame.width > 0, frame.height > 0 else { return }
        needsDisplay = true
        guard let grid, grid.cols >= 2, grid.rows > 0, Int(grid.cols) * Int(grid.rows) <= 1_000_000 else {
            bounds.size = frame.size
            view.frame = bounds
            return
        }
        let terminal = view.getTerminal()
        if terminal.cols != Int(grid.cols) || terminal.rows != Int(grid.rows) {
            view.selectNone()
            terminal.resize(cols: Int(grid.cols), rows: Int(grid.rows))
        }
        let size = view.getOptimalFrameSize().size
        let factor = max(1, size.width / frame.width, size.height / frame.height)
        bounds.size = NSSize(width: frame.width * factor, height: frame.height * factor)
        view.frame = NSRect(x: 0, y: bounds.height - size.height, width: size.width, height: size.height)
        view.needsDisplay = true
    }
}
