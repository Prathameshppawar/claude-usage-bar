# Claude Usage Bar for Windows

A small tray app that shows how much of your Claude plan is left: **S** = 5-hour session (top bar),
**W** = weekly (bottom bar). A port of the KDE Plasma panel widget `claude-usage`, with the same numbers
and the same pace arithmetic.

- **Tray icon**: two tiny bars, session on top, weekly below. The upright line on each bar is the
  **even-pace mark**: where you would be if you used the plan evenly until the reset. A bar short of the
  mark (in the default % left view) means you are using it faster than the clock.
- **Weekends are left out of the weekly pace.** Only weekday time (Mon 00:00 to Fri 24:00, your time zone)
  counts as elapsed, so an idle weekend doesn't make the pace look slower, and a reset on Saturday evening
  ends the pace at the end of Friday. Whatever was used during weekend time is the starting point of the
  mark, not part of the pace. The 5-hour session uses plain clock time.
- **Colour** is the forecast, not the raw number: **orange** = on course to (nearly) hit the limit, or 15%
  or less left; **red** = 25% or less left and running out well before the reset, or 5% or less left;
  blue otherwise.
- **Faded** icon: the numbers are more than 15 minutes old; the tooltip and the details say why.
- **Hover** for the figures and reset times (Windows keeps tray tooltips short).
- **Click** the icon to switch between % left and % used.
- **Double-click**, or right-click > **Show details**, for the details popup: both windows with their bars,
  reset times, the forecast ("At this pace: about 70% used by the end of Friday", or "At this pace it runs
  out Thu 17 Dec, 6:00 PM, 1 d 6 h before the end of Friday"), any per-model weekly limits, and the age
  of the data. Click it, press Esc or click elsewhere to close it.
- Right-click menu: **Show details**, **Show % used**, **Start with Windows**, **Quit**.

## Install

1. Download `claude-usage-bar.exe` from the latest `win-v*` release
   ([Releases](https://github.com/Prathameshppawar/claude-usage-bar/releases)).
2. Put it somewhere that stays, e.g. `%LOCALAPPDATA%\Programs\ClaudeUsageBar\claude-usage-bar.exe`.
3. Double-click it. The icon appears in the tray; if Windows hides it under the `^` overflow, drag it onto
   the taskbar, or turn it on in Settings > Personalisation > Taskbar > Other system tray icons.
4. To start it at sign-in, right-click the icon and tick **Start with Windows**. That writes one value,
   `ClaudeUsageBar`, under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`; untick it to remove it.

No installer, no admin rights, no runtime to install. One copy runs at a time.

Remove: untick Start with Windows, Quit, delete the exe and `%LOCALAPPDATA%\claude-usage-bar`.

### SmartScreen

The exe is not code-signed, so the first time you run it Windows SmartScreen may say "Windows protected
your PC". Click **More info**, then **Run anyway**. If you'd rather check it first: each release has a
`claude-usage-bar.exe.sha256`; compare with `Get-FileHash .\claude-usage-bar.exe` in PowerShell. The exe
is built from this folder by the `Windows` GitHub Actions workflow, and you can build it yourself:

```powershell
cd windows
cargo build --release   # target\release\claude-usage-bar.exe
```

## Where the numbers come from

The app uses the newest of:

1. Claude Code's own saved copy: `cachedUsageUtilization` in `%USERPROFILE%\.claude.json`, fresh while
   Claude Code runs.
2. A live check of Anthropic's usage endpoint (the one Claude Code's `/usage` calls), only when (1) is more
   than 5 minutes old and at most every 5 minutes. It waits 15 to 60 minutes when Anthropic says to slow down
   (HTTP 429, honouring `Retry-After`) and 15 minutes when it refuses the login.

It re-reads every 30 seconds. With `CLAUDE_CONFIG_DIR` set, both Claude Code files are read from that
folder instead, as Claude Code does.

## Privacy

- The live check uses Claude Code's login token from `%USERPROFILE%\.claude\.credentials.json`
  (`claudeAiOauth.accessToken`), which is where Claude Code keeps it on Windows. The app only **reads**
  that file. If it is missing, or the login has expired, the app shows Claude Code's saved numbers and
  says live updates are off or paused; open Claude Code once to sign in again.
- The token is sent **only** to `https://api.anthropic.com/api/oauth/usage`, over Windows' own TLS.
  Redirects are not followed, so it can't be carried anywhere else.
- The token is **never** logged, stored, shown or renewed. Renewing it could sign Claude Code out, so the
  app waits for Claude Code to do that.
- The app keeps two small files in `%LOCALAPPDATA%\claude-usage-bar\`: `state.json` (the last answer,
  numbers and reset times only, plus a small record of how much of the weekly figure was used at weekends)
  and `settings.json` (% left or % used).
- Nothing else is sent anywhere. There is no telemetry and no update check.

Limits: Claude Code's login lasts a few hours after it last ran; after that live checks pause until you
open Claude Code once. Both sources are internal to Claude Code and could change in an update.

## Differences from the Plasma widget

- The tray icon shows bars only; the percentages are in the tooltip and the details popup (a 16-pixel tray
  icon has no room for legible numbers).
- Hovering shows a short tooltip (Windows cuts tray tooltips at 127 characters); the full text the Plasma
  tooltip shows is in the details popup, opened by double-click or the menu.
- Old numbers fade the whole icon rather than dimming the text.
- The state file lives in `%LOCALAPPDATA%\claude-usage-bar\` instead of `~/.cache/claude-usage-widget/`.
- Adds Start with Windows and Quit; there is no `--check-now` option.

## Development

All the arithmetic and text is platform-independent Rust in `src/` (`pace.rs`, `usage.rs`, `present.rs`,
`icon.rs`) and runs on any OS; only `src/app.rs` (tray, popup, registry) is Windows-only.

```sh
cd windows
cargo test                                          # any OS: pace, forecast, sources, display
cargo check --target x86_64-pc-windows-msvc         # the Windows code, from macOS or Linux
```

The tests are ported from the Plasma widget's `test_usage.py` and pin their time zones (Asia/Kolkata, and
Africa/Cairo for a 23-hour day), so they pass anywhere. The live check is replaced by a fake in tests:
nothing reaches the network.

CI (`.github/workflows/windows.yml`) runs fmt, clippy and the tests on `windows-latest`, builds the
release exe, starts it for a few seconds, and uploads it as an artifact. Pushing a `win-v*` tag attaches the
exe to a GitHub release.
