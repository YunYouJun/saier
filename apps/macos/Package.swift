// swift-tools-version: 6.0
import Foundation
import PackageDescription

let packageDir = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
let defaultLibDir = packageDir
    .appendingPathComponent("../../target/debug")
    .standardizedFileURL
    .path
let ffiLibDir = ProcessInfo.processInfo.environment["SAIER_FFI_LIB_DIR"] ?? defaultLibDir
let ffiStaticLib = "\(ffiLibDir)/libsaier_studio_ffi.a"

let useRemoteYlf = ProcessInfo.processInfo.environment["SAIER_YLF_REMOTE"] == "1"
let ylfPackagePath: String? = useRemoteYlf ? nil : {
    let envPath = ProcessInfo.processInfo.environment["SAIER_YLF_PATH"]
    let candidates = [
        envPath,
        packageDir.appendingPathComponent("../../../../YunLeFun/ylf").standardizedFileURL.path,
    ].compactMap { $0 }
    let fm = FileManager.default
    return candidates.first { fm.fileExists(atPath: "\($0)/Package.swift") }
}()

let ylfDependency: Package.Dependency = if let ylfPackagePath {
    .package(path: ylfPackagePath)
} else {
    .package(url: "https://github.com/YunLeFun/ylf.git", from: "0.7.0")
}

let package = Package(
    name: "SaierMac",
    platforms: [
        .macOS(.v15),
    ],
    products: [
        .executable(name: "SaierMac", targets: ["SaierMac"]),
    ],
    dependencies: [
        ylfDependency,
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
                .product(name: "YunleFeedback", package: "ylf"),
            ],
            path: "Sources/SaierMac",
            linkerSettings: [
                .unsafeFlags([ffiStaticLib]),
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
