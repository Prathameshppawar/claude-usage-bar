import Foundation
import Testing
@testable import UsageCore

// Ported from the Plasma widget's tests/test_usage.py. No network, no Keychain, fixed time zones.

let H: Double = 3600 * 1000

struct Zone {
    let clock: Clock
    init(_ id: String) { clock = Clock(timeZone: TimeZone(identifier: id)!) }

    /// Local time in this zone as epoch milliseconds.
    func at(_ y: Int, _ m: Int, _ d: Int, _ hour: Int = 0, _ minute: Int = 0) -> Double {
        let date = clock.calendar.date(from: DateComponents(year: y, month: m, day: d, hour: hour, minute: minute))!
        return (date.timeIntervalSince1970 * 1000).rounded()
    }

    func weekly(_ used: Double, _ reset: Double, _ now: Double, w: Double = 0) -> (Double?, Forecast?) {
        let r = clock.pace(used: used, resetsAt: reset, lengthMs: weekMs, weekdays: true, weekendUsed: w, now: now)
        return (r.even, r.forecast)
    }
}

func near(_ a: Double?, _ b: Double, _ tolerance: Double = 1e-6) -> Bool {
    guard let a else { return false }
    return abs(a - b) <= tolerance
}

@Suite struct PaceTests {
    let z = Zone("Asia/Kolkata")

    @Test func ownersCase() {
        // Reset Sat 19 Dec 2026 16:30; the weekend before the window (Sat 12 16:30 to Mon) does not count.
        let reset = z.at(2026, 12, 19, 16, 30), now = z.at(2026, 12, 16, 15, 14)
        let (even, f) = z.weekly(37, reset, now)
        #expect(f!.activeMs == 120 * H)
        #expect(near(z.clock.activeMs(reset - weekMs, now, weekdays: true) / H, 63.233, 0.005))
        #expect(near(f!.projected, 70.2, 0.05))
        #expect(near(even, 52.69, 0.05))
        #expect(f!.runsOutAtMs == nil)
        #expect(f!.earlyMs == 0)
        #expect(f!.endsAtMs == z.at(2026, 12, 19))  // the end of Friday
    }

    @Test func wednesdayWindowWithWeekendUse() {
        let reset = z.at(2026, 12, 23, 12), now = z.at(2026, 12, 22, 12)
        let (even, f) = z.weekly(50, reset, now, w: 10)
        #expect(f!.activeMs == 120 * H)
        #expect(near(even, 10 + 90 * 0.8))
        #expect(near(f!.projected, 50 + 40.0 / 96 * 24))
        #expect(f!.endsAtMs == reset)
    }

    @Test func weekendUseDoesNotRaiseThePace() {
        let reset = z.at(2026, 12, 23, 12), now = z.at(2026, 12, 22, 12)
        #expect(z.weekly(50, reset, now, w: 10).1!.projected < z.weekly(50, reset, now, w: 0).1!.projected)
    }

    @Test func nowOnWeekendBeforeReset() {
        let (even, f) = z.weekly(80, z.at(2026, 12, 19, 16, 30), z.at(2026, 12, 19, 12))
        #expect(near(even, 100))
        #expect(near(f!.projected, 80))
        #expect(f!.runsOutAtMs == nil)
        #expect(f!.earlyMs == 0)
    }

    @Test func weekendInTheMiddleFreezesTheClock() {
        let reset = z.at(2026, 12, 23, 12)
        #expect(near(z.weekly(40, reset, z.at(2026, 12, 19, 0, 1)).0, z.weekly(40, reset, z.at(2026, 12, 20, 12)).0!, 0.001))
    }

    @Test func afterResetThereIsNothing() {
        let reset = z.at(2026, 12, 19, 16, 30)
        #expect(z.weekly(90, reset, z.at(2026, 12, 20, 10)).0 == nil)
        #expect(z.weekly(90, reset, z.at(2026, 12, 20, 10)).1 == nil)
        #expect(z.weekly(90, reset, reset).1 == nil)
    }

