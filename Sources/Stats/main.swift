import AppKit

// Stats: a menu bar CPU and memory monitor. The menu bar shows two numbers; clicking opens a popover
// with a CPU tab and a Memory tab, each with history, a breakdown and the busiest processes.

let arguments = Array(CommandLine.arguments.dropFirst())
if arguments.count >= 2, arguments[0] == "--snapshot" {
    let flags = arguments.dropFirst(2)
    do {
        try Snapshot.write(
            to: arguments[1],
            dark: flags.contains("--dark"),
            tab: flags.contains("--memory") ? .memory : .cpu,
            hover: flags.contains("--hover")
        )
        exit(0)
    } catch {
        FileHandle.standardError.write(Data("stats: \(error.localizedDescription)\n".utf8))
        exit(1)
    }
}

let app = NSApplication.shared
// Menu bar only: no Dock icon and no app menu.
app.setActivationPolicy(.accessory)
let controller = Controller()
app.run()
