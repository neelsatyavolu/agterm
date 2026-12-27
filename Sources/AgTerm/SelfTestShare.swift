#if DEBUG
import AgTermCore
import AppKit

extension SelfTest {
    /// Plays the other Mac for `scripts/mac-tabs-check.sh`: shares this window's tabs
    /// (`SharedTabs`) until the file `stop` appears, and checks how they look here while the other
    /// Mac types in them. `AGTERM_SHARE_HOST=1`; snapshots `host-*.png`.
    static func shareHost(_ controller: MainWindowController, outDir: String) {
        Task { @MainActor in
            controller.window?.setContentSize(NSSize(width: 900, height: 560))
            SharedTabs.shared.controller = controller
            SharedTabs.shared.listen()
            try? SharedTabs.socketPath.write(toFile: "\(outDir)/window-socket", atomically: true, encoding: .utf8)
            if let code = ProcessInfo.processInfo.environment["AGTERM_LINK_CODE"] {
                ComputerLinks.shared.controller = controller
                ComputerLinks.shared.allowsForTest = true
                ComputerLinks.shared.openUp = { $0(code) }
                MyMachines.shared.start()
            }
            var sawLarger = false, sawBack = false
            while !FileManager.default.fileExists(atPath: "\(outDir)/stop") {
                try? await Task.sleep(nanoseconds: 100_000_000)
                for session in controller.sessions {
                    let view = session.view
                    guard let grid = view.fixedGrid else {
                        if sawLarger, !sawBack, view.bounds.size == view.frame.size { sawBack = true }
                        continue
                    }
                    guard grid.cols == 166, !sawLarger else { continue }
                    let terminal = view.getTerminal()
                    sawLarger = terminal.cols == 166 && terminal.rows == 53 && view.bounds.width > view.frame.width
                    controller.focus(session.tabID)
                    try? await Task.sleep(nanoseconds: 300_000_000)
                    if let window = controller.window { snapshot(window, "\(outDir)/host-other-size.png") }
                }
            }
            if ProcessInfo.processInfo.environment["AGTERM_LINK_CODE"] != nil { return NSApp.terminate(nil) }
            print("selftest: share: the tab takes the other Mac's size, scaled to fit:", sawLarger ? "ok" : "FAIL")
            print("selftest: share: and gets this window's size back:", sawBack ? "ok" : "FAIL")
            if let window = controller.window { snapshot(window, "\(outDir)/host-after.png") }
            // What you type here takes the size back.
            if let session = controller.focusedSession {
                let view = session.view, own = view.getTerminal().cols
                view.fixedGrid = (40, 10)
                let took = view.getTerminal().cols == 40
                view.send(txt: "\u{1b}[I")
                let kept = view.fixedGrid != nil
                view.send(txt: "x")
                print("selftest: share: typing here takes the size back:", took && kept && view.fixedGrid == nil && view.getTerminal().cols == own ? "ok" : "FAIL")
            }
            NSApp.terminate(nil)
        }
    }

    /// `scripts/link-check.sh`: `AGTERM_LINK_CHECK=<name>,<name>` connects to each of these from the
    /// switcher's list, as clicking it does, and waits for its tabs.
    static func linkCheck(_ controller: MainWindowController, names: [String], outDir: String) {
        Task { @MainActor in
            // Self-tests keep no pairings, but their names go in the debug build's preferences.
            let keys = [MacPairings.namesKey, MacPairings.windowsNamesKey, ComputerLinks.namesKey]
            let before = keys.map { UserDefaults.standard.object(forKey: $0) }
            func forget() { for (key, value) in zip(keys, before) { UserDefaults.standard.set(value, forKey: key) } }
            func wait(_ name: String, until ready: () -> Bool) async {
                let start = Date()
                while !ready() {
                    guard Date().timeIntervalSince(start) < 25 else {
                        print("selftest: link: \(name): FAIL", controller.viewed?.problem ?? "")
                        if let window = controller.window { snapshot(window, "\(outDir)/link-failed.png") }
                        forget()
                        exit(1)
                    }
                    try? await Task.sleep(nanoseconds: 50_000_000)
                }
                print("selftest: link: \(name) (\(Int(Date().timeIntervalSince(start) * 1000)) ms): ok")
            }
            controller.window?.setContentSize(NSSize(width: 1000, height: 600))
            let links = ComputerLinks.shared
            links.controller = controller
            MyMachines.shared.start()
            await wait("both computers are listed", until: {
                links.refresh(olderThan: 1)
                return names.allSatisfy { name in links.unpaired.contains { $0.name == name } }
            })
            print("selftest: link: the menu:", controller.computerMenu().items.map(\.title))
            for name in names {
                guard let computer = links.unpaired.first(where: { $0.name == name }) else { exit(1) }
                links.connect(to: computer)
                await wait("\(name) allows it", until: { controller.viewed != nil && controller.window?.attachedSheet == nil })
                await wait("\(name) answers directly", until: { controller.viewed?.connected == true })
                try? await Task.sleep(nanoseconds: 1_000_000_000)
                if let window = controller.window { snapshot(window, "\(outDir)/link-\(name).png") }
                controller.leaveComputer()
            }
            forget()
            print("selftest: link: all ok")
            exit(0)
        }
    }
}
#endif
