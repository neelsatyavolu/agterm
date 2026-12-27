import AgTermCore
import SwiftUI

/// Follow the phone's appearance with the Mac's Ink and Paper palettes.
/// The terminal itself uses whichever theme the Mac uses (`ScreenSnapshot.theme`).
enum Ink {
    private static func adaptive(_ channel: KeyPath<ThemePalette, RGB>) -> Color {
        let dark = ThemeCatalog.named(ThemeCatalog.defaultID)[keyPath: channel]
        let light = ThemeCatalog.named("paper")[keyPath: channel]
        return Color(uiColor: UIColor { traits in
            let rgb = traits.userInterfaceStyle == .light ? light : dark
            return UIColor(red: CGFloat(rgb.r) / 255, green: CGFloat(rgb.g) / 255,
                           blue: CGFloat(rgb.b) / 255, alpha: 1)
        })
    }

    static let bg = adaptive(\.bg)
    static let fg = adaptive(\.fg)
    static let fg2 = fg.opacity(0.86)
    static let fg3 = fg.opacity(0.64)
    static let fg4 = fg.opacity(0.28)
    static let surface = fg.opacity(0.035)
    static let surfaceHover = fg.opacity(0.06)
    static let border = fg.opacity(0.10)
    static let borderStrong = fg.opacity(0.22)
    static let accent = adaptive(\.accent)
    static let accentMuted = accent.opacity(0.45)
    static let ok = adaptive(\.ok)
    static let danger = adaptive(\.danger)

    static func mono(_ size: CGFloat, _ weight: Font.Weight = .regular) -> Font {
        .system(size: size, weight: weight, design: .monospaced)
    }

    /// Mono, uppercase, tracked: the label style.
    static let label = Font.system(.caption, design: .monospaced, weight: .medium)
}

extension Color {
    init(_ rgb: RGB) {
        self.init(red: Double(rgb.r) / 255, green: Double(rgb.g) / 255, blue: Double(rgb.b) / 255)
    }
}

extension TabStatus {
    /// Same colors as the Mac's tab cards.
    var color: Color {
        switch self {
        case .idle: Ink.fg4
        case .working: Ink.accent
        case .done: Ink.ok
        case .waiting: Ink.fg
        case .exited: Ink.fg3
        }
    }
}

/// A 1px rule.
struct Hairline: View {
    var body: some View { Rectangle().fill(Ink.border).frame(height: 1) }
}

/// Flat, square buttons: primary (fg on bg), ghost (outlined), accent (one per view).
struct InkButtonStyle: ButtonStyle {
    enum Kind { case primary, ghost, accent }
    var kind: Kind = .ghost
    @Environment(\.isEnabled) private var enabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.subheadline.weight(.medium))
            .padding(.horizontal, 14)
            .padding(.vertical, 8)
            .frame(minHeight: 44)
            .foregroundStyle(enabled ? (kind == .ghost ? Ink.fg : Ink.bg) : Ink.fg4)
            .background(enabled ? background.opacity(configuration.isPressed ? 0.8 : 1) : Ink.surface)
            .clipShape(RoundedRectangle(cornerRadius: 4))
            .overlay(RoundedRectangle(cornerRadius: 4).stroke(kind == .ghost ? Ink.borderStrong : .clear, lineWidth: 1))
            .contentShape(Rectangle())
    }

    private var background: Color {
        switch kind {
        case .primary: Ink.fg
        case .ghost: .clear
        case .accent: Ink.accent
        }
    }
}
