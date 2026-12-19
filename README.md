# Claude Usage Bar

How much of your Claude plan is left, in the macOS menu bar and the Windows tray.

![The menu-bar item and its panel on macOS](macos/docs/panel.png)

**S** is the 5-hour session, **W** the weekly limit. It is a port of the
[Claude Usage panel widget for KDE Plasma](https://github.com/Prathameshppawar/plasma-panel-widgets/tree/main/claude-usage)
and does the same arithmetic.

## What it shows

- **Two bars, S and W**, with the percentage left (or used).
- **A mark on each bar**: where you would be if you used it evenly until the reset. A bar short of the mark
  (in the "% left" view) means you are using it faster than the clock.
- **Weekends are left out of the weekly pace.** Only weekday time (Mon 00:00 to Fri 24:00, your time zone)
  counts as elapsed, so an idle weekend doesn't make the pace look slower, and a reset on Saturday evening
  ends the pace at the end of Friday. The 5-hour session uses plain clock time.
- **Colour is the forecast**, not the raw number: orange = on course to (nearly) hit the limit, or 15% or
  less left; red = 25% or less left and running out well before the reset, or 5% or less left.
- **Dimmed** numbers are more than 15 minutes old; the panel says why.
- **Details**: reset times, the forecast ("At this pace: about 70% used by the end of Friday", or "it runs out
  Thu 17 Dec, 6:00 PM, 1 d 6 h before the end of Friday"), extra per-model weekly limits and the data's age.
- **Switch between % left and % used.**

It needs Claude Code signed in with a Claude subscription (Pro or Max) on the same computer.

## Install on macOS

macOS 13 (Ventura) or later, Apple silicon or Intel.

1. Download `ClaudeUsageBar-<version>-macos.zip` from [Releases](https://github.com/Prathameshppawar/claude-usage-bar/releases)
   and unzip it.
2. Move **Claude Usage Bar.app** to Applications.
3. Open it. The app isn't signed with an Apple Developer ID or notarized, so the first time macOS blocks it.
   Either:
   - right-click (or Control-click) the app, choose **Open**, then **Open** again in the dialog
     (on macOS 15 and later: try to open it once, then go to System Settings > Privacy & Security and click
     **Open Anyway**), or
   - remove the download quarantine in Terminal:
     ```sh
     xattr -dr com.apple.quarantine "/Applications/Claude Usage Bar.app"
     ```
4. The item appears in the menu bar: `S 69% ▬ W 94% ▬`. Click it for the details. Tick **Launch at login** there
   to start it with your Mac.

Click the item for reset times and the forecast; switch % left / % used in the panel (or click either bar).
Quit from the panel.

To build it yourself (only the Xcode command-line tools are needed), see [macos/README.md](macos/README.md).

## Install on Windows

See [windows/](windows) for the Windows tray app: how to download, install and build it. Releases carry a
Windows download next to the macOS one.

## Privacy: where the numbers come from

- It reads the usage that Claude Code saves in `~/.claude.json` (`cachedUsageUtilization`), which is fresh
  while Claude Code runs.
- When that is more than 5 minutes old, it checks Anthropic's usage endpoint (the one Claude Code's `/usage`
  uses), at most every 5 minutes, and backs off when Anthropic says to slow down.
- For that check it uses your Claude Code login token. On macOS that is the Keychain item
  `Claude Code-credentials` that Claude Code creates, read with `/usr/bin/security` (the same tool Claude Code
  uses, so macOS doesn't ask for access). The Windows app's README says where it reads it there.
- The token is sent only to `api.anthropic.com` (redirects are refused). It is never logged, stored, shown or
  renewed. Renewing it could sign Claude Code out, so when the login has expired the live check pauses until
  you open Claude Code once.
- The last answer (numbers and reset times only) and a small record of weekend use are kept in
  `~/Library/Application Support/ClaudeUsageBar/state.json` on macOS.
- Nothing else is sent anywhere. There are no analytics.
- The endpoint and Claude Code's saved copy are undocumented and could change in an update.

## Also

- [Claude Usage for KDE Plasma](https://github.com/Prathameshppawar/plasma-panel-widgets/tree/main/claude-usage),
  the original panel widget this is ported from.
