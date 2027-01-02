import AppKit
import SaierMerchKit
import SwiftUI
import UniformTypeIdentifiers

@main
struct SaierMerchApp: App {
    @State private var bridge = MerchEngineBridge()

    var body: some Scene {
        WindowGroup("云打样 · YunMerch") {
            MerchWorkspaceView(bridge: bridge)
                .frame(minWidth: 980, minHeight: 640)
        }
        .windowStyle(.titleBar)
        .windowToolbarStyle(.unified(showsTitle: true))
        .defaultSize(width: 1320, height: 840)
        .commands {
            CommandGroup(replacing: .newItem) {
                Button("导入图片…") {
                    let panel = NSOpenPanel()
                    panel.allowedContentTypes = [.png, .jpeg, .webP, .tiff]
                    panel.allowsMultipleSelection = false
                    if panel.runModal() == .OK, let url = panel.url {
                        _ = bridge.importFileURL(url)
                    }
                }
                .keyboardShortcut("o", modifiers: .command)

                Button("打开工程 (.saiermerch)…") {
                    let panel = NSOpenPanel()
                    panel.allowedContentTypes = [.saierMerchProject, .zip]
                    panel.allowsMultipleSelection = false
                    if panel.runModal() == .OK, let url = panel.url {
                        _ = bridge.importFileURL(url)
                    }
                }
                .keyboardShortcut("o", modifiers: [.command, .shift])

                Divider()

                Button("保存工程 (.saiermerch)…") {
                    guard let data = bridge.saveProjectData() else { return }
                    let panel = NSSavePanel()
                    panel.nameFieldStringValue = "saier-\(bridge.state.spec.id).saiermerch"
                    panel.allowedContentTypes = [.saierMerchProject]
                    if panel.runModal() == .OK, let url = panel.url {
                        try? data.write(to: url)
                    }
                }
                .keyboardShortcut("s", modifiers: .command)

                Button("导出印刷稿 PNG…") {
                    // Route through the workspace so Settings → 印前保护 (preflight gate) applies.
                    if bridge.requestExport(kind: "print") { return }
                    guard let data = bridge.exportSheetPNG(kind: "print") else { return }
                    let panel = NSSavePanel()
                    panel.nameFieldStringValue = "saier-\(bridge.state.spec.id)-print.png"
                    panel.allowedContentTypes = [.png]
                    if panel.runModal() == .OK, let url = panel.url {
                        try? data.write(to: url)
                    }
                }
                .keyboardShortcut("e", modifiers: .command)
            }

            CommandGroup(replacing: .undoRedo) {
                Button("撤销") { bridge.undo() }
                    .keyboardShortcut("z", modifiers: .command)
                    .disabled(!bridge.state.canUndo)
                Button("重做") { bridge.redo() }
                    .keyboardShortcut("z", modifiers: [.command, .shift])
                    .disabled(!bridge.state.canRedo)
            }

            CommandMenu("AI 与图片") {
                Button("AI 操作助手…") { bridge.openAIAssistant() }
                    .keyboardShortcut("k", modifiers: .command)
                Divider()
                Button("铺满画布") { bridge.fitArtwork(mode: "cover") }
                Button("适应画布") { bridge.fitArtwork(mode: "contain") }
                Button("居中") { bridge.fitArtwork(mode: "center") }
                Button("重置图片变换") { bridge.fitArtwork(mode: "reset") }
            }

            CommandMenu("视图") {
                ForEach(Array(MerchViewMode.allCases.enumerated()), id: \.element.id) { idx, mode in
                    Button(mode.labelZh) {
                        bridge.setViewMode(mode)
                    }
                    .keyboardShortcut(KeyEquivalent(Character("\(idx + 1)")), modifiers: .command)
                }
                Divider()
                Button("显示/隐藏模板侧栏") { bridge.toggleSidebar() }
                    .keyboardShortcut("s", modifiers: [.command, .control])
                Button("显示/隐藏检查器") { bridge.toggleInspector() }
                    .keyboardShortcut("i", modifiers: [.command, .option])
                Button("印前检查报告…") { bridge.openPreflight() }
                    .keyboardShortcut("p", modifiers: [.command, .shift])
            }
        }

        Settings {
            MerchSettingsView(bridge: bridge)
        }
    }
}
