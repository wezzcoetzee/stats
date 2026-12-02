// Composites a raw popover capture into a 2880×1800 Mac App Store screenshot, saved as JPEG
// so it carries no alpha channel, which App Store Connect rejects: the app icon,
// a headline and a subhead on the left, the popover on the right, over the icon's gradient.
//
// usage: swift scripts/frame.swift <out.jpg> <capture.png> <icon.icns> <headline> <subhead>
import AppKit

let arguments = CommandLine.arguments
guard arguments.count == 6 else {
    FileHandle.standardError.write(Data("usage: frame.swift out capture icon headline subhead\n".utf8))
    exit(2)
}
let (outPath, capturePath, iconPath, headline, subhead) =
    (arguments[1], arguments[2], arguments[3], arguments[4], arguments[5])

let canvas = NSSize(width: 2880, height: 1800)
guard
    let captureData = FileManager.default.contents(atPath: capturePath),
    let capture = NSBitmapImageRep(data: captureData),
    let icon = NSImage(contentsOf: URL(fileURLWithPath: iconPath)),
    let bitmap = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: Int(canvas.width), pixelsHigh: Int(canvas.height),
        bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
        colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)
else {
    FileHandle.standardError.write(Data("can't read \(capturePath) or \(iconPath)\n".utf8))
    exit(1)
}

NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)

// The icon's gradient, top-left to bottom-right.
NSGradient(
    starting: NSColor(srgbRed: 0x2f / 255, green: 0x23 / 255, blue: 0x78 / 255, alpha: 1),
    ending: NSColor(srgbRed: 0x7c / 255, green: 0x3a / 255, blue: 0xed / 255, alpha: 1)
)?.draw(in: NSRect(origin: .zero, size: canvas), angle: -35)

// The popover, at 1.5× its Retina pixels, with rounded corners and a soft shadow.
let scale = 1.5
let popover = NSSize(width: Double(capture.pixelsWide) * scale, height: Double(capture.pixelsHigh) * scale)
let popoverRect = NSRect(
    x: canvas.width - 300 - popover.width,
    y: (canvas.height - popover.height) / 2,
    width: popover.width,
    height: popover.height)
let corners = NSBezierPath(roundedRect: popoverRect, xRadius: 36, yRadius: 36)
NSGraphicsContext.saveGraphicsState()
let shadow = NSShadow()
shadow.shadowColor = NSColor.black.withAlphaComponent(0.45)
shadow.shadowBlurRadius = 90
shadow.shadowOffset = NSSize(width: 0, height: -30)
shadow.set()
NSColor.black.setFill()
corners.fill()
NSGraphicsContext.restoreGraphicsState()
NSGraphicsContext.saveGraphicsState()
corners.addClip()
capture.draw(in: popoverRect, from: .zero, operation: .sourceOver, fraction: 1,
             respectFlipped: false, hints: [.interpolation: NSImageInterpolation.high.rawValue])
NSGraphicsContext.restoreGraphicsState()

// The text column: icon and name, headline, subhead, vertically centred.
let left = 260.0
let column = popoverRect.minX - left - 160
let headlineFont = NSFont.systemFont(ofSize: 128, weight: .bold)
let subheadFont = NSFont.systemFont(ofSize: 54, weight: .regular)
let paragraph = NSMutableParagraphStyle()
paragraph.lineHeightMultiple = 1.05
func attributed(_ text: String, _ font: NSFont, alpha: Double) -> NSAttributedString {
    NSAttributedString(string: text, attributes: [
        .font: font,
        .foregroundColor: NSColor.white.withAlphaComponent(alpha),
        .paragraphStyle: paragraph,
    ])
}
let headlineText = attributed(headline, headlineFont, alpha: 1)
let subheadText = attributed(subhead, subheadFont, alpha: 0.78)
let bounds = NSSize(width: column, height: .greatestFiniteMagnitude)
let headlineHeight = headlineText.boundingRect(with: bounds, options: .usesLineFragmentOrigin).height
let subheadHeight = subheadText.boundingRect(with: bounds, options: .usesLineFragmentOrigin).height
let iconSize = 150.0, gapAfterIcon = 70.0, gapAfterHeadline = 44.0
let blockHeight = iconSize + gapAfterIcon + headlineHeight + gapAfterHeadline + subheadHeight
var y = (canvas.height + blockHeight) / 2

y -= iconSize
icon.draw(in: NSRect(x: left - 12, y: y, width: iconSize, height: iconSize))
attributed("Stats", NSFont.systemFont(ofSize: 64, weight: .semibold), alpha: 1)
    .draw(at: NSPoint(x: left + iconSize + 16, y: y + (iconSize - 76) / 2))
y -= gapAfterIcon + headlineHeight
headlineText.draw(with: NSRect(x: left, y: y, width: column, height: headlineHeight),
                  options: .usesLineFragmentOrigin)
y -= gapAfterHeadline + subheadHeight
subheadText.draw(with: NSRect(x: left, y: y, width: column, height: subheadHeight),
                 options: .usesLineFragmentOrigin)

NSGraphicsContext.current = nil
guard let jpeg = bitmap.representation(using: .jpeg, properties: [.compressionFactor: 0.9]),
      (try? jpeg.write(to: URL(fileURLWithPath: outPath))) != nil
else {
    FileHandle.standardError.write(Data("can't write \(outPath)\n".utf8))
    exit(1)
}
