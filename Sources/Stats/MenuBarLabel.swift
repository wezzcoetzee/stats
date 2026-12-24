import AppKit

/// The menu bar item's content: CPU and memory in two stacked 9pt rows, labels on the left and
/// values right-aligned. That's about a third of the width of the single line it replaced
/// ("CPU 38% │ MEM 58%"). It sits on top of the status button, which still takes the clicks and
/// draws the highlight.
final class MenuBarLabel: NSView {
    enum Tint {
        case plain, warning, critical
    }

    struct Row: Equatable {
        var value: String
        var tint = Tint.plain
    }

    private static let font = NSFont.monospacedDigitSystemFont(ofSize: 9, weight: .semibold)
    private static let label = TextStyle(font: font, color: .secondaryLabelColor)
    private static let plainStyle = TextStyle(font: font, color: .labelColor)
    private static let warningStyle = TextStyle(font: font, color: warningText())
    private static let criticalStyle = TextStyle(font: font, color: criticalText())
    private static let names = ["CPU", "MEM"]
    /// From one row's baseline to the next.
    private static let pitch: CGFloat = 10
    private static let gap: CGFloat = 3
    private static let pad: CGFloat = 5

    /// Wide enough for the longest label and "100%", so the item never changes size.
    static let width: CGFloat = {
        let names = MenuBarLabel.names.map(label.width).max() ?? 0
        let value = plainStyle.width("100%")
        return (pad + names + gap + value + pad).rounded(.up)
    }()

    /// CPU, then memory. Redraws only when a value or tint changes.
    var rows = [Row(value: "–"), Row(value: "–")] {
        didSet {
            if rows != oldValue { needsDisplay = true }
        }
    }

    override var isFlipped: Bool { true }

    /// Clicks go through to the status button underneath.
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override func draw(_ dirtyRect: NSRect) {
        let font = Self.font
        // Centres the block from the top row's cap height to the bottom row's baseline.
        let firstBaseline = (bounds.midY + (font.capHeight - Self.pitch) / 2).rounded()
        for (index, (name, row)) in zip(Self.names, rows).enumerated() {
            let top = firstBaseline + CGFloat(index) * Self.pitch - font.ascender
            Self.label.drawAt(name, x: Self.pad, y: top)
            style(for: row.tint).drawRight(row.value, right: bounds.width - Self.pad, y: top)
        }
    }

    private func style(for tint: Tint) -> TextStyle {
        switch tint {
        case .plain: Self.plainStyle
        case .warning: Self.warningStyle
        case .critical: Self.criticalStyle
        }
    }
}
