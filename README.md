# Stats

<img src="assets/icon.svg" width="96" alt="Stats icon">

A tiny macOS menu bar monitor. The menu bar shows CPU and memory in two small stacked rows; click it for two minutes of history, every core and the busiest processes, which you can quit from the list.

<p>
  <img src="screenshots/framed/cpu.jpg" width="49%" alt="Your Mac at a glance: the CPU tab with history, cores and the busiest processes">
  <img src="screenshots/framed/memory.jpg" width="49%" alt="Memory, the way Activity Monitor splits it: the Memory tab in light mode">
  <img src="screenshots/framed/quit.jpg" width="49%" alt="Quit what is slowing you down: the CPU tab with a process row armed to quit">
  <img src="screenshots/framed/memory-dark.jpg" width="49%" alt="17 MB, a fraction of a percent of CPU: the Memory tab in dark mode">
</p>

## Features

- **CPU:** load split into system and user, temperature, frequency, a bar per core and a 2-minute graph
- **Memory:** pressure, swap, and app, wired and compressed memory, split the way Activity Monitor does
- **Processes:** the 8 busiest by CPU or memory; click ✕ to quit one, ⌥ to force quit
- **Keyboard and VoiceOver** throughout, in light, dark and Increase Contrast
- **17 MB and 0.4% of one core.** Anything expensive only runs while the popover is open

Plain AppKit: no SwiftUI, no web view, no dependencies. [How it works](docs/how-it-works.md) covers the details, the cost next to exelban's Stats, and where the numbers come from. [Architecture](ARCHITECTURE.md) shows how the parts fit together.

## Install

Download the DMG from [Releases](https://github.com/wezzcoetzee/stats/releases) and drag Stats to Applications. It needs macOS 14 or later; temperature and frequency need Apple Silicon.

The app is not notarized, so the first launch shows "Apple could not verify Stats". Click Done, then open System Settings, Privacy & Security, and click Open Anyway next to Stats. Or clear the quarantine flag:

```sh
xattr -dr com.apple.quarantine /Applications/Stats.app
```

To start it at login, turn on Open at Login in the ⚙ menu at the bottom of the popover (Quit Stats lives there too). New menu bar items appear on the far left, which can be behind the notch; ⌘-drag it where you want it.

## Build

Needs Xcode 16+ / Swift 6.

```sh
./scripts/setup-signing.sh               # optional, once per machine: keeps the signature stable
./scripts/bundle.sh                      # build/Stats.app (debug: ./scripts/bundle.sh debug)
open build/Stats.app
swift test
```

Build through `bundle.sh` rather than `swift run`: it stamps the real SDK version into the binary, without which AppKit draws its older compatibility look.

`./scripts/screenshots.sh` regenerates the screenshots from live data.

## Release

`./scripts/release.sh 0.2.0` builds `dist/Stats-0.2.0.dmg` and `.zip`. Pushing a `v*` tag runs it in CI and attaches both to a GitHub release. CI runs `swift test` on pull requests, except ones that only change docs.
