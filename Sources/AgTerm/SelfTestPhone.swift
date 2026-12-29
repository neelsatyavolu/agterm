#if DEBUG
import Foundation

extension SelfTest {
    /// Chat in agterm Remote with real agents: `scripts/phone-chat-check.sh agy,opencode [folder]`
    /// stands in for the relay and the phone, and this connects to it (`AGTERM_PHONE_CHECK=1`).
    /// Ends when the script does.
    @MainActor static func phoneCheck(_ controller: MainWindowController) {
        controller.showWindow(nil)
        RemoteClient.shared.startIfEnabled()
        func online() -> Bool { MainActor.assumeIsolated { RemoteClient.shared.connection == .online } }
        wait(20, until: online) { connected in
            if !connected {
                print("selftest: phone: never connected")
                exit(1)
            }
            wait(600, until: { !online() }) { _ in exit(0) }
        }
    }
}
#endif
