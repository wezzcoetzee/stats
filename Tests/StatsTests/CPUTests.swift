import Testing
@testable import Stats

@Test func percentsAddUp() {
    let usage = CpuUsage(user: 0.046, system: 0.046, cores: [], loadAverage: (0, 0, 0))
    let p = usage.percents()
    #expect((p.system, p.user, p.total, p.idle) == (5, 5, 10, 90))
}

@Test func percentsNeverPass100() {
    let usage = CpuUsage(user: 0.625, system: 0.375, cores: [], loadAverage: (0, 0, 0))
    let p = usage.percents()
    #expect((p.system, p.user, p.total, p.idle) == (38, 62, 100, 0))
}
