import AppKit

private let intervalSeconds = 2.0
/// Wider timer tolerance while the popover is closed so macOS can coalesce wakeups.
private let closedTolerance = intervalSeconds * 0.25
private let openTolerance = intervalSeconds * 0.1
/// An extra sample this soon after launch, so "Collecting…" is rarely seen, and an extra
/// process and sensor refresh this soon after opening, so they don't wait for the next tick.
private let extraTickSeconds = 0.5
/// A second refresh this soon after opening: the frequency is an average between two sensor
/// samples, so it only appears with this one.
private let frequencyTickSeconds = 1.0
/// A transient popover can close on the status button's mouse-down, so the button's action,
/// which comes on mouse-up, would reopen it. An open request this soon after a close is ignored.
private let reopenGuard = Duration.milliseconds(250)
/// The user default that remembers the last tab.
private let tabKey = "tab"

@MainActor
final class Controller: NSObject, NSPopoverDelegate {
    private let statusItem = NSStatusBar.system.statusItem(withLength: MenuBarLabel.width)
    private let label = MenuBarLabel()
    private let popover = NSPopover()
    private let view = StatsView(opaque: false)
    private let cpu = CpuSampler()
    private let processes = AsyncProcessSampler()
    private let sensors = SensorSampler()
    /// Main 2-second sampling timer; paused while displays are asleep.
    private var sampleTimer: Timer?
    /// Last accessibility label set on the status button, to skip unchanged AppKit updates.
    private var lastAccessibilityLabel = ""
    /// Watches for clicks in other apps while the popover is open, to close it.
    private var clickMonitor: Any?
    /// When the popover last began to close.
    private var closedAt: SuspendingClock.Instant?

    override init() {
        super.init()
        // Remembers where you ⌘-drag the item to, across launches.
        statusItem.autosaveName = "stats"

        let viewController = NSViewController()
        viewController.view = view
        popover.behavior = .transient
        popover.contentViewController = viewController
        popover.delegate = self

        view.tabs.target = self
        view.tabs.action = #selector(switchTab(_:))
        showTab(Tab(rawValue: UserDefaults.standard.integer(forKey: tabKey)) ?? .cpu)
        view.onClose = { [popover] in popover.performClose(nil) }
        view.onQuitFinished = { [weak self] in self?.refreshAfterQuit() }

        if let button = statusItem.button {
            label.frame = button.bounds
            label.autoresizingMask = [.width, .height]
            button.addSubview(label)
            button.setAccessibilityLabel("Stats")
            button.target = self
            button.action = #selector(togglePopover)
        }

        startSamplingTimer()
        schedule(after: extraTickSeconds) { [weak self] in self?.refresh() }

        let workspace = NSWorkspace.shared.notificationCenter
        workspace.addObserver(
            self, selector: #selector(screensDidSleep),
            name: NSWorkspace.screensDidSleepNotification, object: nil
        )
        workspace.addObserver(
            self, selector: #selector(screensDidWake),
            name: NSWorkspace.screensDidWakeNotification, object: nil
        )
    }

    private func startSamplingTimer() {
        guard sampleTimer == nil else { return }
        let timer = schedule(after: intervalSeconds, repeats: true) { [weak self] in self?.refresh() }
        // Let macOS fire us alongside other wakeups instead of on an exact beat.
        timer.tolerance = popover.isShown ? openTolerance : closedTolerance
        sampleTimer = timer
    }

    @objc private func screensDidSleep() {
        sampleTimer?.invalidate()
        sampleTimer = nil
    }

    @objc private func screensDidWake() {
        // Re-baseline CPU ticks so the first post-wake sample doesn't average across sleep.
        _ = cpu.sample()
        startSamplingTimer()
        schedule(after: extraTickSeconds) { [weak self] in self?.refresh() }
    }

    // MARK: Popover delegate

    func popoverWillClose(_ notification: Notification) {
        closedAt = .now
    }

    func popoverDidClose(_ notification: Notification) {
        // A close that finishes animating after a quick reopen mustn't strip the new monitor.
        guard !popover.isShown else { return }
        removeClickMonitor()
        sampleTimer?.tolerance = closedTolerance
        // Temperature, frequency, process rows (and their app icons) and any sample still waiting
        // are dropped so nothing expensive stays resident while closed.
        _ = sensors.finish()
        processes.discard()
        view.clearPopoverState()
        statusItem.button?.highlight(false)
    }

    // MARK: Actions

