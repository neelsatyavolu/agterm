#if DEBUG
import AgTermCore
import AppKit

extension SelfTest {
    /// A PC's tabs in this window, against a real agterm for Windows, or its development build on
    /// this Mac (`scripts/pc-tabs-check.sh` starts one): `AGTERM_PC_CHECK=<pairing code>`. Opens a
    /// tab there, types in it, closes it, and comes back to this Mac's tabs. Tabs that were there
    /// before are only looked at. `AGTERM_PC_HOLD=<seconds>` also measures CPU. Snapshots in Ink and Paper.
    static func pcCheck(_ controller: MainWindowController, code: String, outDir: String) {
        Task { @MainActor in
            let left = controller.tabsOnLeft, theme = Preferences.shared.appearance.themeID
            let ok = await pcSteps(controller, code: code, outDir: outDir)
            if controller.tabsOnLeft != left { controller.toggleTabsOnLeft() }
            Preferences.shared.update { $0.themeID = theme }
            print("selftest: pc:", ok ? "all ok" : "FAILED")
            NSApp.terminate(nil)
        }
    }

    @MainActor
    private static func pcSteps(_ controller: MainWindowController, code: String, outDir: String) async -> Bool {
        guard let window = controller.window, let pairing = MacPairing(code: code) else { return false }
        var failed = false
        func report(_ name: String, _ ok: Bool, _ detail: String = "") {
            print("selftest: pc: \(name):", ok ? "ok" : "FAIL \(detail)")
            if !ok { failed = true }
        }
        func pause(_ seconds: Double) async { try? await Task.sleep(nanoseconds: UInt64(seconds * 1e9)) }
        func screen() -> String { controller.viewed?.session?.screenText() ?? "" }
        func wait(_ name: String, seconds: Double = 25, until ready: () -> Bool) async -> Bool {
            let start = Date()
            while !ready() {
                guard Date().timeIntervalSince(start) < seconds else {
                    report(name, false, controller.viewed?.problem ?? screen())
                    return false
                }
                await pause(0.002)
            }
            report("\(name) (\(Int(Date().timeIntervalSince(start) * 1000)) ms)", true)
            return true
        }
        window.setContentSize(NSSize(width: 1100, height: 680))
        window.contentView?.superview?.wantsLayer = true
        if !controller.tabsOnLeft { controller.toggleTabsOnLeft() }

        let mine = controller.sessions.map(\.tabID), here = controller.focusedSession?.tabID
        controller.view(pairing)
        report("the pane is painted while it connects", controller.container.isBlank)
        await pause(0.05)
        snapshot(window, "\(outDir)/pc-connecting.png")
        guard await wait("the PC's tab shows", seconds: 40, until: { !screen().isEmpty }), let computer = controller.viewed else { return false }
        let before = computer.rows.count, first = computer.selectedID
        controller.newTab()
        guard await wait("a new tab opens there and is shown", until: {
            computer.rows.count == before + 1 && computer.selectedID != first && computer.session?.tabID == computer.selectedID
        }), let opened = computer.selectedID, let session = computer.session else { return false }
        await pause(3)
        let standIn = pairing.host == "127.0.0.1" && FileManager.default.fileExists(atPath: "\(outDir)/worker.log")
        guard let pane = session.view.superview as? PcTerminalPane, let link = session.view.link as? HelperLink else { return false }
        report("opening a tab gives it this window's size", !link.sizeTaken && pane.grid == nil && pane.bounds == session.view.frame)
        session.view.send(txt: standIn ? "echo typed-$((40+2))\r" : "echo typed-$(40+2)-$((40+2))\r")
        guard await wait("typing reaches it", until: { screen().contains("typed-42") || screen().contains("-42\n") }) else { return false }
        await pause(0.5)
        var echoes: [Int] = []
        for key in ["q", "w", "e", "r", "t", "y"] {
            let start = Date(), was = screen()
            session.view.send(txt: key)
            while screen() == was, Date().timeIntervalSince(start) < 2 { await pause(0.001) }
            echoes.append(Int(Date().timeIntervalSince(start) * 1000))
            await pause(0.1)
        }
        report("keys echo in \(echoes) ms", echoes.max()! < 500)
        session.view.send(txt: "\u{3}")
        let columns = session.view.getTerminal().cols
        if !screen().contains("PS ") {
            session.view.send(txt: "stty size\r")
            _ = await wait("it has this window's size", seconds: 5, until: { screen().contains(" \(columns)") })
        }
        await pause(1)
        snapshot(window, "\(outDir)/pc-side.png")
        if standIn {
            // A second viewer of our throwaway tab types at a much larger size.
            let second = PcLink(pairing)
            let other: HelperLink? = await withCheckedContinuation { continuation in
                second.attach(opened) { continuation.resume(returning: try? $0.get()) }
            }
            guard let other else { return false }
            defer { other.detach() }
            await pause(0.3)
            other.takeSize = { winsize(ws_row: 53, ws_col: 166, ws_xpixel: 0, ws_ypixel: 0) }
            other.write(Array("echo other-$((4+5))\r".utf8)[...])
            let terminal = session.view.getTerminal()
            guard await wait("another window takes the grid", until: {
                link.sizeTaken && terminal.cols == 166 && terminal.rows == 53 && screen().contains("other-9")
            }) else { return false }
            window.setContentSize(NSSize(width: 880, height: 540))
            session.view.send(txt: "\u{1b}[I")
            await pause(0.5)
            report("resizing and focus reports leave the other window in charge", link.sizeTaken && !other.sizeTaken
                   && terminal.cols == 166 && terminal.rows == 53 && pane.bounds.contains(session.view.frame))
            snapshot(window, "\(outDir)/pc-monitor.png")
            // The wheel reaches a program that scrolls by itself, and the other window keeps the size.
            other.write(Array("cat -v\r".utf8)[...])
            await pause(0.3)
            session.view.feed(text: "\u{1b}[?1049h\u{1b}[?1000h\u{1b}[?1006h")
            for precise in [false, true] {
                let wheel = CGEvent(scrollWheelEvent2Source: nil, units: precise ? .pixel : .line, wheelCount: 1, wheel1: precise ? -60 : 3, wheel2: 0, wheel3: 0)
                if let event = wheel.flatMap(NSEvent.init(cgEvent:)) { _ = session.view.smoothScroll(event) }
            }
            _ = await wait("scrolling reaches the program there", seconds: 3, until: { screen().contains("[<64;") && screen().contains("[<65;") })
            report("and leaves the size alone", link.sizeTaken && !other.sizeTaken && terminal.cols == 166)
            session.view.feed(text: "\u{1b}[?1006l\u{1b}[?1000l\u{1b}[?1049l")
            other.write([3])
            // A grid that is shorter than this window, in a see-through one.
            let opacity = Preferences.shared.appearance.opacity
            Preferences.shared.update { $0.opacity = 0.8 }
            link.onPeerSize?(WindowSize(cols: 166, rows: 20))
            await pause(0.3)
            let painted = pane.bitmapImageRepForCachingDisplay(in: pane.bounds)
            painted.map { pane.cacheDisplay(in: pane.bounds, to: $0) }
            let below = painted.flatMap { $0.colorAt(x: $0.pixelsWide / 2, y: $0.pixelsHigh - 8)?.alphaComponent } ?? 0
            report("the space below a shorter PC is painted", session.view.frame.minY > 20 && abs(below - 0.8) < 0.05, "\(session.view.frame) \(below)")
            snapshot(window, "\(outDir)/pc-shorter.png")
            link.onPeerSize?(WindowSize(cols: 166, rows: 53))
            Preferences.shared.update { $0.opacity = opacity }
            await pause(0.3)
            // A full-screen program doesn't redraw when only the Mac font changes.
            session.view.feed(text: "\u{1b}[?1049h\u{1b}[53;160Hcorner\u{1b}[6n")
            let fontSize = Preferences.shared.appearance.fontSize
            Preferences.shared.update { $0.fontSize = 22 }
            await pause(0.3)
            report("zooming preserves the PC screen", screen().contains("corner") && link.sizeTaken && !other.sizeTaken)
            Preferences.shared.update { $0.fontSize = fontSize }
            await pause(0.3)
            session.view.feed(text: "\u{1b}[?1049l")
            session.view.send(txt: "echo own-$((8+1))\r")
            guard await wait("typing takes back the Mac grid", until: {
                !link.sizeTaken && other.sizeTaken && terminal.cols != 166 && screen().contains("own-9")
            }) else { return false }
            other.write(Array("echo more-$((3+4))\r".utf8)[...])
            guard await wait("the other window takes it again", until: { link.sizeTaken && terminal.cols == 166 }) else { return false }
            NotificationCenter.default.post(name: NSWindow.didBecomeKeyNotification, object: window)
            guard await wait("coming back to this window takes it back", seconds: 4, until: { !link.sizeTaken && terminal.cols != 166 }) else { return false }
            window.setContentSize(NSSize(width: 1100, height: 680))
        }
        Preferences.shared.update { $0.themeID = "paper" }
        await pause(0.5)
        snapshot(window, "\(outDir)/pc-side-paper.png")
        controller.toggleTabsOnLeft()
        await pause(0.7)
        snapshot(window, "\(outDir)/pc-top-paper.png")
        controller.toggleTabsOnLeft()
        // Only the stand-in: its worker is stopped for a few seconds, then started again.
        if standIn {
            FileManager.default.createFile(atPath: "\(outDir)/drop", contents: nil)
            guard await wait("a lost connection is noticed", until: { computer.reconnecting }) else { return false }
            await pause(0.5)
            snapshot(window, "\(outDir)/pc-reconnecting.png")
            guard await wait("it comes back by itself", until: { computer.connected }) else { return false }
            await pause(2)
            report("reconnecting keeps this window's size", (computer.session?.view.link as? HelperLink)?.sizeTaken == false)
            computer.session?.view.send(txt: "echo again-$((50+5))\r")
            guard await wait("typing works again", until: { screen().contains("again-55") }) else { return false }
        }
        let hold = Double(ProcessInfo.processInfo.environment["AGTERM_PC_HOLD"] ?? "") ?? 0
        /// This app's CPU over `hold` seconds of nothing happening.
        func cpu(_ name: String) async {
            guard hold > 0 else { return }
            func used() -> Double {
                var usage = rusage()
                getrusage(RUSAGE_SELF, &usage)
                return Double(usage.ru_utime.tv_sec + usage.ru_stime.tv_sec) + Double(usage.ru_utime.tv_usec + usage.ru_stime.tv_usec) / 1e6
            }
            let before = used()
            await pause(hold)
            print(String(format: "selftest: pc: cpu %@: %.1f%% of a core", name, (used() - before) / hold * 100))
        }
        await cpu("showing the PC, quiet")
        controller.previousTab()
        guard await wait("switching tabs", until: { computer.selectedID != opened && computer.session?.tabID == computer.selectedID }) else { return false }
        report("a program there can't read this Mac's clipboard", computer.session?.view.clipboardRead(source: computer.session!.view) == nil)
        var switches: [Int] = []
        for _ in 0..<12 {
            let start = Date()
            controller.nextTab()
            while computer.session?.tabID != computer.selectedID || screen().isEmpty, Date().timeIntervalSince(start) < 6 { await pause(0.002) }
            switches.append(Int(Date().timeIntervalSince(start) * 1000))
        }
        report("switching back and forth in \(switches) ms", switches.max()! < 2000)
        if computer.selectedID == opened { controller.previousTab() }
        await pause(0.5)
        computer.loseSessionForTest()
        await pause(0.3)
        computer.select(at: computer.rows.firstIndex { $0.id == computer.selectedID } ?? 0)
        guard await wait("clicking a blank tab brings it back", until: { computer.session != nil && !screen().isEmpty }) else { return false }
        let agents = controller.openAgentTab(cwd: NSHomeDirectory(), command: nil, forward: false)
        report("an agent's new tab here leaves the PC on screen", controller.viewed === computer && agents != nil)

        computer.select(at: computer.rows.firstIndex { $0.id == opened } ?? 0)
        guard await wait("back in the new tab", until: { computer.session?.tabID == opened }) else { return false }
        await pause(2)
        computer.session?.view.send(txt: screen().contains("PS ") ? "ping -n 60 127.0.0.1\r" : "sleep 60\r")
        await pause(3)
        var asked = false
        computer.close(opened) { asked = true }
        guard await wait("a tab with a program running asks first", until: { asked }) else { return false }
        await pause(0.7)
        report("and stays open", computer.rows.count == before + 1)
        computer.close(opened, force: true)
        guard await wait("closing it there", until: { computer.rows.count == before }) else { return false }
        controller.leaveComputer()
        report("this Mac's tabs are as they were", !controller.container.isBlank &&  controller.sessions.map(\.tabID) == mine + [agents!.tabID] && controller.focusedSession?.tabID == here)
        report("its terminal is back", controller.focusedSession.map { !$0.view.isHidden && window.firstResponder === $0.view } == true)
        await pause(0.5)
        snapshot(window, "\(outDir)/pc-back.png")
        await cpu("back on this Mac, quiet")
        return !failed
    }
}
#endif
