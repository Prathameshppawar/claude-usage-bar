import AppKit
import UsageCore

/// The menu-bar item: "S 62% ▬  W 40% ▬", each bar with its even-pace mark.
///
/// Drawn into an NSImage whose drawing handler runs when the menu bar draws it, so labelColor resolves
/// against the menu bar's own appearance (light text on a dark menu bar and the other way round).
enum MenuBarLabel {
    static let height: CGFloat = 18
    static let barWidth: CGFloat = 18
    static let barHeight: CGFloat = 4

    static func image(display: Display?) -> NSImage {
        let rows: [(String, UsageWindow?)] = [("S", display?.reading.session), ("W", display?.reading.weekly)]
        let letterFont = NSFont.systemFont(ofSize: 10, weight: .medium)
        let numberFont = NSFont.monospacedDigitSystemFont(ofSize: 11, weight: .semibold)
        let numberWidth = ("100%" as NSString).size(withAttributes: [.font: numberFont]).width
        let letterWidth = ("W" as NSString).size(withAttributes: [.font: letterFont]).width
        let rowWidth = letterWidth + 2 + numberWidth + 3 + barWidth
        let gap: CGFloat = 7
        let size = NSSize(width: ceil(rowWidth * 2 + gap), height: height)

        let image = NSImage(size: size, flipped: false) { _ in
            let alpha: CGFloat = (display?.stale ?? false) ? 0.5 : 1
            var x: CGFloat = 0
            for (letter, win) in rows {
                let level = display?.level(win)
                let ink = color(level).withAlphaComponent(alpha)
                draw(letter, font: letterFont, color: NSColor.labelColor.withAlphaComponent(0.7 * alpha),
                     x: x, width: letterWidth, alignRight: false)
                x += letterWidth + 2
                draw(display.map { Fmt.percent($0.shown(win)) } ?? "–", font: numberFont, color: ink,
                     x: x, width: numberWidth, alignRight: true)
                x += numberWidth + 3

                let track = NSRect(x: x, y: (height - barHeight) / 2, width: barWidth, height: barHeight)
                NSColor.labelColor.withAlphaComponent(0.25 * alpha).setFill()
                NSBezierPath(roundedRect: track, xRadius: barHeight / 2, yRadius: barHeight / 2).fill()
                if let value = display?.shown(win), value > 0 {
                    var fill = track
                    fill.size.width = barWidth * CGFloat(min(100, value)) / 100
                    (level ?? 0 > 0 ? ink : NSColor.controlAccentColor.withAlphaComponent(alpha)).setFill()
                    NSBezierPath(roundedRect: fill, xRadius: barHeight / 2, yRadius: barHeight / 2).fill()
                }
                // Even-pace mark: a bar short of it (left view) means usage is outrunning the clock.
                if let mark = display?.mark(win) {
                    let markRect = NSRect(x: x + min(barWidth - 2, max(0, (barWidth * CGFloat(mark) - 1).rounded())), y: (height - barHeight) / 2 - 2,
                                          width: 2, height: barHeight + 4)
                    NSColor.labelColor.withAlphaComponent(alpha).setFill()
                    NSBezierPath(roundedRect: markRect, xRadius: 1, yRadius: 1).fill()
                }
                x += barWidth + gap
            }
            return true
        }
        image.isTemplate = false
        image.accessibilityDescription = accessibility(display: display)
        return image
    }

    static func color(_ level: Int?) -> NSColor {
        switch level {
        case nil: return .tertiaryLabelColor
        case 2?: return .systemRed
        case 1?: return .systemOrange
        default: return .labelColor
        }
    }

    static func draw(_ text: String, font: NSFont, color: NSColor, x: CGFloat, width: CGFloat, alignRight: Bool) {
        let attributes: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: color]
        let size = (text as NSString).size(withAttributes: attributes)
        let origin = NSPoint(x: alignRight ? x + width - size.width : x, y: ((height - size.height) / 2).rounded())
        (text as NSString).draw(at: origin, withAttributes: attributes)
    }

    static func accessibility(display: Display?) -> String {
        guard let d = display else { return "Claude usage: reading" }
        let what = d.showUsed ? "used" : "left"
        return "Claude usage: session \(Fmt.percent(d.shown(d.reading.session))) \(what), weekly \(Fmt.percent(d.shown(d.reading.weekly))) \(what)"
    }
}
