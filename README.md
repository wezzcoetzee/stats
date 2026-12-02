# Wisp

<img src="assets/icon.svg" width="96" alt="Wisp icon">

A small macOS menu bar monitor in Rust. The menu bar shows `CPU 12% │ MEM 61%`. Click it for a popover with two tabs (it remembers the last one):

- CPU: a big load figure (the system and user shares below it, rounded once so it's always their sum, with idle what's left; orange after 30 seconds at 90% or more, like the menu bar, with " · high for 30s" after it), uptime, CPU temperature (a thermometer and the figure, in °F where the locale isn't metric) and average frequency, a stacked 2-minute graph (system and user) with the system, user and idle split right under it in three fixed columns, values right-aligned, a bar per core (performance cores grey, efficiency cores teal, tinted like the graph, a wider gap between the two kinds, each group captioned with its average, the efficiency caption under its first bar) and the load average, labelled "Load" (its 1m, 5m and 15m values end at the same three column ends as the System, User and Idle values above)
- Memory: used of total and as a percent (the same figure as the menu bar), orange or red at warning or critical pressure, a stacked 2-minute graph (app, wired, compressed) on a 0 to total scale, a 2×2 legend in the graph's stack order (compressed and wired above app and available memory, which is free plus the file cache the system gives back, the way Activity Monitor splits it), plus memory pressure and swap (sizes of 100 GB and up in whole gigabytes). Wired is grey, so orange only ever means pressure
- Both tabs are the same height, and each lists the 8 busiest processes, by CPU or by memory, with app names and icons. CPU is a share of the whole machine, like the headline and the menu bar, and is what the process used since the previous sample (not `ps`'s minute-long average), so it reacts at once. Names are primary (secondary while a row is on its way out); app rows you can't quit draw a dimmer icon, other processes you can't quit an outline lock, and the rest a terminal symbol. The Memory figure is the process's footprint, which includes compressed memory (its tooltip and VoiceOver label say so), so a row can top the App figure. A name that doesn't fit is shortened in the middle, and hovering any row shows its full name and pid. If `ps` can't be run the table reads "No process data".

The menu bar shows the memory value in orange at warning pressure and red at critical, and the CPU value in orange once the last 30 seconds averaged 90% or more. The menu bar item stays pressed while the popover is open, and a click that closes the popover doesn't reopen it. While memory pressure isn't normal, the Memory tab's switch carries a small orange or red dot too, which VoiceOver and the tooltip describe. Orange and red text, here and in the popover, is darker in light mode so it stays readable; dots keep the system colours. The 10pt table headers and footer hints are stronger than the system's secondary text in light mode. Graph peaks at 100% keep their top line inside the well. Graph, core bar and legend fills are the system colours at 55% in light mode, 65% in dark and 85% with Increase Contrast. The Memory segment's dot only shows while you're on the CPU tab. Its percentages are padded with figure spaces to the width of "100%", so the title never shifts.

Quitting a process: hover a row and click its ✕ to quit it. The ✕ turns into a red disc with a white cross when the pointer is on it, and the click happens on mouse-up, so you can press, drag off and let go to cancel. Only ⌥ force quits: ⌥-click, ⌥⌘⌫ or VoiceOver's "Force Quit". Force quitting an app (which may hold unsaved work) from the mouse or keyboard first reads "Confirm" in red for 3 seconds, and a second ⌥-click or ⌥⌘⌫ on the same row does it (a second press within the system's double-click interval, capped at half a second, is ignored, and an armed row reads "Confirm" only while ⌥ is held, "Quit" or "Show" otherwise); other processes and VoiceOver's action go straight through. The row reads "Quit" (or "Force Quit" with ⌥ held) while armed. Apps are asked to quit the way ⌘Q would, so they can save first, and an app that refuses is never signalled instead; other processes get SIGTERM or SIGKILL. The row stays, dimmed and reading "Quitting…", until the process is gone (not merely out of the top 8; it's checked a few times a second while a quit is pending, so the row goes within about a third of a second), or "Still running" in orange after 5 seconds. A stuck app is usually waiting on a save dialog, so on its row a plain click, ⌘⌫ or VoiceOver's "Quit" brings the app forward and the armed row reads "Show"; a stuck process that isn't an app has no plain action. If the request can't be sent it reads "Couldn't quit" in orange for 3 seconds. While a row shows one of these, only ⌥ (force quit) acts on it, besides "Show". Only your own processes can be quit, and not `loginwindow` or `launchd`, which end your session. Rows you can't quit have no ✕ and keep their icon; hovering or selecting one swaps the figure for why: "System" for root's and those two, "Other user" for other users'. A row in a held list whose process has gone reads "Exited", dimmed, and its ✕ does nothing. While the pointer is over the rows the list holds still, with only the figures updating, and its order and membership update when it leaves, except when a sample shows a quit finished: the row goes at once, and the next click needs a fresh mouse move. The table refills at once rather than waiting for the next sample.