    @objc private func switchTab(_ sender: NSSegmentedControl) {
        guard let tab = Tab(rawValue: sender.selectedSegment) else { return }
        UserDefaults.standard.set(tab.rawValue, forKey: tabKey)
        showTab(tab)
    }

    @objc private func togglePopover() {
        if popover.isShown {
            popover.performClose(nil)
            return
        }
        if let closedAt, .now - closedAt < reopenGuard { return }
        guard let button = statusItem.button else { return }
        // Whatever the pointer or keys last pointed at belongs to the previous opening.
        view.resetInteraction()
        sampleTimer?.tolerance = openTolerance
        // Run the first process and sensor samples off the main thread so the popover opens
        // immediately without waiting ~75ms on `/bin/ps`.
        sampleProcesses()
        sensors.start()
        for seconds in [extraTickSeconds, frequencyTickSeconds] {
            schedule(after: seconds) { [weak self] in self?.refreshDetails() }
        }

        // Becoming active lets a click anywhere else close the popover.
        NSApplication.shared.activate()
        popover.show(relativeTo: button.bounds, of: button, preferredEdge: .minY)
        button.highlight(true)
        closeOnClickElsewhere()
        view.focus()
    }

    // MARK: Refreshing

    private func showTab(_ tab: Tab) {
        view.setTab(tab)
        popover.contentSize = view.frame.size
    }

    private func refresh() {
        if let usage = cpu.sample(), let memory = Memory.sample() {
            show(Sample(cpu: usage, memory: memory))
        }
        // The processes and sensors don't depend on the system sample.
        refreshDetails()
    }

    private func show(_ sample: Sample) {
        let cpu = sample.cpu.percents().total
        let pressure = sample.memory.pressure
        let used = Double(sample.memory.used) / Double(sample.memory.total)
        view.record(sample)
        guard let button = statusItem.button else { return }
        let sustained = view.cpuSustained
        // CPU turns orange once it's been high for a while, memory with any pressure.
        let memoryTint: MenuBarLabel.Tint = switch pressure {
        case .normal: .plain
        case .warning: .warning
        case .critical: .critical
        }
        label.rows = [
            .init(value: percentText(cpu), tint: sustained ? .warning : .plain),
            .init(value: percent(used), tint: memoryTint),
        ]
        let busy = sustained ? ", \(sustainedLabel)" : ""
        let pressureText = pressurePhrase(pressure).map { ", \($0)" } ?? ""
        let accessibilityLabel =
            "CPU \(cpu) percent\(busy), memory \(wholePercent(used)) percent\(pressureText)"
        if accessibilityLabel != lastAccessibilityLabel {
            lastAccessibilityLabel = accessibilityLabel
            button.setAccessibilityLabel(accessibilityLabel)
        }
    }

    /// Processes and sensors are the expensive samples, so they only run while it's open.
    private func refreshDetails() {
        guard popover.isShown else {
            // Nothing is read while closed.
            processes.discard()
            return
        }
        sampleProcesses()
        if let readings = sensors.finish() {
            view.setReadings(readings)
        }
        sensors.start()
    }

    private func sampleProcesses() {
        processes.sample(topProcesses) { [weak self] top in
            guard let self, popover.isShown, let top else { return }
            view.setProcesses(top)
        }
    }

    /// A quit just finished, so the table is a row short. Kick off a fresh background sample so
    /// the table refills without waiting for the next tick.
    private func refreshAfterQuit() {
        guard popover.isShown else { return }
        sampleProcesses()
    }

    // MARK: Click monitor

    /// A transient popover closes when another window takes a click, but not always: a click on
    /// the desktop or another app's menu bar item can leave it open. A global monitor sees every
    /// click in other apps; it's only installed while the popover is open, so it costs nothing
    /// the rest of the time. `popoverDidClose` removes it.
    private func closeOnClickElsewhere() {
        removeClickMonitor()
        clickMonitor = NSEvent.addGlobalMonitorForEvents(
            matching: [.leftMouseDown, .rightMouseDown, .otherMouseDown]
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.popover.performClose(nil) }
        }
    }

    private func removeClickMonitor() {
        if let clickMonitor {
            NSEvent.removeMonitor(clickMonitor)
        }
        clickMonitor = nil
    }
}

@discardableResult
@MainActor
private func schedule(after seconds: TimeInterval, repeats: Bool = false, _ action: @escaping @MainActor () -> Void) -> Timer {
    Timer.scheduledTimer(withTimeInterval: seconds, repeats: repeats) { _ in
        MainActor.assumeIsolated(action)
    }
}