    @Test func runOutSkipsTheWeekend() {
        let reset = z.at(2026, 12, 23, 12), now = z.at(2026, 12, 18, 18)
        let f = z.weekly(60, reset, now).1!
        #expect(near(f.projected, 60 + 60.0 / 54 * 66))
        #expect(near(f.runsOutAtMs, z.at(2026, 12, 22, 6), 5))
        #expect(near(f.earlyMs, 30 * H, 5))
    }

    @Test func runOutBeforeASaturdayReset() {
        let reset = z.at(2026, 12, 19, 16, 30), now = z.at(2026, 12, 17, 12)
        let f = z.weekly(90, reset, now).1!
        #expect(near(f.runsOutAtMs, now + 9.333333 * H, 5000))
        #expect(near(f.earlyMs, (120 - 84 - 9.333333) * H, 5000))
    }

    @Test func used100() {
        let reset = z.at(2026, 12, 19, 16, 30), now = z.at(2026, 12, 17, 12)
        let f = z.weekly(100, reset, now).1!
        #expect(f.runsOutAtMs == now)
        #expect(f.earlyMs == z.clock.activeMs(now, reset, weekdays: true))
    }

    @Test func used100DuringAWeekend() {
        let reset = z.at(2026, 12, 23, 12), now = z.at(2026, 12, 20, 12)
        let f = z.weekly(100, reset, now, w: 30).1!
        #expect(f.runsOutAtMs == now)
        #expect(f.earlyMs == 60 * H)
    }

    @Test func noForecastInTheFirstTenth() {
        let reset = z.at(2026, 12, 23, 12)
        #expect(z.weekly(5, reset, z.at(2026, 12, 17, 0)).1 != nil)
        let (even, f) = z.weekly(5, reset, z.at(2026, 12, 16, 23))
        #expect(f == nil)
        #expect(near(even, 11.0 / 120 * 100))
    }

    @Test func unknownInputs() {
        #expect(z.clock.pace(used: nil, resetsAt: 1, lengthMs: 1, weekdays: true, weekendUsed: 0, now: 0).forecast == nil)
        #expect(z.clock.pace(used: 10, resetsAt: nil, lengthMs: 1, weekdays: true, weekendUsed: 0, now: 0).even == nil)
    }

    @Test func sessionUsesPlainClockTime() {
        let reset = z.at(2026, 12, 19, 16, 30), now = reset - 2 * H
        let r = z.clock.pace(used: 80, resetsAt: reset, lengthMs: sessionMs, weekdays: false, weekendUsed: 99, now: now)
        #expect(near(r.even, 60))
        #expect(near(r.forecast!.projected, 80 + 80.0 / 3 * 2))
        #expect(r.forecast!.activeMs == sessionMs)
        #expect(r.forecast!.endsAtMs == reset)
        #expect(near(r.forecast!.runsOutAtMs, now + 0.75 * H, 5))
        #expect(near(r.forecast!.earlyMs, 1.25 * H, 5))
    }

    @Test func endsAt() {
        #expect(z.clock.endsAtMs(z.at(2026, 12, 19, 16, 30), weekdays: true) == z.at(2026, 12, 19))
        #expect(z.clock.endsAtMs(z.at(2026, 12, 20, 9), weekdays: true) == z.at(2026, 12, 19))
        #expect(z.clock.endsAtMs(z.at(2026, 12, 21), weekdays: true) == z.at(2026, 12, 19))
        #expect(z.clock.endsAtMs(z.at(2026, 12, 21, 8), weekdays: true) == z.at(2026, 12, 21, 8))
        #expect(z.clock.endsAtMs(z.at(2026, 12, 19, 16, 30), weekdays: false) == z.at(2026, 12, 19, 16, 30))
    }
}

@Suite struct DaylightSavingTests {
    let z = Zone("Africa/Cairo")  // Friday 24 Apr 2026 has only 23 hours here

