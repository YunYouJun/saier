// swift-tools-version: 6.0
import Foundation
import PackageDescription

let packageDir = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
let defaultLibDir = packageDir
    .appendingPathComponent("../../target/debug")
    .standardizedFileURL
    .path
let ffiLibDir = ProcessInfo.processInfo.environment["SAIER_FFI_LIB_DIR"] ?? defaultLibDir

let package = Package(
    name: "SaierMac",
    platforms: [
        .macOS(.v15),
    ],
    products: [
        .executable(name: "SaierMac", targets: ["SaierMac"]),
    ],
    dependencies: [
        .package(url: "https://github.com/YunLeFun/ylf.git", exact: "0.5.0"),
    ],
    targets: [
        .target(
            name: "CSaierStudioFFI",
            path: "Sources/CSaierStudioFFI",
            publicHeadersPath: "include"
        ),
        .executableTarget(
            name: "SaierMac",
            dependencies: [
                "CSaierStudioFFI",
                .product(name: "YunleAuth", package: "ylf"),
                .product(name: "YunleAuthBrowser", package: "ylf"),
                .product(name: "YunleAccountUI", package: "ylf"),
            ],
            path: "Sources/SaierMac",
            linkerSettings: [
                .unsafeFlags(["-L\(ffiLibDir)", "-lsaier_studio_ffi"]),
                .linkedFramework("Metal"),
                .linkedFramework("QuartzCore"),
                .linkedFramework("AppKit"),
                .linkedFramework("CoreGraphics"),
                .linkedFramework("CoreFoundation"),
                .linkedFramework("Foundation"),
                .linkedFramework("IOKit"),
                .linkedFramework("Security"),
                .linkedFramework("SystemConfiguration"),
                .linkedFramework("CoreServices"),
                .linkedFramework("UniformTypeIdentifiers"),
                .linkedLibrary("z"),
                .linkedLibrary("iconv"),
                .linkedLibrary("c++"),
            ]
        ),
        .testTarget(
            name: "SaierMacTests",
            dependencies: ["SaierMac", .product(name: "YunleAuth", package: "ylf")],
            path: "Tests/SaierMacTests"
        ),
    ]
)
