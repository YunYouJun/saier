import SaierMerchKit
import SwiftUI

@main
struct SaierMerchIOSApp: App {
    @State private var bridge = MerchEngineBridge()

    var body: some Scene {
        WindowGroup {
            MerchWorkspaceView(bridge: bridge)
        }
    }
}