    @Test func shortWeekday() {
        #expect(z.clock.activeMs(z.at(2026, 4, 23), z.at(2026, 4, 25), weekdays: true) == 47 * H)
        #expect(z.clock.addActiveMs(z.at(2026, 4, 23), 47 * H, weekdays: true) == z.at(2026, 4, 25))
        #expect(z.clock.activeMs(z.at(2026, 4, 25), z.at(2026, 4, 27), weekdays: true) == 0)
    }

    @Test func windowAcrossTheChange() {
        let reset = z.at(2026, 4, 29, 12), now = z.at(2026, 4, 27, 12)
        #expect(reset - weekMs == z.at(2026, 4, 22, 11))
        let (even, f) = z.weekly(30, reset, now)
        #expect(f!.activeMs == 120 * H)
        #expect(z.clock.activeMs(reset - weekMs, now, weekdays: true) == 72 * H)
        #expect(near(even, 60))
    }
}

@Suite struct TrackWeekendTests {
    let z = Zone("Asia/Kolkata")
    var reset: Double { z.at(2026, 12, 23, 12) }  // a Wednesday

    func track(_ state: inout State, _ used: Double?, _ fetchedAt: Double?, reset: Double? = nil) -> (Double, Bool) {
        z.clock.trackWeekend(&state, used: used, resetsAt: reset ?? self.reset, fetchedAt: fetchedAt)
    }

    func record(_ used: Double, _ weekend: Double?, _ when: Double, reset: Double? = nil) -> State {
        var s = State()
        s.weekly = WeeklyRecord(resetsAtMs: reset ?? self.reset, atMs: when, used: used, weekendUsed: weekend)
        return s
    }

    @Test func noRecordStartsAtZeroWithoutSplitting() {
        var s = State()
        let now = z.at(2026, 12, 21, 12)
        #expect(track(&s, 30, now) == (0, true))
        #expect(s.weekly == WeeklyRecord(resetsAtMs: reset, atMs: now, used: 30, weekendUsed: 0))
    }

    @Test func weekdayIntervalAddsNothing() {
        var s = record(10, 2, z.at(2026, 12, 17, 9))
        #expect(track(&s, 15, z.at(2026, 12, 17, 15)) == (2, true))
        #expect(s.weekly!.used == 15)
    }

    @Test func weekendIntervalAddsAll() {
        var s = record(10, 2, z.at(2026, 12, 19, 8))
        let (w, changed) = track(&s, 15, z.at(2026, 12, 20, 20))
        #expect(changed)
        #expect(near(w, 7))
    }

    @Test func mixedIntervalIsSplit() {
        var s = record(10, 0, z.at(2026, 12, 18, 12))
        #expect(near(track(&s, 20, z.at(2026, 12, 19, 12)).0, 5))
    }

    @Test func intervalAcrossAWholeWeekend() {
        var s = record(10, 0, z.at(2026, 12, 18, 18))
        #expect(near(track(&s, 20, z.at(2026, 12, 21, 6)).0, 8))
    }

    @Test func noNewerReadingChangesNothing() {
        var s = record(10, 2, z.at(2026, 12, 19, 8))
        let saved = s
        #expect(track(&s, 10, z.at(2026, 12, 19, 8)) == (2, false))
        #expect(track(&s, 12, z.at(2026, 12, 19, 7)) == (2, false))
        #expect(s == saved)
    }

    @Test func newerReadingWithTheSameFigureMovesTheTimeOnly() {
        var s = record(10, 2, z.at(2026, 12, 17, 8))
        #expect(track(&s, 10, z.at(2026, 12, 17, 9)) == (2, true))
        #expect(s.weekly!.atMs == z.at(2026, 12, 17, 9))
    }

    @Test func figureGoesDown() {
        var s = record(40, 25, z.at(2026, 12, 19, 8))
        #expect(track(&s, 20, z.at(2026, 12, 19, 9)) == (20, true))
        #expect(s.weekly!.used == 20)
        #expect(near(track(&s, 24, z.at(2026, 12, 19, 10)).0, 24))
    }

