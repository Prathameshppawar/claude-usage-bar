import Foundation

// Everything read here is internal to Claude Code and Anthropic, so every field is treated as optional.

/// One limit as Anthropic reports it: percent used and when it resets.
public struct RawWindow: Codable, Equatable, Sendable {
    public var utilization: Double?
    public var resetsAt: String?
}

/// An extra weekly limit for one model or surface, e.g. "Fable".
public struct ScopedLimit: Codable, Equatable, Sendable {
    public var name: String
    public var used: Double
    public var resetsAtMs: Double?
}

/// The part of the usage answer this app uses: numbers and reset times only.
public struct UsageBody: Codable, Equatable, Sendable {
    public var fiveHour: RawWindow?
    public var sevenDay: RawWindow?
    public var scoped: [ScopedLimit]

    /// From the JSON that Claude Code saves or the endpoint returns; nil when it isn't an object.
    public init?(json: Any?) {
        guard let object = json as? [String: Any] else { return nil }
        func window(_ key: String) -> RawWindow? {
            guard let raw = object[key] as? [String: Any] else { return nil }
            return RawWindow(utilization: number(raw["utilization"]), resetsAt: raw["resets_at"] as? String)
        }
        fiveHour = window("five_hour")
        sevenDay = window("seven_day")
        scoped = []
        for case let limit as [String: Any] in (object["limits"] as? [Any]) ?? [] {
            guard limit["kind"] as? String == "weekly_scoped", let percent = number(limit["percent"]) else { continue }
            let scope = limit["scope"] as? [String: Any] ?? [:]
            let model = (scope["model"] as? [String: Any])?["display_name"] as? String
            let surface = (scope["surface"] as? [String: Any])?["display_name"] as? String
            guard let name = model ?? surface, !name.isEmpty else { continue }
            scoped.append(ScopedLimit(name: name, used: percent, resetsAtMs: epochMs(limit["resets_at"] as? String)))
        }
    }
}

/// The record of the weekly figure that the weekend tracking keeps between readings.
public struct WeeklyRecord: Codable, Equatable, Sendable {
    public var resetsAtMs: Double
    public var atMs: Double
    public var used: Double
    public var weekendUsed: Double?
}

/// What is kept on disk between runs. Never the token.
public struct State: Codable, Equatable, Sendable {
    public var fetchedAtMs: Double?
    public var usage: UsageBody?
    public var liveError: String?
    public var nextAttemptMs: Double?
    public var weekly: WeeklyRecord?

    public init() {}

    // A broken or older file keeps whatever parts of it still read.
    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        fetchedAtMs = try? c.decodeIfPresent(Double.self, forKey: .fetchedAtMs)
        usage = try? c.decodeIfPresent(UsageBody.self, forKey: .usage)
        liveError = try? c.decodeIfPresent(String.self, forKey: .liveError)
        nextAttemptMs = try? c.decodeIfPresent(Double.self, forKey: .nextAttemptMs)
        weekly = try? c.decodeIfPresent(WeeklyRecord.self, forKey: .weekly)
    }
}

/// One window as the app shows it.
public struct UsageWindow: Codable, Equatable, Sendable {
    public var used: Double
    public var resetsAtMs: Double?
    public var evenUsed: Double?
    public var forecast: Forecast?

    public init(used: Double, resetsAtMs: Double?, evenUsed: Double? = nil, forecast: Forecast? = nil) {
        self.used = used; self.resetsAtMs = resetsAtMs; self.evenUsed = evenUsed; self.forecast = forecast
    }
}

/// Why the numbers are old, when they are.
public enum LiveError: String, Codable, Sendable {
    case noLogin = "no-login"
    case loginExpired = "login-expired"
    case slowDown = "slow-down"
    case offline
    case failed
    case unexpected
}

/// The result of one read: the newest usage with its pace worked out.
public struct Reading: Codable, Equatable, Sendable {
    public var fetchedAtMs: Double
    public var session: UsageWindow?
    public var weekly: UsageWindow?
    public var scoped: [ScopedLimit]
    public var liveError: LiveError?
    public var loginExpiresAtMs: Double?
}

func number(_ value: Any?) -> Double? {
    guard let n = value as? NSNumber, CFGetTypeID(n) != CFBooleanGetTypeID() else { return nil }
    return n.doubleValue
}

/// "2026-12-19T23:40:00+00:00", with or without fractions of a second, as epoch milliseconds.
public func epochMs(_ iso: String?) -> Double? {
    guard var text = iso, !text.isEmpty else { return nil }
    var fraction = 0.0
    if let dot = text.firstIndex(of: "."), let end = text[dot...].firstIndex(where: { $0 == "+" || $0 == "-" || $0 == "Z" }) {
        fraction = Double("0" + text[dot..<end]) ?? 0
        text.removeSubrange(dot..<end)
    }
    let formatter = ISO8601DateFormatter()
    guard let date = formatter.date(from: text) else { return nil }
    return ((date.timeIntervalSince1970 + fraction) * 1000).rounded()
}
