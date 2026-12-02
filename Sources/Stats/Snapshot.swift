import AppKit

/// `stats --snapshot out.png [--dark] [--memory] [--hover]` renders a popover tab to a PNG with live
/// data and exits. Handy for checking the layout and for screenshots, without clicking the menu bar.
/// It fills the graph's history at 4 samples a second, so it takes about 15s, and reads processes
/// and sensors twice a second apart near the end, so process CPU is measured like in the app, not
/// `ps`'s minute-long average, and the frequency has its two samples. `--hover` shows the first process you can quit with the pointer on its ✕,
/// armed and reading "Quit".
enum Snapshot {
    struct Failure: LocalizedError {
        let errorDescription: String?
    }

    /// The sample the process and sensor baselines are taken after, 4 samples (1s) before the end.
    private static let baselineAt = historyLen - 5

    @MainActor
    static func write(to path: String, dark: Bool, tab: Tab, hover: Bool) throws {
        let view = StatsView(opaque: true)
        view.setTab(tab)
        view.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)

        let cpu = CpuSampler()
        let processes = ProcessSampler()
        let sensors = SensorSampler()
        for i in 0..<historyLen {
            Thread.sleep(forTimeInterval: 0.25)
            if let cpu = cpu.sample(), let memory = Memory.sample() {
                view.record(Sample(cpu: cpu, memory: memory))
            }
            if i == baselineAt {
                processes.start()
                _ = processes.finish(topProcesses)
                // The frequency is an average between two sensor samples, so it needs one here.
                sensors.start()
            }
        }
        // Drop the baseline reading, which has no frequency, so only the second one is shown. It
        // lands while the blocking process run below is read.
        _ = sensors.finish()
        sensors.start()
        processes.start()
        view.setProcesses(processes.finish(topProcesses) ?? Top())
        if let readings = sensors.finish() {
            view.setReadings(readings)
        }
        if hover {
            view.hoverFirstQuit()
        }

        // An offscreen window gives the view a Retina backing scale.
        let window = NSWindow(
            contentRect: view.frame,
            styleMask: .borderless,
            backing: .buffered,
            defer: false
        )
        window.isReleasedWhenClosed = false
        window.contentView = view

        let bounds = view.bounds
        guard let bitmap = view.bitmapImageRepForCachingDisplay(in: bounds) else {
            throw Failure(errorDescription: "no bitmap for view")
        }
        view.cacheDisplay(in: bounds, to: bitmap)
        guard let png = bitmap.representation(using: .png, properties: [:]) else {
            throw Failure(errorDescription: "PNG encoding failed")
        }
        do {
            try png.write(to: URL(fileURLWithPath: path), options: .atomic)
        } catch {
            throw Failure(errorDescription: "write \(path): \(error.localizedDescription)")
        }
    }
}
