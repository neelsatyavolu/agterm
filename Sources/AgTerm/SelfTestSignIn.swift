#if DEBUG
import AppKit
import SwiftUI

extension SelfTest {
    /// The sign-in window in each state, in Ink and Paper: `AGTERM_SIGNIN_CHECK=1`. Nothing is sent.
    static func signInCheck(_ controller: MainWindowController, outDir: String) {
        Task { @MainActor in
            controller.showWindow(nil)
            let theme = Preferences.shared.appearance.themeID
            let states: [(String, TeamsAccount.State, Bool)] = [
                ("out", .signedOut, false), ("shared", .signedOut, true),
                ("linking", .linking(code: "K7QM-2XRD", url: TeamsAccount.baseURL), false), ("in", .signedIn(name: "Sam", email: nil), false),
            ]
            for look in ["ink", "paper"] {
                Preferences.shared.update { $0.themeID = look }
                for (name, state, open) in states {
                    let view = SignInPromptView(state: state, error: nil, signIn: {}, cancel: {}, close: {}, showsShared: open)
                    SignInPrompt.shared.present(AnyView(view), over: controller.window)
                    try? await Task.sleep(nanoseconds: 500_000_000)
                    guard let window = SignInPrompt.shared.window else { exit(1) }
                    print("selftest: signin: \(name) \(look): \(Int(window.frame.width))x\(Int(window.frame.height))")
                    snapshot(window, "\(outDir)/signin-\(name)-\(look).png")
                }
            }
            Preferences.shared.update { $0.themeID = theme }
            exit(0)
        }
    }
}
#endif
