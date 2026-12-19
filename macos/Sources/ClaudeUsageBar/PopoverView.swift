import AppKit
import SwiftUI
import UsageCore

/// The panel under the menu-bar item. Always light: light background, dark text.
struct PopoverView: View {
    @ObservedObject var model: AppModel

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack(alignment: .firstTextBaseline) {
                Text("Claude usage").font(.system(size: 14, weight: .semibold))
                Spacer()
                if let d = model.display {
                    Text(d.updatedText).font(.system(size: 11)).foregroundColor(Palette.secondary)
                }
            }

            if let d = model.display {
                content(d)
            } else {
                Text("Reading usage…").foregroundColor(Palette.secondary)
                Text("If this stays, open Claude Code once and sign in with your Claude plan.")
                    .font(.system(size: 11)).foregroundColor(Palette.secondary)
            }

            Divider()

            VStack(alignment: .leading, spacing: 8) {
                Toggle("Launch at login", isOn: Binding(get: { model.launchAtLogin }, set: { model.setLaunchAtLogin($0) }))
                    .toggleStyle(.checkbox)
                if let error = model.loginItemError {
                    Text(error).font(.system(size: 11)).foregroundColor(Palette.orange)
                }
                HStack {
                    Spacer()
                    Button("Quit") { NSApp.terminate(nil) }
                        .keyboardShortcut("q")
                }
            }
        }
        .padding(16)
        .frame(width: 340)
        .foregroundColor(Palette.text)
        .background(Palette.background)
        .environment(\.colorScheme, .light)
        .background(LightWindow())
        .onAppear { model.refresh() }
    }

    @ViewBuilder
    private func content(_ d: Display) -> some View {
        VStack(alignment: .leading, spacing: 14) {
            WindowRow(display: d, title: "Session (5 h)", window: d.reading.session, withPace: true)
                .contentShape(Rectangle())
                .onTapGesture { model.toggleShown() }
            VStack(alignment: .leading, spacing: 6) {
                WindowRow(display: d, title: "Weekly", window: d.reading.weekly, withPace: true)
                ForEach(d.reading.scoped, id: \.name) { scoped in
                    let w = UsageWindow(used: scoped.used, resetsAtMs: scoped.resetsAtMs)
                    // Show the scoped reset only when it differs from the weekly one.
                    let sameReset = abs((scoped.resetsAtMs ?? 0) - (d.reading.weekly?.resetsAtMs ?? 0)) < 60000
                    VStack(alignment: .leading, spacing: 2) {
                        HStack {
                            Text("Weekly, \(scoped.name)").font(.system(size: 12, weight: .medium))
                            Spacer()
                            Text("\(Fmt.percent(d.left(w))) left (\(Fmt.percent(d.used(w))) used)")
                                .font(.system(size: 12).monospacedDigit())
                        }
                        if !sameReset, let reset = d.resetText(scoped.resetsAtMs) {
                            Text(reset).font(.system(size: 11)).foregroundColor(Palette.secondary)
                        }
                    }
                }
            }
            .contentShape(Rectangle())
            .onTapGesture { model.toggleShown() }

            if let live = d.liveErrorText {
                Text(live).font(.system(size: 11)).foregroundColor(Palette.orange).fixedSize(horizontal: false, vertical: true)
            }

            HStack(spacing: 10) {
                Text("Bars show").font(.system(size: 12)).foregroundColor(Palette.secondary)
                Picker("Bars show", selection: Binding(get: { model.showUsed }, set: { if $0 != model.showUsed { model.toggleShown() } })) {
                    Text("% left").tag(false)
                    Text("% used").tag(true)
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .frame(width: 140)
            }

            VStack(alignment: .leading, spacing: 2) {
                Text("Mark on each bar: an even pace until the reset")
                Text("Weekends are left out of the weekly pace")
                Text("Orange: on course to hit the limit before the reset")
            }
            .font(.system(size: 11))
            .foregroundColor(Palette.secondary)
        }
    }
}

struct WindowRow: View {
    let display: Display
    let title: String
    let window: UsageWindow?
    let withPace: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack(alignment: .firstTextBaseline) {
                Text(title).font(.system(size: 13, weight: .semibold))
                Spacer()
                if window != nil {
                    Text("\(Fmt.percent(display.left(window))) left")
                        .font(.system(size: 13, weight: .semibold).monospacedDigit())
                        .foregroundColor(Palette.level(display.level(window)))
                    Text("(\(Fmt.percent(display.used(window))) used)")
                        .font(.system(size: 12).monospacedDigit())
                        .foregroundColor(Palette.secondary)
                } else {
                    Text("not reported").foregroundColor(Palette.secondary)
                }
            }
            Bar(value: display.shown(window), mark: display.mark(window), level: display.level(window))
            if let w = window {
                if let reset = display.resetText(w.resetsAtMs) {
                    Text(reset).font(.system(size: 11)).foregroundColor(Palette.secondary)
                }
                if withPace, !display.hasReset(w), let pace = display.paceText(w) {
                    Text(pace)
                        .font(.system(size: 11, weight: (display.level(w) ?? 0) > 0 ? .semibold : .regular))
                        .foregroundColor((display.level(w) ?? 0) > 0 ? Palette.level(display.level(w)) : Palette.text)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
        .opacity(display.stale ? 0.6 : 1)
    }
}

struct Bar: View {
    let value: Double?
    let mark: Double?
    let level: Int?

    var body: some View {
        GeometryReader { geo in
            ZStack(alignment: .leading) {
                Capsule().fill(Palette.track)
                Capsule()
                    .fill((level ?? 0) > 0 ? Palette.level(level) : Palette.blue)
                    .frame(width: geo.size.width * min(100, max(0, value ?? 0)) / 100)
                if let mark {
                    RoundedRectangle(cornerRadius: 1)
                        .fill(Palette.text)
                        .frame(width: 2, height: geo.size.height + 6)
                        .offset(x: min(geo.size.width - 2, max(0, (geo.size.width * mark - 1).rounded())))
                }
            }
        }
        .frame(height: 8)
        .padding(.vertical, 3)
    }
}

enum Palette {
    static let background = Color(red: 0.98, green: 0.98, blue: 0.97)
    static let text = Color(red: 0.11, green: 0.11, blue: 0.12)
    static let secondary = Color(red: 0.40, green: 0.40, blue: 0.42)
    static let track = Color(red: 0.88, green: 0.88, blue: 0.87)
    static let blue = Color(red: 0.16, green: 0.43, blue: 0.85)
    static let orange = Color(red: 0.85, green: 0.42, blue: 0.0)
    static let red = Color(red: 0.80, green: 0.15, blue: 0.13)

    static func level(_ level: Int?) -> Color {
        switch level {
        case nil: return secondary
        case 2?: return red
        case 1?: return orange
        default: return text
        }
    }
}

/// Makes the panel's window light whatever the system appearance is.
struct LightWindow: NSViewRepresentable {
    final class Probe: NSView {
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            window?.appearance = NSAppearance(named: .aqua)
        }
    }

    func makeNSView(context: Context) -> NSView { Probe() }
    func updateNSView(_ nsView: NSView, context: Context) {}
}
