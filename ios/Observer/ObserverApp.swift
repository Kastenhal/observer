import SwiftUI
import UIKit

// Observer as a real iPhone app: the same web app, kept on the phone,
// plus a native AI test (shake the phone to open it).
@main
struct ObserverApp: App {
    @State private var showAI = false

    var body: some Scene {
        WindowGroup {
            WebAppView()
                .ignoresSafeArea()
                .onReceive(NotificationCenter.default.publisher(for: .deviceDidShake)) { _ in showAI = true }
                .sheet(isPresented: $showAI) { AITestView() }
        }
    }
}

extension Notification.Name {
    static let deviceDidShake = Notification.Name("observer.deviceDidShake")
}

extension UIWindow {
    open override func motionEnded(_ motion: UIEvent.EventSubtype, with event: UIEvent?) {
        if motion == .motionShake {
            NotificationCenter.default.post(name: .deviceDidShake, object: nil)
        }
        super.motionEnded(motion, with: event)
    }
}