    @Test func figureGoesDownBelowTheWeekendPartOnlyWhenNeeded() {
        var s = record(40, 5, z.at(2026, 12, 19, 8))
        #expect(track(&s, 30, z.at(2026, 12, 19, 9)).0 == 5)
    }

    @Test func newWindowCountsFromItsStart() {
        let oldReset = z.at(2026, 12, 16, 12), newReset = z.at(2026, 12, 23, 12)
        var s = record(70, 30, z.at(2026, 12, 16, 11), reset: oldReset)
        let (w, changed) = track(&s, 20, z.at(2026, 12, 18, 12), reset: newReset)
        #expect(changed)
        #expect(w == 0)
        #expect(s.weekly!.resetsAtMs == newReset)
    }

    @Test func newWindowSplitStartsAtItsStart() {
        let oldReset = z.at(2026, 12, 12, 16, 30), newReset = z.at(2026, 12, 19, 16, 30)
        var s = record(60, 20, z.at(2026, 12, 12, 16), reset: oldReset)
        #expect(near(track(&s, 4, z.at(2026, 12, 14, 9), reset: newReset).0, 4 * 31.5 / 40.5))
    }

    @Test func resetTimeWobbleIsTheSameWindow() {
        var s = record(10, 2, z.at(2026, 12, 17, 8))
        #expect(track(&s, 12, z.at(2026, 12, 17, 9), reset: reset - 5 * 60000).0 == 2)
        #expect(s.weekly!.resetsAtMs == reset - 5 * 60000)
    }

    @Test func moreThanTenMinutesIsANewWindow() {
        var s = record(50, 20, z.at(2026, 12, 17, 8))
        #expect(track(&s, 3, z.at(2026, 12, 17, 9), reset: reset + 11 * 60000).0 == 0)
    }

    @Test func brokenRecordsCountAsNone() throws {
        for bad in [#"{"weekly": "x"}"#, #"{"weekly": {}}"#, #"{"weekly": {"resetsAtMs": null, "atMs": "1", "used": 3}}"#, #"{"weekly": []}"#] {
            var s = try JSONDecoder().decode(State.self, from: Data(bad.utf8))
            #expect(track(&s, 12, z.at(2026, 12, 17, 9)) == (0, true))
            #expect(s.weekly!.used == 12)
        }
    }

    @Test func missingWeekendFigureIsZero() {
        var s = record(10, nil, z.at(2026, 12, 17, 8))
        #expect(track(&s, 12, z.at(2026, 12, 17, 9)).0 == 0)
    }

    @Test func missingReadingFields() {
        var s = State()
        #expect(z.clock.trackWeekend(&s, used: nil, resetsAt: reset, fetchedAt: 1) == (0, false))
        #expect(z.clock.trackWeekend(&s, used: 5, resetsAt: nil, fetchedAt: 1) == (0, false))
        #expect(z.clock.trackWeekend(&s, used: 5, resetsAt: reset, fetchedAt: nil) == (0, false))
        #expect(s == State())
    }
}

/// Runs read() against a temporary folder; the live check is replaced so nothing reaches the network.
@Suite struct ReadTests {
    let z = Zone("Asia/Kolkata")
    let dir: URL
    let source: UsageSource

    init() throws {
        dir = FileManager.default.temporaryDirectory.appendingPathComponent("claude-usage-bar-tests-" + UUID().uuidString)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        source = UsageSource()
        source.clock = z.clock
        source.configPath = dir.appendingPathComponent(".claude.json")
        source.statePath = dir.appendingPathComponent("state/state.json")
        source.checkLive = { _, _ in Issue.record("live check"); return nil }
    }

    func iso(_ ms: Double) -> String {
        let f = ISO8601DateFormatter()
        f.timeZone = z.clock.calendar.timeZone
        return f.string(from: Date(timeIntervalSince1970: ms / 1000))
    }

