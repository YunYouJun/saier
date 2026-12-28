import SwiftUI
import UniformTypeIdentifiers

public extension UTType {
    /// Self-contained Saier Merch Studio project archive (`.saiermerch`).
    static let saierMerchProject = UTType(exportedAs: "fun.yunle.saier.merch", conformingTo: .zip)
}

/// SwiftUI `FileDocument` wrapper for `.saiermerch` archives (Files / iCloud Drive compatible).
public struct MerchProjectDocument: FileDocument {
    public static let readableContentTypes: [UTType] = [.saierMerchProject]

    public var archiveData: Data

    public init(archiveData: Data = Data()) {
        self.archiveData = archiveData
    }

    public init(configuration: ReadConfiguration) throws {
        guard let data = configuration.file.regularFileContents else {
            throw CocoaError(.fileReadCorruptFile)
        }
        self.archiveData = data
    }

    public func fileWrapper(configuration: WriteConfiguration) throws -> FileWrapper {
        FileWrapper(regularFileWithContents: archiveData)
    }
}
