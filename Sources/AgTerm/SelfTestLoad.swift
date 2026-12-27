#if DEBUG
import AppKit
import AgTermCore

/// `AGTERM_LOAD_CHECK=1`: prints agterm's CPU use with eight tabs: at rest, with the seven hidden ones
/// printing the way a working agent does, and with the one on screen printing too. Use an optimized build.
/// A larger number keeps them all printing for that many minutes and prints agterm's memory too.
/// AGTERM_LOAD_REDRAW_ONLY=1 keeps the scrollback fixed to isolate redraw costs.
extension SelfTest {
    static func loadCheck(_ controller: MainWindowController, minutes: Int) {
        setbuf(stdout, nil)
        // A spinner title and two redrawn lines, ten times a second, and now and then a new line.
        let history = ProcessInfo.processInfo.environment["AGTERM_LOAD_REDRAW_ONLY"] == "1"
            ? "" : #"[ $((i%20)) = 0 ] && printf '\r\n\n'; "#
        let agent = #"i=0; while [ $i -lt 100000 ]; do i=$((i+1)); printf '\033]0;\342\240\213 Load %s\007\r\033[2K\342\234\273 Working %s\033[1A\r\033[2K line\033[1B' $((i/10)) $i; \#(history)sleep 0.1; done"#
        for _ in 1..<8 { controller.newTab() }
        controller.focus(controller.sessions[0].tabID)
        controller.showWindow(nil)
        Task { @MainActor in
            func measure(_ what: String) async {
                try? await Task.sleep(for: .seconds(4))
                let before = cpuSeconds(), start = Date()
                try? await Task.sleep(for: .seconds(12))
                print(String(format: "load %@: %.1f%% CPU", what, (cpuSeconds() - before) / Date().timeIntervalSince(start) * 100))
            }
            await measure("at rest")
            for tab in controller.sessions.dropFirst() { tab.view.send(txt: agent + "\r") }
            await measure("7 hidden tabs working")
            controller.sessions[0].view.send(txt: agent + "\r")
            await measure("the visible tab working too")
            for minute in stride(from: 1, through: minutes, by: 1) where minutes > 1 {
                try? await Task.sleep(for: .seconds(44))
                await measure("minute \(minute), \(memoryMB()) MB")
            }
            exit(0)
        }
    }

    /// What Activity Monitor calls Memory.
    private static func memoryMB() -> Int {
        var info = rusage_info_v4()
        let read = withUnsafeMutablePointer(to: &info) { pointer in
            pointer.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) { proc_pid_rusage(getpid(), RUSAGE_INFO_V4, $0) }
        }
        return read == 0 ? Int(info.ri_phys_footprint / 1_048_576) : -1
    }

    private static func cpuSeconds() -> Double {
        var usage = rusage()
        getrusage(RUSAGE_SELF, &usage)
        func seconds(_ t: timeval) -> Double { Double(t.tv_sec) + Double(t.tv_usec) / 1e6 }
        return seconds(usage.ru_utime) + seconds(usage.ru_stime)
    }
}
#endif
