import AppKit
import SwiftUI
import UsageCore

/// `ClaudeUsageBar --snapshot DIR` draws the menu-bar item and the panel offscreen, with the real
/// reading, into DIR as PNGs. For the README and for checking the look without Screen Recording access.
@MainActor
enum Snapshot {
    static func run(into dir: URL, model: AppModel) {
        _ = NSApplication.shared
        NSApp.setActivationPolicy(.prohibited)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        model.loadNow()

        // The item on a dark and on a light menu bar.
        let label = MenuBarLabel.image(display: model.display)
        for (name, appearance, background) in [("menubar-dark", NSAppearance.Name.darkAqua, NSColor(white: 0.16, alpha: 1)),
                                                ("menubar-light", .aqua, NSColor(white: 0.93, alpha: 1))] {
            let view = Strip(frame: NSRect(x: 0, y: 0, width: label.size.width + 40, height: 30))
            view.image = label
            view.background = background
            view.appearance = NSAppearance(named: appearance)
            save(view, to: dir.appendingPathComponent(name + ".png"))
        }

        // The panel, in an offscreen window like the one MenuBarExtra opens.
        let host = NSHostingView(rootView: PopoverView(model: model))
        host.frame.size = host.fittingSize
        let window = NSWindow(contentRect: host.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.contentView = host
        window.appearance = NSAppearance(named: .aqua)
        host.layoutSubtreeIfNeeded()
        RunLoop.current.run(until: Date().addingTimeInterval(0.3))
        save(host, to: dir.appendingPathComponent("panel.png"))
    }

    static func save(_ view: NSView, to url: URL) {
        guard let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds) else { return }
        view.cacheDisplay(in: view.bounds, to: rep)
        try? rep.representation(using: .png, properties: [:])?.write(to: url)
        print("Wrote \(url.path)")
    }

    final class Strip: NSView {
        var image: NSImage?
        var background = NSColor.black
        override func draw(_ dirtyRect: NSRect) {
            background.setFill()
            bounds.fill()
            guard let image else { return }
            image.draw(in: NSRect(x: 20, y: (bounds.height - image.size.height) / 2, width: image.size.width, height: image.size.height))
        }
    }
}
