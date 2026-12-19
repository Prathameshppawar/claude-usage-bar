import Foundation
import UsageCore

/// How a reading is shown, ported from the Plasma widget's main.qml. `now` is epoch milliseconds.
struct Display {
    var reading: Reading
    var showUsed: Bool
    var now: Double

    /// The app keeps numbers under about 5 minutes old; older than this means live checks are failing.
    var stale: Bool { now - reading.fetchedAtMs > 15 * 60000 }

    // A window whose reset time has passed is back to 0% used, even before the next check.
    func hasReset(_ w: UsageWindow?) -> Bool { w?.resetsAtMs.map { $0 <= now } ?? false }
    func used(_ w: UsageWindow?) -> Double? { w.map { hasReset($0) ? 0 : $0.used } }
    func left(_ w: UsageWindow?) -> Double? { used(w).map { max(0, 100 - $0) } }
    func shown(_ w: UsageWindow?) -> Double? { showUsed ? used(w) : left(w) }

    /// Where the bar would stand if usage were spread evenly until the reset (0...1); nil when unknown.
    func mark(_ w: UsageWindow?) -> Double? {
        guard let w, !hasReset(w), let even = w.evenUsed else { return nil }
        return showUsed ? even / 100 : 1 - even / 100
    }

    func forecast(_ w: UsageWindow?) -> Forecast? { hasReset(w) ? nil : w?.forecast }

    /// nil no data; 0 fine; 1 on course to (nearly) hit the limit, or low;
    /// 2 low and running out well before the reset, or almost gone.
    func level(_ w: UsageWindow?) -> Int? {
        guard let left = left(w) else { return nil }
        let f = forecast(w)
        if left <= 5 || (left <= 25 && f.map { $0.earlyMs > $0.activeMs * 0.05 } == true) { return 2 }
        if left <= 15 || (f.map { $0.projected >= 90 } == true) { return 1 }
        return 0
    }

    func paceText(_ w: UsageWindow) -> String? {
        guard let f = forecast(w) else { return nil }
        if w.used >= 100 { return "Limit reached" }
        // A window that resets at the weekend has its last working moment at the end of Friday; after that there is nothing to forecast.
        let endsFriday = w.resetsAtMs.map { f.endsAtMs < $0 } ?? false
        if endsFriday && now >= f.endsAtMs { return nil }
        let end = endsFriday ? "the end of Friday" : "the reset"
        if let runsOut = f.runsOutAtMs {
            return "At this pace it runs out \(Fmt.when(runsOut, now: now)), \(Fmt.duration(f.endsAtMs - runsOut)) before \(end)"
        }
        return "At this pace: about \(Int(f.projected.rounded()))% used by \(end)"
    }

    func resetText(_ resetsAtMs: Double?) -> String? {
        guard let reset = resetsAtMs else { return nil }
        if reset <= now { return "reset \(Fmt.when(reset, now: now))" }
        return "resets \(Fmt.when(reset, now: now)), in \(Fmt.duration(reset - now))"
    }

    var updatedText: String {
        let age = now - reading.fetchedAtMs
        return age < 60000 ? "Updated just now" : "Updated \(Fmt.duration(age)) ago"
    }

    var liveErrorText: String? {
        switch reading.liveError {
        case .loginExpired?:
            let when = reading.loginExpiresAtMs.map { "expired " + Fmt.when($0, now: now) } ?? "has expired"
            return "Live updates paused: Claude Code's login \(when). Open Claude Code to renew it."
        case .noLogin?: return "Live updates off: Claude Code isn't signed in on this Mac."
        case .slowDown?: return "Anthropic asked to check less often; trying again later."
        case .offline?: return "Couldn't reach Anthropic; trying again in a few minutes."
        case .failed?: return "Anthropic's usage check failed; trying again in a few minutes."
        case .unexpected?: return "Anthropic's answer has changed shape; the app needs an update."
        case nil: return nil
        }
    }
}

enum Fmt {
    static func percent(_ value: Double?) -> String { value.map { "\(Int($0.rounded()))%" } ?? "–" }

    static func duration(_ ms: Double) -> String {
        var minutes = max(1, Int((ms / 60000).rounded()))
        let days = minutes / 1440
        minutes -= days * 1440
        let hours = minutes / 60
        minutes -= hours * 60
        if days > 0 { return "\(days) d \(hours) h" }
        if hours > 0 { return "\(hours) h \(minutes) min" }
        return "\(minutes) min"
    }

    static func when(_ ms: Double, now: Double) -> String {
        // Reset times arrive a fraction of a second early (10:59:59.69); show the minute they mean.
        let date = Date(timeIntervalSince1970: (ms / 60000).rounded() * 60)
        let time = DateFormatter.localizedString(from: date, dateStyle: .none, timeStyle: .short)
        let calendar = Calendar.current
        let today = Date(timeIntervalSince1970: now / 1000)
        if calendar.isDate(date, inSameDayAs: today) { return "today " + time }
        if let tomorrow = calendar.date(byAdding: .day, value: 1, to: today), calendar.isDate(date, inSameDayAs: tomorrow) {
            return "tomorrow " + time
        }
        let day = DateFormatter()
        day.setLocalizedDateFormatFromTemplate("EEE d MMM")
        return day.string(from: date) + ", " + time
    }
}