    func savedCopy(_ fetchedAt: Double, weekly: Double, weeklyReset: Double, sessionReset: Double? = nil, extra: [String: Any] = [:]) throws {
        var body: [String: Any] = [
            "five_hour": ["utilization": 20, "resets_at": iso(sessionReset ?? fetchedAt + 3 * H)],
            "seven_day": ["utilization": weekly, "resets_at": iso(weeklyReset)],
        ]
        body.merge(extra) { $1 }
        let object: [String: Any] = ["cachedUsageUtilization": ["fetchedAtMs": fetchedAt, "utilization": body]]
        try JSONSerialization.data(withJSONObject: object).write(to: source.configPath)
    }

    func run(_ now: Double) -> Reading? {
        source.now = { now }
        return source.read()
    }

    @Test func ownersCaseEndToEnd() throws {
        let now = z.at(2026, 12, 16, 15, 14), reset = z.at(2026, 12, 19, 16, 30)
        try savedCopy(now - 1000, weekly: 37, weeklyReset: reset)
        let out = try #require(run(now))
        #expect(near(out.weekly!.evenUsed, 52.69, 0.05))
        #expect(near(out.weekly!.forecast!.projected, 70.2, 0.05))
        #expect(out.weekly!.forecast!.endsAtMs == z.at(2026, 12, 19))
        #expect(near(out.session!.evenUsed, 40, 0.05))
        #expect(source.readState().weekly!.weekendUsed == 0)
    }

    @Test func weekendUseIsRememberedBetweenRuns() throws {
        let reset = z.at(2026, 12, 23, 12)
        try savedCopy(z.at(2026, 12, 18, 12), weekly: 10, weeklyReset: reset)
        _ = run(z.at(2026, 12, 18, 12))
        try savedCopy(z.at(2026, 12, 20, 12), weekly: 25, weeklyReset: reset)
        let out = run(z.at(2026, 12, 20, 12))!
        #expect(near(source.readState().weekly!.weekendUsed, 15 * 0.75))
        #expect(out.weekly!.evenUsed! > 10)
    }

    @Test func sundayRightAfterTheReset() throws {
        let reset = z.at(2026, 12, 19, 16, 30), now = z.at(2026, 12, 20, 10)
        try savedCopy(now - 1000, weekly: 90, weeklyReset: reset, sessionReset: reset)
        let out = run(now)!
        #expect(out.weekly!.evenUsed == nil)
        #expect(out.weekly!.forecast == nil)
        #expect(out.session!.forecast == nil)
    }

    @Test func scopedLimits() throws {
        let now = z.at(2026, 12, 17, 12), reset = z.at(2026, 12, 19, 16, 30)
        try savedCopy(now - 1000, weekly: 40, weeklyReset: reset, extra: ["limits": [
            ["kind": "weekly_scoped", "scope": ["model": ["display_name": "Fable"]], "percent": 50, "resets_at": NSNull()],
            ["kind": "session", "percent": 3],
        ]])
        #expect(run(now)!.scoped == [ScopedLimit(name: "Fable", used: 50, resetsAtMs: nil)])
    }

    @Test func oldNumbersAskAnthropicOnceThenWait() throws {
        let now = z.at(2026, 12, 17, 12)
        try savedCopy(now - 10 * 60000, weekly: 40, weeklyReset: z.at(2026, 12, 19, 16, 30))
        var calls = 0
        source.checkLive = { state, at in
            calls += 1
            state.nextAttemptMs = at + 5 * 60000
            state.liveError = "offline"
            return nil
        }
        let out = run(now)!
        #expect(calls == 1)
        #expect(out.liveError == .offline)
        _ = run(now + 60000)
        #expect(calls == 1)  // not again within 5 minutes
        _ = run(now + 5 * 60000)
        #expect(calls == 2)
    }

    @Test func fractionalResetTimes() {
        #expect(epochMs("2026-12-19T23:40:00+00:00") == 1797723600000)
        #expect(epochMs("2026-12-19T23:39:59.690000+00:00") == 1797723599690)
        #expect(epochMs("2026-12-19T23:40:00Z") == 1797723600000)
        #expect(epochMs(nil) == nil)
        #expect(epochMs("soon") == nil)
    }
}
