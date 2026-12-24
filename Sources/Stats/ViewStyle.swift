import AppKit

// Fonts, colours and number formats, shared by the popover and the menu bar.

/// A font and colour, pre-built into the attributes AppKit's string drawing wants.
struct TextStyle {
    let attributes: [NSAttributedString.Key: Any]

    /// With `kern` extra points after each character, if given.
    init(font: NSFont, color: NSColor, kern: CGFloat? = nil) {
        var attributes: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: color]
        attributes[.kern] = kern
        self.attributes = attributes
    }

    func size(_ text: String) -> NSSize {
        (text as NSString).size(withAttributes: attributes)
    }

    func width(_ text: String) -> CGFloat {
        size(text).width
    }

    /// `text` with this style, for callers that then recolour part of it.
    func attributed(_ text: String) -> NSMutableAttributedString {
        NSMutableAttributedString(string: text, attributes: attributes)
    }

    /// Draws with the text's top-left at (x, y) without measuring its width.
    func drawAt(_ text: String, x: CGFloat, y: CGFloat) {
        (text as NSString).draw(at: NSPoint(x: x, y: y), withAttributes: attributes)
    }

    /// Draws with the text's top-left at (x, y) and returns where the text ends.
    @discardableResult
    func draw(_ text: String, x: CGFloat, y: CGFloat) -> CGFloat {
        drawAt(text, x: x, y: y)
        return x + width(text)
    }

    /// Draws with the text ending at `right` and returns where it starts.
    @discardableResult
    func drawRight(_ text: String, right: CGFloat, y: CGFloat) -> CGFloat {
        let x = right - width(text)
        drawAt(text, x: x, y: y)
        return x
    }

    /// Shortens from the middle, so a name's start and its "(Renderer)"-style end both survive,
    /// cutting at a space or "(" where there is one.
    func truncateMiddle(_ text: String, maxWidth: CGFloat) -> String {
        guard width(text) > maxWidth else { return text }
        let chars = Array(text)
        func join(_ head: Int, _ tail: Int) -> String {
            var start = String(chars[..<head])
            while start.last?.isWhitespace == true {
                start.removeLast()
            }
            return start + "…" + String(chars[(chars.count - tail)...])
        }
        func fits(_ head: Int, _ tail: Int) -> Bool {
            width(join(head, tail)) <= maxWidth
        }
        // Binary search for the largest even split that fits, then move the tail's cut to where a
        // word starts and binary search to give the head all the room that frees.
        var lo = 1, hi = chars.count - 1
        var bestKept = 0
        while lo <= hi {
            let mid = (lo + hi) / 2
            if fits(mid - mid / 2, mid / 2) {
                bestKept = mid
                lo = mid + 1
            } else {
                hi = mid - 1
            }
        }
        guard bestKept > 0 else { return "…" }
        let evenHead = bestKept - bestKept / 2
        let tail = wordTail(chars, bestKept / 2)
        var headLo = evenHead, headHi = chars.count - tail - 1
        var bestHead = evenHead
        while headLo <= headHi {
            let mid = (headLo + headHi) / 2
            if fits(mid, tail) {
                bestHead = mid
                headLo = mid + 1
            } else {
                headHi = mid - 1
            }
        }
        return join(bestHead, tail)
    }
}

/// Shortens a truncation's kept `tail` characters so the tail starts a word or a "(" group, if
/// one starts inside it.
func wordTail(_ chars: [Character], _ tail: Int) -> Int {
    let start = chars.count - tail
    let word = (start..<chars.count).first { $0 > 0 && (chars[$0] == "(" || chars[$0 - 1] == " ") }
    return word.map { chars.count - $0 } ?? tail
}

extension StatsView {
    /// Every text style the popover draws with. All colours are dynamic, so one shared instance
    /// adapts live to light/dark appearance without rebuilding fonts and attribute dicts on every
    /// redraw.
    @MainActor struct Styles {
        static let shared = Styles()

        let label: TextStyle
        let big: TextStyle
        /// The headline when the CPU is sustained or memory pressure is up.
        let bigWarning: TextStyle
        let bigCritical: TextStyle
        let secondary: TextStyle
        let body: TextStyle
        let bodyMono: TextStyle
        let chip: TextStyle
        let chipAlert: TextStyle
        /// "Still running", "Couldn't quit".
        let warning: TextStyle
        /// The footer's keyboard hint: the keys, then what they do.
        let hintKey: TextStyle
        let hint: TextStyle
        /// "Quit" and "Force Quit" on an armed row.
        let armed: TextStyle
        /// Pre-measured widest value column widths, so names don't shift as figures change.
        let cpuFigureWidth: CGFloat
        let memoryFigureWidth: CGFloat

        /// Extra space after each character of the uppercase table headers.
        static let labelTracking: CGFloat = 0.5
        static let chipSize: CGFloat = 11

