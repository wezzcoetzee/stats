# Architecture

Stats is a macOS menu bar app that shows one user the CPU and memory use of their Mac and lets them quit busy processes. It is a single process in Swift and AppKit with no server, no third-party dependencies and no stored history. Features, install and build are in the [README](README.md); behaviour, cost, data sources and the file layout are in [How Stats works](docs/how-it-works.md). This page covers how the parts and threads fit together and the rules a change must keep.

## Topology

```mermaid
flowchart LR
    subgraph app["Stats process"]
        controller["Controller<br/>(main thread)"]
        label["MenuBarLabel"]
        view["StatsView + Model"]
        procs["AsyncProcessSampler<br/>(serial queue)"]
        sensors["SensorSampler<br/>(own thread)"]
    end
    kernel["Mach and sysctl"]
    ps["/bin/ps"]
    private["IOHID, IOReport<br/>(private APIs)"]
    macos["NSRunningApplication, signals"]

    controller -->|"reads CPU and memory"| kernel
    controller -->|"sets the two figures"| label
    controller -->|"records samples"| view
    controller -->|"requests while popover is open"| procs
    controller -->|"requests while popover is open"| sensors
    procs -->|"spawns and parses"| ps
    sensors -->|"temperature, frequency"| private
    view -->|"quit, force quit, show"| macos
```

- **Controller** ([App.swift](Sources/Stats/App.swift)): owns the status item, popover, 2s timer and every sampler.
- **MenuBarLabel** ([MenuBarLabel.swift](Sources/Stats/MenuBarLabel.swift)): draws the two menu bar rows.
- **StatsView + Model** ([StatsView.swift](Sources/Stats/StatsView.swift), [ViewModel.swift](Sources/Stats/ViewModel.swift)): the popover, its history and rows, and the quit flow.
- **AsyncProcessSampler** ([Processes.swift](Sources/Stats/Processes.swift)): runs `ps` off the main thread.
- **SensorSampler** ([Sensors.swift](Sources/Stats/Sensors.swift)): reads sensors off the main thread, through the declarations in [CPrivate](Sources/CPrivate/include/CPrivate.h).

`stats --snapshot` is a second entry point ([Snapshot.swift](Sources/Stats/Snapshot.swift)): it uses the same samplers and view, blocks while sampling, writes a PNG and exits without a `Controller`.

## Main flow

CPU and memory are sampled all the time, so the graph already has history when the popover opens. Processes and sensors are sampled only while it is open.

```mermaid
sequenceDiagram
    participant C as Controller (main)
    participant V as StatsView
    participant P as Process queue
    participant S as Sensor thread

    loop every 2s while displays are awake
        C->>C: read CPU ticks and memory
        C->>V: record sample (repaints only if visible)
    end
    Note over C: status item clicked
    C->>P: sample
    C->>S: start
    C->>V: show popover
    P-->>V: busiest processes
    loop at 0.5s, at 1s, then every timer tick
        C->>P: sample (dropped if one is in flight)
        C->>S: finish, then start the next
        C->>V: previous sensor readings
        P-->>V: busiest processes
    end
    Note over C: popover closes
    C->>P: discard
    C->>V: clear rows, readings and elements
```

Sensor readings are one request behind: `finish` collects what the last `start` asked for. Process results are delivered to the main thread when the run ends.

## Boundaries and constraints

| Rule | If broken |
|---|---|
| While the popover is closed, run no `ps` or sensor samples, and keep no process rows, app icons or readings | The background CPU and memory [cost](docs/how-it-works.md#cost) goes up |
| Keep `ps` and sensor reads off the main thread | The popover opens late and stalls on each tick |
| A sample recorded while closed doesn't repaint, and opening marks the view for redraw | A closed popover repaints every tick, or opens showing an old graph |
| Sensor objects stay on the sensor thread, and `ProcessSampler` inside `AsyncProcessSampler` stays on its queue | Data races that the compiler can't catch, since the hand-offs are `@unchecked Sendable` |
| `discard` must invalidate results still in flight | Rows from the last visit appear after closing or reopening |
| A sensor that can't be set up reads nil, and the popover leaves it out | Macs without that sensor can't use the app properly |
| An app that refuses to quit is never signalled instead, unless it is background-only | The signal kills it without its save prompt |
| Only the user's own processes can be quit, never `loginwindow` or `launchd` | Quitting those two ends the session |
| Every quit goes through `StatsView.quitProcess`, which checks who may be quit; `Processes.quit` doesn't | A new caller of `Processes.quit` skips that check |
| Rows don't reorder under the pointer, and a click checks the pid it went down on | A click quits a process that moved into that spot |
| Run `ps` with `LC_ALL=C`, and keep the command name as the last column | Comma decimals or names with spaces break parsing |
| Round CPU percentages once, in `CpuUsage.percents()` | System plus user stops matching the total shown |
| Build the app with [bundle.sh](scripts/bundle.sh), which stamps the SDK version | AppKit draws its older compatibility look |

## Key decisions

| Chosen | Instead of | Why |
|---|---|---|
| One `drawRect:` view for the popover | A view tree with a layout engine | No view tree or layout to run, which keeps it cheap |
| `/bin/ps` for processes | Reading per-process stats from the kernel directly | Without root the kernel refuses them for other users' processes, which are often the busiest. `ps` is setuid root |
| CPU time deltas between `ps` runs | `ps`'s `%cpu` | `%cpu` is a decaying average over up to a minute, so it reacts slowly |
| Asking apps to quit through `NSRunningApplication` | Signals for everything | Apps run their own quit path, including save prompts |
| Reading the login item state from `SMAppService` | Storing a setting in the app | It can't disagree with System Settings |

## Build and release

Pull requests run the tests, except ones that only change docs, and `v*` tags publish a DMG and zip, both through shared workflows in `wezzcoetzee/.github` ([ci.yml](.github/workflows/ci.yml), [release.yml](.github/workflows/release.yml)). Commands are in the [README](README.md#build).
