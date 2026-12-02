// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "Stats",
    platforms: [.macOS(.v14)],
    products: [
        .executable(name: "stats", targets: ["Stats"]),
    ],
    targets: [
        // Declarations for the private IOReport and IOHID APIs the sensors read.
        .target(
            name: "CPrivate",
            linkerSettings: [
                .linkedFramework("IOKit"),
                .linkedLibrary("IOReport"),
            ]
        ),
        .executableTarget(
            name: "Stats",
            dependencies: ["CPrivate"]
        ),
        .testTarget(
            name: "StatsTests",
            dependencies: ["Stats"]
        ),
    ]
)
