import AppKit
import ServiceManagement
import SwiftUI
import UsageCore

@main
struct ClaudeUsageBarApp: App {
    @StateObject private var model = AppModel()

    init() {
        // `ClaudeUsageBar --print [--check-now]` prints one reading as JSON and quits (for testing).
        let args = CommandLine.arguments
        if let i = args.firstIndex(of: "--snapshot"), i + 1 < args.count {
            Snapshot.run(into: URL(fileURLWithPath: args[i + 1]), model: AppModel())
            exit(0)
        }
        if args.contains("--print") || args.contains("--check-now") {
            let reading = UsageSource(userAgent: AppModel.userAgent).read(checkNow: args.contains("--check-now"))
            let encoder = JSONEncoder()
            encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
            if let reading, let data = try? encoder.encode(reading) {
                print(String(decoding: data, as: UTF8.self))
            } else {
                print("No usage yet: open Claude Code once")
            }
            exit(0)
        }
    }

    var body: some Scene {
        MenuBarExtra {
            PopoverView(model: model)
        } label: {
            Image(nsImage: model.labelImage)
        }
        .menuBarExtraStyle(.window)
    }
}

@MainActor
final class AppModel: ObservableObject {
    static let userAgent = "claude-usage-bar-macos/" + (Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "dev")

    @Published private(set) var reading: Reading?
    @Published private(set) var now = Date().timeIntervalSince1970 * 1000
    @Published var showUsed = UserDefaults.standard.bool(forKey: "showUsed") {
        didSet { UserDefaults.standard.set(showUsed, forKey: "showUsed") }
    }
    @Published private(set) var launchAtLogin = SMAppService.mainApp.status == .enabled
    @Published private(set) var loginItemError: String?
    @Published private(set) var labelImage = MenuBarLabel.image(display: nil)

    private let source = UsageSource(userAgent: AppModel.userAgent)
    private let queue = DispatchQueue(label: "claude-usage-bar.read")
    private var timer: Timer?

    var display: Display? { reading.map { Display(reading: $0, showUsed: showUsed, now: now) } }

    init() {
        refresh()
        // The source decides whether to ask Anthropic (at most every 5 minutes); this only re-reads.
        timer = Timer.scheduledTimer(withTimeInterval: 30, repeats: true) { [weak self] _ in
            Task { @MainActor in self?.refresh() }
        }
    }

    func refresh() {
        let source = self.source
        queue.async {
            let reading = source.read()
            DispatchQueue.main.async {
                // On failure keep the last reading: the popover shows its age and why.
                if let reading { self.reading = reading }
                self.tick()
            }
        }
    }

    /// Reads on the calling thread (for --snapshot).
    func loadNow() {
        reading = source.read()
        tick()
    }

    func tick() {
        now = Date().timeIntervalSince1970 * 1000
        launchAtLogin = SMAppService.mainApp.status == .enabled
        redraw()
    }

    func toggleShown() {
        showUsed.toggle()
        redraw()
    }

    private func redraw() { labelImage = MenuBarLabel.image(display: display) }

    func setLaunchAtLogin(_ on: Bool) {
        do {
            if on { try SMAppService.mainApp.register() } else { try SMAppService.mainApp.unregister() }
            loginItemError = nil
        } catch {
            loginItemError = "Couldn't change it: \(error.localizedDescription)"
        }
        launchAtLogin = SMAppService.mainApp.status == .enabled
        if SMAppService.mainApp.status == .requiresApproval {
            loginItemError = "Allow it in System Settings > General > Login Items."
        }
    }
}
