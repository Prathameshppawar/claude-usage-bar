import Foundation

/// Where the numbers come from; the newest wins:
/// 1. Claude Code's own saved copy: `cachedUsageUtilization` in ~/.claude.json. Fresh while it runs.
/// 2. A live check of Anthropic's usage endpoint, the one Claude Code's /usage calls. It runs only when
///    source 1 is more than 5 minutes old, and at most once every 5 minutes. It reads Claude Code's login
///    token from the macOS Keychain and sends it only to api.anthropic.com. It never renews the login
///    (that could sign Claude Code out), never logs it and never writes it anywhere.
///
/// The last live answer (numbers only) is kept in ~/Library/Application Support/ClaudeUsageBar/state.json,
/// with a small record of how much of the weekly figure was used on weekends (see Clock.trackWeekend).
/// Not thread-safe: use one instance from one queue.
public final class UsageSource: @unchecked Sendable {
    public static let usageURL = URL(string: "https://api.anthropic.com/api/oauth/usage")!
    static let minAgeMs: Double = 5 * 60 * 1000  // don't ask Anthropic when the newest numbers are younger than this
    static let retryMs: Double = 5 * 60 * 1000  // wait between live checks, whatever their outcome
    static let slowDownMs: Double = 15 * 60 * 1000  // minimum wait after Anthropic answers 429
    static let maxWaitMs: Double = 60 * 60 * 1000

    public var clock = Clock()
    public var configPath: URL
    public var statePath: URL
    /// Replaceable in tests so nothing reaches the network or the Keychain.
    public var checkLive: ((inout State, Double) -> Double?)?
    public var now: () -> Double = { (Date().timeIntervalSince1970 * 1000).rounded() }
    let userAgent: String

    public init(userAgent: String = "claude-usage-bar-macos") {
        let env = ProcessInfo.processInfo.environment
        let home = FileManager.default.homeDirectoryForCurrentUser
        if let dir = env["CLAUDE_CONFIG_DIR"], !dir.isEmpty {
            configPath = URL(fileURLWithPath: (dir as NSString).expandingTildeInPath).appendingPathComponent(".claude.json")
        } else {
            configPath = home.appendingPathComponent(".claude.json")
        }
        statePath = home.appendingPathComponent("Library/Application Support/ClaudeUsageBar/state.json")
        self.userAgent = userAgent
    }

    // MARK: Files

    func readState() -> State {
        guard let data = try? Data(contentsOf: statePath) else { return State() }
        return (try? JSONDecoder().decode(State.self, from: data)) ?? State()
    }

    func writeState(_ state: State) {
        let dir = statePath.deletingLastPathComponent()
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
        guard let data = try? JSONEncoder().encode(state) else { return }
        if (try? data.write(to: statePath, options: .atomic)) != nil {
            try? FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: statePath.path)
        }
    }

    /// (fetchedAtMs, usage) from Claude Code's saved copy, or nil.
    func claudeCodeCopy() -> (Double, UsageBody)? {
        guard let data = try? Data(contentsOf: configPath),
              let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let cached = object["cachedUsageUtilization"] as? [String: Any],
              let body = UsageBody(json: cached["utilization"]) else { return nil }
        return (number(cached["fetchedAtMs"]) ?? 0, body)
    }

    // MARK: Live check

    /// Ask Anthropic once and record the outcome in state. Returns the login expiry for the status line.
    func liveCheck(_ state: inout State, now: Double) -> Double? {
        let (token, expiresAt) = ClaudeLogin.read()
        guard let token else {
            state.liveError = LiveError.noLogin.rawValue
            return expiresAt
        }
        if let expiresAt, expiresAt <= now + 60_000 {
            // Claude Code renews this the next time it runs; until then there is nothing to ask with.
            state.liveError = LiveError.loginExpired.rawValue
            return expiresAt
        }

        state.nextAttemptMs = now + Self.retryMs
        var request = URLRequest(url: Self.usageURL, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 10)
        request.setValue("Bearer " + token, forHTTPHeaderField: "Authorization")
        request.setValue("oauth-2025-04-20", forHTTPHeaderField: "anthropic-beta")
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        request.setValue(userAgent, forHTTPHeaderField: "User-Agent")

        let (data, response, failed) = Http.get(request)
        guard !failed, let response, let data else {
            state.liveError = LiveError.offline.rawValue
            return expiresAt
        }
        switch response.statusCode {
        case 200..<300:
            break
        case 429:
            let retry = (Double(response.value(forHTTPHeaderField: "Retry-After") ?? "") ?? 0) * 1000
            state.nextAttemptMs = now + min(Self.maxWaitMs, max(Self.slowDownMs, retry))
            state.liveError = LiveError.slowDown.rawValue
            return expiresAt
        case 401, 403:
            state.nextAttemptMs = now + Self.slowDownMs
            state.liveError = LiveError.loginExpired.rawValue
            return expiresAt
        default:
            state.liveError = LiveError.failed.rawValue
            return expiresAt
        }
        guard let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            state.liveError = LiveError.offline.rawValue  // not JSON: the Plasma widget files this under "offline" too
            return expiresAt
        }
        guard object.keys.contains("five_hour") || object.keys.contains("seven_day"), let body = UsageBody(json: object) else {
            state.liveError = LiveError.unexpected.rawValue
            return expiresAt
        }
        state.fetchedAtMs = now
        state.usage = body
        state.liveError = nil
        return expiresAt
    }

    // MARK: Reading

    /// The newest usage with its pace worked out; nil when there is none yet. checkNow asks Anthropic
    /// straight away (for testing from the command line); the app never passes it.
    public func read(checkNow: Bool = false) -> Reading? {
        let now = self.now()
        var state = readState()
        var sources: [(Double, UsageBody)] = []
        if let copy = claudeCodeCopy(), copy.0 > 0 { sources.append(copy) }
        if let at = state.fetchedAtMs, at > 0, let usage = state.usage { sources.append((at, usage)) }
        var newest = sources.max { $0.0 < $1.0 }

        var loginExpiresAt: Double? = nil
        let due = (newest == nil || now - newest!.0 > Self.minAgeMs) && now >= (state.nextAttemptMs ?? 0)
        if due || checkNow {
            loginExpiresAt = (checkLive ?? { self.liveCheck(&$0, now: $1) })(&state, now)
            writeState(state)
            if state.fetchedAtMs == now, let usage = state.usage { newest = (now, usage) }
        }
        guard let (fetchedAt, usage) = newest else { return nil }

        func window(_ raw: RawWindow?) -> UsageWindow? {
            guard let raw, let used = raw.utilization else { return nil }
            return UsageWindow(used: used, resetsAtMs: epochMs(raw.resetsAt))
        }
        var session = window(usage.fiveHour), weekly = window(usage.sevenDay)
        var weekendUsed: Double = 0
        if let w = weekly {
            let (value, changed) = clock.trackWeekend(&state, used: w.used, resetsAt: w.resetsAtMs, fetchedAt: fetchedAt)
            weekendUsed = value
            if changed { writeState(state) }
        }
        if let w = session {
            (session!.evenUsed, session!.forecast) = clock.pace(used: w.used, resetsAt: w.resetsAtMs, lengthMs: sessionMs, weekdays: false, weekendUsed: 0, now: now)
        }
        if let w = weekly {
            (weekly!.evenUsed, weekly!.forecast) = clock.pace(used: w.used, resetsAt: w.resetsAtMs, lengthMs: weekMs, weekdays: true, weekendUsed: weekendUsed, now: now)
        }
        let liveError = now - fetchedAt > Self.minAgeMs ? state.liveError.flatMap(LiveError.init(rawValue:)) : nil
        if liveError == .loginExpired && loginExpiresAt == nil && checkLive == nil {
            loginExpiresAt = ClaudeLogin.read().expiresAt
        }
        return Reading(fetchedAtMs: fetchedAt, session: session, weekly: weekly, scoped: usage.scoped,
                       liveError: liveError, loginExpiresAtMs: liveError == .loginExpired ? loginExpiresAt : nil)
    }
}

