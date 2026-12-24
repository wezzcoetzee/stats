import Testing
@testable import Stats

@Test func formatsBytesTheSameEverywhere() {
    #expect(byteText(0) == "0 MB")
    #expect(byteText(999 << 20) == "999 MB")
    #expect(byteText(1000 << 20) == "1.0 GB")
    #expect(byteText(3 << 29) == "1.5 GB")
    #expect(byteText(99 << 30) == "99.0 GB")
    #expect(byteText(100 << 30) == "100 GB")
    #expect(byteText(128 << 30) == "128 GB")
}

@Test func loadAverageDropsADecimalFrom100() {
    #expect(loadText(3.456) == "3.46")
    #expect(loadText(99.994) == "99.99")
    #expect(loadText(123.45) == "123.5")
}

@MainActor @Test func sustainedNeedsHalfAMinuteAt90Percent() {
    func busy(_ share: Double, _ samples: Int) -> Bool {
        var model = StatsView.Model()
        for _ in 0..<samples {
            model.cpuHistory.append(StatsView.CpuPoint(system: share, user: 0))
        }
        return model.cpuSustained
    }
    let samples = StatsView.Model.sustainedSamples
    #expect(busy(0.9, samples))
    #expect(!busy(0.9, samples - 1))
    #expect(!busy(0.89, samples))
}

@Test func historyRingBufferKeepsNewestSamples() {
    var history = StatsView.History<Int>()
    for i in 0..<(historyLen + 10) {
        history.append(i)
    }
    #expect(history.count == historyLen)
    #expect(history[0] == 10)
    #expect(history.last == historyLen + 9)
}

@Test func truncationTailStartsAWord() {
    let name = Array("Microsoft Teams WebView Helper (Renderer)")
    #expect(wordTail(name, 13) == "(Renderer)".count)
    #expect(wordTail(name, 3) == 3, "no word starts inside the tail")
}