Keyboard, while the popover is open: ↑/↓ select a process (clicking a row outside its ✕ does too), shown with an accent-coloured fill (the row keeps its figure, or its reason when it can't be quit). Each tab remembers its own selection. When the selected process goes away nothing is selected, and the next ↓ lands on the row now at its place, ↑ on the one above. ⌘⌫ quits it (⌥⌘⌫ forces; either beeps when there is nothing it can do, and neither repeats while held), ⌘1 and ⌘2 switch tabs, Esc closes, ⌘Q quits Wisp. The footer reminds you of the keys that apply: "↑↓ select  ⌘⌫ quit process" at rest; with a process selected, "⌘⌫ quit  ⌥⌘⌫ force", or "⌘⌫ show  ⌥⌘⌫ force" for a stuck app, "⌥⌘⌫ force quit" while it's quitting, and nothing for a row you can't quit; "⌥ force quit" while a ✕ is armed, and "⌥ again to force quit" while an app waits for confirmation. The tab switch's tooltips say "CPU (⌘1)" and "Memory (⌘2)".

Clicking anywhere outside the popover closes it.

VoiceOver reads every figure, graph (with a summary like "CPU history, last 2 minutes: system and user, now 43%, peak 71%"), legend item (each core's load, performance cores first) and process row (↑/↓ announce the row they land on; the label adds the pid when another row has the same name, and "No selection" is announced when the selected process goes away), and process rows you can quit have "Quit" and "Force Quit" actions, named in their help (rows you can't say why, and the selected row is marked selected). Its place survives updates. It announces "Quitting Notes", "Notes quit" and "Couldn't quit Notes" as they happen. The menu bar item's label carries the CPU and memory figures, whether the CPU has been high for 30 seconds, and any memory pressure.

It uses native AppKit through [`objc2`](https://github.com/madsmtm/objc2), with no web view and no UI framework.

## Cost

Measured next to [Stats](https://github.com/exelban/stats) 3.0.23 with only its CPU and RAM modules on, on an M4 Pro:

| | Wisp | Stats |
|---|---|---|
| Memory footprint | 17 MB | 152 MB |
| CPU (30s, popover closed) | 0.4% of one core | 1.6% of one core |
| Binary | 0.6 MB | — |

How it stays cheap:

- It samples every 2s, and the timer has tolerance so macOS can group the wakeup with others. Opening the popover runs `ps` once, and adds one extra sample half a second in (which runs `ps` again and waits for it, so the per-process figures are measured over that half second and are exact at once), so the temperature and the per-process figures don't wait for the next one. Another a second in gives the frequency its second sensor sample.
- The menu bar is a text title, so it isn't redrawn as an image.
- The popover is a single view drawn in `drawRect:`, which AppKit only calls while it's on screen.
- The process list, temperature and frequency are the expensive samples. They only run while the popover is open, and off the main thread (see below). The sensor thread isn't started until the popover first opens.
- Watching for clicks outside the popover uses a global event monitor that only exists while it's open.

## How it reads the numbers

```mermaid
flowchart LR
    T[NSTimer, 2s] --> C[host_processor_info<br/>per-core ticks]
    T --> M[host_statistics64<br/>+ sysctl pressure, swap]
    C & M --> B[Menu bar title]
    C & M --> V[Popover view]
    T -->|popover open| P[/bin/ps in background<br/>read on next tick/]
    T -->|popover open| S[sensor thread<br/>IOHID temperature<br/>IOReport frequency]
    P & S --> V
```

The kernel only gives per-process stats for your own processes unless you're root, and the busiest processes are often root-owned (WindowServer, kernel_task, security agents). `/bin/ps` is setuid root, so the app runs it. Each run starts on one tick and is read on the next, so it never blocks the UI. `ps`'s %cpu is a decaying average over up to a minute, so each run also reads cumulative CPU time, and a process's load is the change since the previous run over the wall time between them (the first run after opening falls back to %cpu, but the second comes half a second later; a run less than 0.4s after the baseline is too short to measure, so it leaves the list as it is; the baseline is dropped when the popover closes).

Temperature and frequency come from private APIs, the same ones Stats and macmon use:

- **Temperature:** the average of the IOHID `PMU tdie*` sensors, one per core.
- **Frequency:** IOReport's per-core DVFS residencies, weighted by the state frequencies in the IORegistry `pmgr` tables, with idle time excluded. It's an average since the previous sample, so it appears a second after the popover opens. Both are cleared when the popover closes, so you never see the last visit's values.

A sample waits about 11ms on the sensor reads, so it runs on its own thread, which sleeps between requests. Both readings support M1 to M4 and simply don't show if unavailable.

## Install

Download the DMG from [Releases](https://github.com/wezzcoetzee/stats/releases) and drag Wisp to Applications. It needs Apple Silicon and macOS 14 or later.

Release builds are ad-hoc signed and not notarized, so the first launch shows "Apple could not verify Wisp". Click Done, then open System Settings → Privacy & Security and click Open Anyway next to Wisp. Or clear the quarantine flag:

```sh
xattr -dr com.apple.quarantine /Applications/Wisp.app
```

To start it at login, add it under System Settings → General → Login Items.

## Build & run

Needs a Rust toolchain (edition 2024, so Rust 1.85 or later).

```sh
cargo run --release              # straight from the terminal
./scripts/setup-signing.sh       # once per machine
./scripts/bundle.sh              # build and sign target/release/Wisp.app
open target/release/Wisp.app
```

The `.app` carries the icon, stays out of the Dock, and can be copied to `/Applications`.

New menu bar items appear on the far left, which on a crowded MacBook menu bar can be behind the notch. ⌘-drag the item to where you want it; the position is remembered.

To render the popover to a PNG with live data, without clicking anything:

```sh
cargo run --release -- --snapshot popover.png [--dark] [--memory] [--hover]
```

`--dark` renders in dark mode, `--memory` the Memory tab, and `--hover` puts the pointer on the ✕ of the first process you may quit, showing it armed. It takes about 15s, since it fills the graph first, and reads processes twice a second apart so their CPU is measured as in the app.

### Signing

`bundle.sh` signs the app with the hardened runtime via `scripts/sign.sh`. `setup-signing.sh` creates a self-signed "Wisp Local Signing" certificate in the login keychain. Every build signed with it gets the same designated requirement (bundle id plus certificate), so macOS treats each rebuild as the same app (Login Items and any privacy grants survive rebuilds). Without it, `sign.sh` falls back to ad-hoc signing, which ties that identity to the binary hash. Override the identity with `SIGN_IDENTITY="..."`. The certificate is only meant for local builds: other Macs still need a Developer ID signature and notarization.

### Releases

```sh
./scripts/release.sh 0.2.0       # dist/Wisp-0.2.0.zip and dist/Wisp-0.2.0.dmg
```

Pushing a `v*` tag (`git tag v0.2.0 && git push origin v0.2.0`) runs `.github/workflows/release.yml`, which builds the DMG and zip with that version on a macOS runner (ad-hoc signed, since the runner has no local identity) and attaches them to a GitHub release. Pull requests and pushes to `main` run `cargo test` and a bundle in `.github/workflows/ci.yml`.

## Layout

| File | What it does |
|---|---|
| `src/main.rs` | Status item, popover, sample timer, tab switching, click-outside-to-close, first responder |
| `src/view.rs` | The popover view: both tabs' drawing, hover, tooltips, keyboard and the quit flow, with its pending-quit timer |
| `src/cpu.rs` | CPU usage from per-core tick deltas, and the whole percents every surface shows |
| `src/memory.rs` | Memory breakdown, pressure, swap |
| `src/processes.rs` | Busiest processes via `ps` (CPU from CPU-time deltas, as a share of all logical cores), who owns them (so which may be quit), and quitting them |
| `src/sensors.rs` | CPU temperature and frequency (IOHID, IOReport), on a background thread |
| `src/sys.rs` | Mach host port, `sysctl` helpers, uptime |
| `src/snapshot.rs` | `--snapshot` PNG rendering |
| `scripts/bundle.sh` | Builds `Wisp.app` and signs it via `sign.sh` |
| `scripts/sign.sh` | Signs with the local identity and hardened runtime, or ad-hoc without it |
| `scripts/setup-signing.sh` | Creates the "Wisp Local Signing" certificate, once per machine |
| `scripts/release.sh` | Bundles, then packages the zip and DMG into `dist/` |
| `scripts/icon.sh` | Regenerates `assets/AppIcon.icns` from `assets/icon.svg` (needs `rsvg-convert`) |
| `assets/icon.svg` | Icon source; `AppIcon.icns` is committed so bundling needs no rasterizer |
| `.github/workflows/ci.yml` | `cargo test` and a bundle on pull requests and pushes to `main` |
| `.github/workflows/release.yml` | On a `v*` tag, builds the DMG and zip and attaches them to a GitHub release |
| `docs/` | HTML design mocks for the popover, features and name |
