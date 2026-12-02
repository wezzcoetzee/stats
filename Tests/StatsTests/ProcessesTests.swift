import Foundation
import Testing
@testable import Stats

@Test func parsesNamesWithSpaces() throws {
    let (process, seconds) = try #require(parsePsLine(
        "  428   501  62.3 185664 1:02.50 Brave Browser Helper (Renderer)", ourUid: 501
    ))
    #expect(process.name == "Brave Browser Helper (Renderer)")
    #expect(process.cpu == 0.623)
    #expect(seconds == 62.5)
    #expect(process.permission == .allowed)
}

@Test func parsesCpuTimeFormats() {
    #expect(parseCpuTime("0:00.04") == 0.04)
    #expect(parseCpuTime("14:30.53") == 870.53)
    #expect(parseCpuTime("128:16.70") == 7696.7)
    #expect(parseCpuTime("2:03:04.50") == 7384.5)
    #expect(parseCpuTime("1-02:03:04") == 93784.0)
    #expect(parseCpuTime("") == nil)
    #expect(parseCpuTime("abc") == nil)
    #expect(parseCpuTime("1:-5") == nil)
}

private func permission(_ line: String) throws -> Permission {
    try #require(parsePsLine(line, ourUid: 501)).process.permission
}

@Test func saysWhyAProcessCantBeQuit() throws {
    #expect(try permission("  96 0 12.0 1000 0:01.00 WindowServer") == .system)
    #expect(try permission("  97 88 1.0 1000 0:01.00 mds") == .otherUser)
    #expect(Permission.system.reason == "System")
    #expect(Permission.otherUser.reason == "Other user")
    #expect(Permission.allowed.reason == nil)
}

@Test func protectsSessionCriticalProcesses() throws {
    #expect(try permission("  80 501 0.1 9000 0:01.00 loginwindow") == .system)
    #expect(try permission("  81 501 0.1 9000 0:01.00 Finder") == .allowed)
}

@Test func knowsWhichPidsAreAlive() {
    #expect(Processes.isAlive(ProcessInfo.processInfo.processIdentifier))
    #expect(!Processes.isAlive(0))
    #expect(!Processes.isAlive(pid_t.max))
}

@Test func skipsMalformedLines() {
    #expect(parsePsLine("", ourUid: 501) == nil)
    #expect(parsePsLine("abc 501 1.0 10 0:00.00 name", ourUid: 501) == nil)
}

@Test func neverSignalsProcessGroups() {
    #expect(!Processes.quit(0, force: false))
    #expect(!Processes.quit(-1, force: false))
}