        init() {
            let (primary, secondary) = (NSColor.labelColor, NSColor.secondaryLabelColor)
            let body = NSFont.systemFont(ofSize: 12, weight: .regular)
            let smallMono = NSFont.monospacedDigitSystemFont(ofSize: Self.chipSize, weight: .regular)
            let big = NSFont.monospacedDigitSystemFont(ofSize: 28, weight: .semibold)
            let smallBold = NSFont.systemFont(ofSize: 10, weight: .semibold)
            let critical = criticalText()
            let small = smallSecondary()
            label = TextStyle(font: smallBold, color: small, kern: Self.labelTracking)
            self.big = TextStyle(font: big, color: primary)
            bigWarning = TextStyle(font: big, color: warningLarge())
            bigCritical = TextStyle(font: big, color: critical)
            self.secondary = TextStyle(font: body, color: secondary)
            self.body = TextStyle(font: body, color: primary)
            bodyMono = TextStyle(font: .monospacedDigitSystemFont(ofSize: 12, weight: .regular), color: primary)
            chip = TextStyle(font: smallMono, color: primary)
            chipAlert = TextStyle(font: smallMono, color: critical)
            warning = TextStyle(font: body, color: warningText())
            hintKey = TextStyle(font: smallBold, color: small)
            hint = TextStyle(font: .systemFont(ofSize: 10, weight: .regular), color: small)
            armed = TextStyle(font: .systemFont(ofSize: 12, weight: .semibold), color: critical)
            cpuFigureWidth = bodyMono.width("100.0%")
            memoryFigureWidth = bodyMono.width("888.8 MB")
        }
    }

    /// The CPU tab's colours, shared by the graph, core bars and legend.
    struct Palette {
        static let shared = Palette()

        let system = NSColor.systemRed
        let user = NSColor.systemBlue
        let efficiency = NSColor.systemTeal
        let performance = NSColor.systemGray
    }
}

// MARK: Colours

private func isDark(_ appearance: NSAppearance) -> Bool {
    appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
}

/// The alpha of tinted fills (graph bands, core bars, legend swatches) in the appearance being
/// drawn: stronger in dark mode, where translucent colours sink into the background, and
/// strongest with Increase Contrast. Read at draw time, so it follows the settings live.
@MainActor private func tintAlpha() -> CGFloat {
    if NSWorkspace.shared.accessibilityDisplayShouldIncreaseContrast {
        0.85
    } else if isDark(NSAppearance.currentDrawing()) {
        0.65
    } else {
        0.55
    }
}

/// `color` as a tinted fill.
@MainActor func tint(_ color: NSColor) -> NSColor {
    color.withAlphaComponent(tintAlpha())
}

/// A colour that is `light()` in the light appearance and `dark()` in the dark one.
private func dynamic(
    light: @escaping @Sendable () -> NSColor,
    dark: @escaping @Sendable () -> NSColor
) -> NSColor {
    NSColor(name: nil) { isDark($0) ? dark() : light() }
}

/// Like dynamic(light:dark:), with `light` as an sRGB constant.
private func adaptive(_ red: CGFloat, _ green: CGFloat, _ blue: CGFloat, dark: @escaping @Sendable () -> NSColor) -> NSColor {
    dynamic(light: { NSColor(srgbRed: red, green: green, blue: blue, alpha: 1) }, dark: dark)
}

/// Secondary text for 10pt type: secondaryLabelColor is about 3:1 there on the light popover,
/// so the light appearance gets labelColor at 72% instead. Dark keeps the system colour.
private func smallSecondary() -> NSColor {
    dynamic(light: { .labelColor.withAlphaComponent(0.72) }, dark: { .secondaryLabelColor })
}

// The system colours are too pale for text on the light popover, so the light appearance gets
// darker ones. Dark mode keeps the system colours, which read well on it.

/// Orange text: about 5:1 on the light popover.
func warningText() -> NSColor {
    adaptive(0.66, 0.29, 0, dark: { .systemOrange })
}

/// Orange for the 28pt headline (#D35F00), where 3:1 is enough.
private func warningLarge() -> NSColor {
    adaptive(211 / 255, 95 / 255, 0, dark: { .systemOrange })
}

/// Red text: about 5:1 on the light popover.
func criticalText() -> NSColor {
    adaptive(0.77, 0.12, 0.08, dark: { .systemRed })
}

// MARK: Formatting

private let gib = Double(1 << 30)
private let mib = Double(1 << 20)

/// `value` with `places` decimals.
func decimals(_ value: Double, _ places: Int) -> String {
    String(format: "%.\(places)f", value)
}

func percentText(_ whole: Int) -> String {
    "\(whole)%"
}

func percent(_ fraction: Double) -> String {
    percentText(wholePercent(fraction))
}

/// Under 1000 MB in whole megabytes, from 100 GB in whole gigabytes, otherwise gigabytes with one
/// decimal. Used everywhere.
func byteText(_ bytes: UInt64) -> String {
    let bytes = Double(bytes)
    if bytes >= 100 * gib {
        return "\(decimals(bytes / gib, 0)) GB"
    }
    if bytes >= 1000 * mib {
        return "\(decimals(bytes / gib, 1)) GB"
    }
    return "\(decimals(bytes / mib, 0)) MB"
}

/// `bytes` in tenths of a gigabyte, rounded as byteText displays them.
func gibTenths(_ bytes: UInt64) -> UInt64 {
    UInt64((Double(bytes) / gib * 10).rounded())
}

/// `bytes` in gigabytes.
func gibibytes(_ bytes: UInt64) -> Double {
    Double(bytes) / gib
}

/// A load average, to two decimals, or one from 100 on so the line stays inside the margin.
func loadText(_ value: Double) -> String {
    decimals(value, value >= 100 ? 1 : 2)
}

func uptimeText(_ uptime: TimeInterval) -> String {
    let minutes = Int(uptime) / 60
    let (days, hours, rest) = (minutes / 1440, minutes / 60 % 24, minutes % 60)
    return switch (days, hours) {
    case (0, 0): "\(rest)m"
    case (0, _): "\(hours)h \(rest)m"
    default: "\(days)d \(hours)h"
    }
}
