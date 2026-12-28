// swift-tools-version: 6.0
import Foundation
import PackageDescription

let packageDir = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
let defaultLibDir = packageDir
    .appendingPathComponent("../../target/debug")
    .standardizedFileURL
    .path
let ffiLibDir = ProcessInfo.processInfo.environment["SAIER_MERCH_FFI_LIB_DIR"] ?? defaultLibDir
let ffiStaticLib = "\(ffiLibDir)/libsaier_merch_ffi.a"

let appleLinkerSettings: [LinkerSetting] = [
    .unsafeFlags([ffiStaticLib], .when(platforms: [.macOS])),
    .linkedFramework("Metal"),
    .linkedFramework("QuartzCore"),
    .linkedFramework("CoreGraphics"),
    .linkedFramework("CoreText"),
    .linkedFramework("CoreFoundation"),
    .linkedFramework("Foundation"),
    .linkedFramework("AVFoundation"),
    .linkedFramework("CoreVideo"),
    .linkedFramework("CoreMedia"),
    .linkedFramework("Security"),
    .linkedFramework("UniformTypeIdentifiers"),
    .linkedFramework("AppKit", .when(platforms: [.macOS])),
    .linkedFramework("UIKit", .when(platforms: [.iOS])),
    .linkedFramework("CoreHaptics", .when(platforms: [.iOS])),
    .linkedLibrary("c++"),
]

let package = Package(
    name: "SaierMerchApple",
    platforms: [
        .macOS(.v15),
        .iOS(.v18),
    ],
    products: [
        .library(name: "SaierMerchKit", targets: ["SaierMerchKit"]),
        .executable(name: "SaierMerchApp", targets: ["SaierMerchApp"]),
    ],
    targets: [
        .target(
            name: "CSaierMerchFFI",
            path: "Sources/CSaierMerchFFI",
            publicHeadersPath: "include"
        ),
        .target(
            name: "SaierMerchKit",
            dependencies: ["CSaierMerchFFI"],
            path: "Sources/SaierMerchKit",
            resources: [
                .process("Resources"),
            ],
            linkerSettings: appleLinkerSettings
        ),
        .executableTarget(
            name: "SaierMerchApp",
            dependencies: ["SaierMerchKit"],
            path: "Sources/SaierMerchApp",
            linkerSettings: appleLinkerSettings
        ),
        .testTarget(
            name: "SaierMerchKitTests",
            dependencies: ["SaierMerchKit"],
            path: "Tests/SaierMerchKitTests",
            linkerSettings: appleLinkerSettings
        ),
    ]
)