/// Claude Code's login on this Mac. Claude Code keeps it in the login Keychain as the generic password
/// "Claude Code-credentials" (account: your user name), a JSON object with `claudeAiOauth.accessToken`
/// and `expiresAt`. It is read with /usr/bin/security, the tool Claude Code itself uses to store it, so
/// macOS doesn't ask for Keychain access. If it isn't there, ~/.claude/.credentials.json (the file
/// Claude Code uses when the Keychain is unavailable) is tried. The token is only held in memory for
/// the one request.
enum ClaudeLogin {
    static let service = "Claude Code-credentials"

    static func read() -> (token: String?, expiresAt: Double?) {
        let data = keychain() ?? credentialsFile()
        guard let data,
              let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let oauth = object["claudeAiOauth"] as? [String: Any] else { return (nil, nil) }
        let token = (oauth["accessToken"] as? String).flatMap { $0.isEmpty ? nil : $0 }
        return (token, number(oauth["expiresAt"]))
    }

    static func keychain() -> Data? {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/usr/bin/security")
        process.arguments = ["find-generic-password", "-a", NSUserName(), "-s", service, "-w"]
        let out = Pipe()
        process.standardOutput = out
        process.standardError = FileHandle.nullDevice
        process.standardInput = FileHandle.nullDevice
        do { try process.run() } catch { return nil }
        let data = out.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        guard process.terminationStatus == 0, !data.isEmpty else { return nil }
        return data
    }

    static func credentialsFile() -> Data? {
        let env = ProcessInfo.processInfo.environment
        let dir = env["CLAUDE_CONFIG_DIR"].flatMap { $0.isEmpty ? nil : ($0 as NSString).expandingTildeInPath }
            ?? FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent(".claude").path
        return try? Data(contentsOf: URL(fileURLWithPath: dir).appendingPathComponent(".credentials.json"))
    }
}

/// One GET without cookies, caches or redirects, so the token can't be sent anywhere but api.anthropic.com.
enum Http {
    final class NoRedirects: NSObject, URLSessionTaskDelegate {
        func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
                        newRequest request: URLRequest, completionHandler: @escaping (URLRequest?) -> Void) {
            completionHandler(nil)
        }
    }

    static func get(_ request: URLRequest) -> (Data?, HTTPURLResponse?, Bool) {
        guard request.url?.host == "api.anthropic.com", request.url?.scheme == "https" else { return (nil, nil, true) }
        let config = URLSessionConfiguration.ephemeral
        config.urlCache = nil
        config.httpCookieStorage = nil
        config.httpShouldSetCookies = false
        config.timeoutIntervalForRequest = 10
        config.timeoutIntervalForResource = 15
        let session = URLSession(configuration: config, delegate: NoRedirects(), delegateQueue: nil)
        defer { session.finishTasksAndInvalidate() }
        let done = DispatchSemaphore(value: 0)
        var result: (Data?, HTTPURLResponse?, Bool) = (nil, nil, true)
        session.dataTask(with: request) { data, response, error in
            result = (data, response as? HTTPURLResponse, error != nil)
            done.signal()
        }.resume()
        done.wait()
        return result
    }
}
