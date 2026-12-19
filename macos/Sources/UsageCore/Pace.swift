import Foundation

// The pace arithmetic, ported from the Plasma widget's usage.py.
//
// The weekly window's pace counts weekday time only (Mon 00:00 to Fri 24:00, local time zone): an idle
// weekend is not "elapsed". The 5-hour session counts plain clock time. Days are walked as local
// calendar days, so a 23 or 25 hour day (daylight saving) is counted as it really was.
// All times are epoch milliseconds.

public let sessionMs: Double = 5 * 3600 * 1000
public let weekMs: Double = 7 * 86400 * 1000
/// Reset times this close are the same window (the API's are slightly off).
let sameResetMs: Double = 10 * 60 * 1000
/// No forecast in the first tenth of the window, where it is noise.
let minElapsed = 0.1

public struct Forecast: Codable, Equatable, Sendable {
    /// Percent used at the reset (or the end of Friday) if the current pace holds.
    public var projected: Double
    /// When it runs out at this pace; nil when it lasts.
    public var runsOutAtMs: Double?
    /// Counting time between running out and the end.
    public var earlyMs: Double
    /// Counting time in the whole window.
    public var activeMs: Double
    /// The last moment of counting time: the reset, or the end of Friday for a weekend reset.
    public var endsAtMs: Double
}

public struct Clock: Sendable {
    public var calendar: Calendar

    public init(timeZone: TimeZone = .current) {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = timeZone
        self.calendar = calendar
    }

    func date(_ ms: Double) -> Date { Date(timeIntervalSince1970: ms / 1000) }
    func ms(_ date: Date) -> Double { (date.timeIntervalSince1970 * 1000).rounded() }

    /// Local midnight starting the day that contains ms.
    func dayStart(_ ms: Double) -> Double { self.ms(calendar.startOfDay(for: date(ms))) }

    /// Local midnight starting the next day. 36 hours on is always inside the next day, whatever its length.
    func nextDay(_ dayStart: Double) -> Double { self.dayStart(dayStart + 36 * 3600 * 1000) }

    func isWeekday(_ ms: Double) -> Bool {
        let weekday = calendar.component(.weekday, from: date(ms))  // 1 = Sunday, 7 = Saturday
        return weekday != 1 && weekday != 7
    }

    /// Milliseconds between a and b that count: weekday time, or all of it when weekdays is false.
    public func activeMs(_ a: Double, _ b: Double, weekdays: Bool) -> Double {
        if b <= a { return 0 }
        if !weekdays { return b - a }
        var total: Double = 0
        var day = dayStart(a)
        while day < b {
            let next = nextDay(day)
            if isWeekday(day) {
                total += max(0, min(b, next) - max(a, day))
            }
            day = next
        }
        return total
    }

    /// The moment when ms more counting time has passed after t, skipping weekends.
    public func addActiveMs(_ t: Double, _ ms: Double, weekdays: Bool) -> Double {
        if !weekdays { return t + ms }
        var left = ms
        var day = dayStart(t)
        while true {
            let next = nextDay(day)
            if isWeekday(day) {
                let begin = max(t, day)
                let room = next - begin
                if left <= room { return begin + left }
                left -= max(0, room)
            }
            day = next
        }
    }

    /// The last moment of counting time before the reset (a Saturday reset: Saturday 00:00).
    public func endsAtMs(_ reset: Double, weekdays: Bool) -> Double {
        if !weekdays { return reset }
        var t = reset
        while true {
            let day = dayStart(t - 1)
            if isWeekday(day) { return t }
            t = day
        }
    }

    /// (evenUsed, forecast) for one window, or (nil, nil) once it has reset or when unknown.
    ///
    /// evenUsed: percent used if usage were spread evenly over the counting time, starting from what
    /// was already used at weekends (weekendUsed). forecast: where the average weekday pace leads.
    public func pace(used: Double?, resetsAt: Double?, lengthMs: Double, weekdays: Bool,
                     weekendUsed: Double, now: Double) -> (even: Double?, forecast: Forecast?) {
        guard let used, let resetsAt, resetsAt > now else { return (nil, nil) }
        let start = resetsAt - lengthMs
        let total = activeMs(start, resetsAt, weekdays: weekdays)
        if total <= 0 { return (nil, nil) }
        let w = weekdays ? min(max(weekendUsed, 0), 100) : 0
        let elapsed = activeMs(start, min(now, resetsAt), weekdays: weekdays)
        let even = w + (100 - w) * elapsed / total
        if elapsed / total < minElapsed { return (even, nil) }
        let rate = max(0, used - w) / elapsed  // percent per counting millisecond
        let projected = used + rate * (total - elapsed)
        var runsOut: Double? = nil
        if used >= 100 {
            runsOut = now
        } else if projected > 100 {
            runsOut = addActiveMs(now, (100 - used) / rate, weekdays: weekdays)
        }
        return (even, Forecast(
            projected: projected,
            runsOutAtMs: runsOut,
            earlyMs: runsOut.map { activeMs($0, resetsAt, weekdays: weekdays) } ?? 0,
            activeMs: total,
            endsAtMs: endsAtMs(resetsAt, weekdays: weekdays)
        ))
    }

    /// Percent of the weekly figure that was used on weekends; keeps its record in state.weekly.
    ///
    /// The reading alone can't say when the use happened, so each new reading's increase is split by
    /// how much of the time since the previous reading was weekend. With no record at all (first run,
    /// mid window) the past is unknown: start at 0 and don't split. Returns (weekendUsed, changed).
    public func trackWeekend(_ state: inout State, used: Double?, resetsAt: Double?, fetchedAt: Double?) -> (Double, Bool) {
        guard let used, let reset = resetsAt, let fetchedAt else { return (0, false) }
        let record: WeeklyRecord
        if let old = state.weekly {
            var at = old.atMs, before = old.used, weekend = old.weekendUsed ?? 0
            let newWindow = abs(reset - old.resetsAtMs) > sameResetMs
            if newWindow {  // everything since it began counts, split the same way
                at = reset - weekMs; before = 0; weekend = 0
            }
            weekend = min(max(weekend, 0), before)
            if fetchedAt <= at {
                return (newWindow ? 0 : weekend, false)  // nothing newer than the record
            }
            if used >= before {
                let weekendShare = 1 - activeMs(at, fetchedAt, weekdays: true) / (fetchedAt - at)
                weekend += (used - before) * weekendShare
            }
            // A figure that went down: take it as it is and keep the weekend part within it.
            weekend = min(weekend, used)
            record = WeeklyRecord(resetsAtMs: reset, atMs: fetchedAt, used: used, weekendUsed: weekend)
        } else {
            record = WeeklyRecord(resetsAtMs: reset, atMs: fetchedAt, used: used, weekendUsed: 0)
        }
        let changed = state.weekly != record
        state.weekly = record
        return (record.weekendUsed ?? 0, changed)
    }
}
