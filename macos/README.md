# Claude Usage Bar for macOS

A native Swift and SwiftUI `MenuBarExtra` app (macOS 13+). What it shows and how to install it is in the
[top-level README](../README.md).

| Menu bar, dark | Menu bar, light |
|---|---|
| ![](docs/menubar-dark.png) | ![](docs/menubar-light.png) |

(These pictures use made-up numbers, to show the orange and red forecast colours.)

## Build

Only the Xcode command-line tools are needed (`xcode-select --install`); Swift 6.1 or later.

```sh
cd macos
./build.sh 0.1.0      # dist/Claude Usage Bar.app and dist/ClaudeUsageBar-0.1.0-macos.zip (universal, ad-hoc signed)
swift test            # the pace arithmetic and weekend tracking, ported from the Plasma widget's tests
```

From the command line, without the menu bar:

```sh
".build/release/ClaudeUsageBar" --print                 # one reading as JSON (asks Anthropic only when due)
".build/release/ClaudeUsageBar" --check-now             # ask Anthropic straight away (for testing)
".build/release/ClaudeUsageBar" --snapshot /tmp/shots   # draw the item and the panel to PNGs
```

## Layout

- `Sources/UsageCore/Pace.swift`: the even-pace mark, the forecast, the run-out time and the weekend
  tracking. A line-by-line port of `usage.py` in the Plasma widget.
- `Sources/UsageCore/Source.swift`: Claude Code's saved copy, the live check (same URL, headers, 5-minute
  spacing and back-off as the Plasma widget), the Keychain read and the state file.
- `Sources/ClaudeUsageBar/`: the menu-bar item (drawn with AppKit so it follows the menu bar's light or dark
  look), the panel (always light) and Launch at login (`SMAppService`).

## Differences from the Plasma widget

- **Click opens the panel** instead of toggling: a macOS menu-bar item has no hover tooltip, so the details
  live in the panel. Switch % left / % used there (the segmented control, or click either bar). The choice is
  remembered.
- **Token**: read from the macOS Keychain (`Claude Code-credentials`), falling back to
  `~/.claude/.credentials.json` like Claude Code itself. If you run Claude Code with `CLAUDE_CONFIG_DIR`, its
  Keychain item has a different name and the app won't find it; the saved copy in `.claude.json` still works.
- **State file**: `~/Library/Application Support/ClaudeUsageBar/state.json` instead of
  `~/.cache/claude-usage-widget/state.json`. It only holds numbers.
- **User-Agent** of the live check is `claude-usage-bar-macos/<version>`; everything else in the request is
  the same.
- **Redirects are refused**, so the token can't follow one away from `api.anthropic.com`.
