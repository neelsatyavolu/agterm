import AppKit

/// The name of the computer whose tabs the window shows, with the others in its menu. Hidden
/// until a PC is paired (Settings → Macs & PCs).
final class ComputerButton: NSView {
    var menuToShow: (() -> NSMenu?)?
    var name = "" { didSet { if name != oldValue { needsDisplay = true; superview?.needsLayout = true } } }
    private var hovering = false { didSet { needsDisplay = true } }

    private static let padX: CGFloat = 8
    private static let chevronRoom: CGFloat = 14
    private var attributes: [NSAttributedString.Key: Any] {
        let style = NSMutableParagraphStyle()
        style.lineBreakMode = .byTruncatingTail
        return [.font: Theme.topicFont, .foregroundColor: hovering ? Theme.fg : Theme.fg2, .paragraphStyle: style]
    }

    var fittingWidth: CGFloat { ceil((name as NSString).size(withAttributes: attributes).width) + Self.padX * 2 + Self.chevronRoom }

    override var isHidden: Bool { didSet { if isHidden != oldValue { superview?.needsLayout = true } } }
    override var isFlipped: Bool { true }
    override var mouseDownCanMoveWindow: Bool { false }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func isAccessibilityElement() -> Bool { true }
    override func accessibilityRole() -> NSAccessibility.Role? { .popUpButton }
    override func accessibilityLabel() -> String? { "Computer: \(name)" }
    override func accessibilityPerformPress() -> Bool { showMenu(); return true }

    override func updateTrackingAreas() {
        trackingAreas.forEach(removeTrackingArea)
        addTrackingArea(NSTrackingArea(rect: bounds, options: [.mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect], owner: self))
    }
    override func mouseEntered(with event: NSEvent) { hovering = true }
    override func mouseExited(with event: NSEvent) { hovering = false }
    override func mouseDown(with event: NSEvent) { showMenu() }

    private func showMenu() {
        menuToShow?()?.popUp(positioning: nil, at: NSPoint(x: 0, y: bounds.maxY + 4), in: self)
        hovering = false
    }

    override func draw(_ dirtyRect: NSRect) {
        if hovering {
            Theme.surfaceHover.setFill()
            NSBezierPath(roundedRect: bounds, xRadius: 6, yRadius: 6).fill()
        }
        let height = ceil((name as NSString).size(withAttributes: attributes).height)
        let room = NSRect(x: Self.padX, y: (bounds.height - height) / 2, width: bounds.width - Self.padX * 2 - Self.chevronRoom, height: height)
        (name as NSString).draw(with: room, options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine], attributes: attributes)
        let x = bounds.maxX - Self.padX - 8, y = bounds.midY - 2
        let chevron = NSBezierPath()
        chevron.move(to: NSPoint(x: x, y: y))
        chevron.line(to: NSPoint(x: x + 4, y: y + 4))
        chevron.line(to: NSPoint(x: x + 8, y: y))
        chevron.lineWidth = 1.3
        chevron.lineCapStyle = .round
        (hovering ? Theme.fg2 : Theme.fg3).setStroke()
        chevron.stroke()
    }
}
