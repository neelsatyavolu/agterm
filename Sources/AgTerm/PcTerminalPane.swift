import AgTermCore
import AppKit

/// SwiftTerm reflows its grid whenever its frame changes. Fit a PC's grid by scaling its
/// parent instead, so moving a divider here doesn't rewrap output or resize the PC.
/// Opening the tab, coming back to this window or typing gives the tab this window's size.
final class PcTerminalPane: NSView {
    private let view: AgentTerminalView
    private(set) var grid: WindowSize?
    /// The tab has this window's size, which a new connection asks for again.
    private var ownsSize = false
    private var claim: Task<Void, Never>?

    init(_ view: AgentTerminalView) {
        self.view = view
        super.init(frame: .zero)
        addSubview(view)
        view.allowMouseReporting = false
        guard let link = view.link as? HelperLink else { return }
        link.onPeerSize = { [weak self] size in
            guard let self else { return }
            self.view.allowMouseReporting = false
            if size == nil {
                if self.ownsSize { self.claimSize() }
            } else {
                self.ownsSize = false
            }
            self.grid = size
            self.fit()
        }
        link.takeSize = { [weak self] in
            guard let self else { return nil }
            self.ownsSize = true
            self.grid = nil
            self.fit()
            self.view.allowMouseReporting = true
            return self.view.windowSize()
        }
    }

    required init?(coder: NSCoder) { fatalError() }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        NotificationCenter.default.removeObserver(self, name: NSWindow.didBecomeKeyNotification, object: nil)
        guard let window else {
            claim?.cancel()
            return
        }
        NotificationCenter.default.addObserver(self, selector: #selector(claimSize), name: NSWindow.didBecomeKeyNotification, object: window)
        claimSize()
    }

    /// Waits for the first screen, which is wrapped at the other computer's columns and can come in
    /// several pieces. A program that never stops printing gets two seconds.
    @objc private func claimSize() {
        claim?.cancel()
        claim = Task { @MainActor [weak self] in
            var drawnSince: Date?
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 50_000_000)
                guard !Task.isCancelled, let self, let link = self.view.link as? HelperLink else { return }
                guard let last = link.lastDrawn, self.frame.width > 0, self.frame.height > 0 else { continue }
                let since = drawnSince ?? Date()
                drawnSince = since
                guard Date().timeIntervalSince(last) > 0.1 || Date().timeIntervalSince(since) > 2 else { continue }
                return link.claimSize()
            }
        }
    }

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
