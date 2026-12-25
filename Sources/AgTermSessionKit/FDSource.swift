import Foundation

/// Calls a handler on a queue while a descriptor can be read or written, the way a dispatch source
/// does. On Linux it isn't one: libdispatch there (Swift 6.4) can crash the process as a watched
/// terminal or socket hangs up. Its manager thread still uses the source's record after handing out
/// the event, when the source may already be cancelled and freed. `FDSourceTests` shows it.
enum FDSource {
    #if canImport(Darwin)
    typealias Source = any DispatchSourceProtocol

    static func read(_ fd: Int32, queue: DispatchQueue) -> Source { DispatchSource.makeReadSource(fileDescriptor: fd, queue: queue) }
    static func write(_ fd: Int32, queue: DispatchQueue) -> Source { DispatchSource.makeWriteSource(fileDescriptor: fd, queue: queue) }
    #else
    typealias Source = PolledSource

    static func read(_ fd: Int32, queue: DispatchQueue) -> Source { PolledSource(fd: fd, events: Int16(POLLIN), queue: queue) }
    static func write(_ fd: Int32, queue: DispatchQueue) -> Source { PolledSource(fd: fd, events: Int16(POLLOUT), queue: queue) }
    #endif
}

#if !canImport(Darwin)
/// The calls of a dispatch source that `FDSource`'s users make, with the same rules: it starts
/// suspended, and the descriptor is closed only in the cancel handler.
final class PolledSource: @unchecked Sendable {
    fileprivate let fd: Int32
    fileprivate let events: Int16
    private let queue: DispatchQueue
    private let lock = NSLock()
    // Under `lock`.
    private var suspensions = 1
    private var cancelled = false
    /// The handler is queued or running; it's watched again after that.
    private var delivering = false
    private var onEvent: (() -> Void)?
    private var onCancel: (() -> Void)?

    fileprivate init(fd: Int32, events: Int16, queue: DispatchQueue) {
        (self.fd, self.events, self.queue) = (fd, events, queue)
    }

    var isCancelled: Bool { lock.withLock { cancelled } }

    func setEventHandler(handler: @escaping () -> Void) { lock.withLock { onEvent = handler } }
    func setCancelHandler(handler: @escaping () -> Void) { lock.withLock { onCancel = handler } }

    func resume() {
        lock.withLock { suspensions -= 1 }
        watch()
    }

    func suspend() {
        lock.withLock { suspensions += 1 }
        Poller.shared.remove(self)
    }

    func cancel() {
        guard lock.withLock({ () -> Bool in
            defer { cancelled = true }
            return !cancelled
        }) else { return }
        Poller.shared.remove(self)
        // After a handler already running, also on a concurrent queue.
        queue.async(flags: .barrier) { [self] in
            let handler = lock.withLock { () -> (() -> Void)? in
                defer { (onEvent, onCancel) = (nil, nil) }
                return onCancel
            }
            handler?()
        }
    }

    private func watch() {
        // Under the lock, so a suspend or cancel in between can't be undone by this.
        lock.withLock { if suspensions == 0, !cancelled, !delivering { Poller.shared.add(self) } }
    }

    fileprivate func ready() {
        lock.withLock { delivering = true }
        queue.async { [self] in
            let handler = lock.withLock { suspensions == 0 && !cancelled ? onEvent : nil }
            handler?()
            lock.withLock { delivering = false }
            watch()
        }
    }
}

/// One thread that waits on every watched descriptor. Nothing stays registered with the kernel
/// between waits, so a closed descriptor leaves nothing behind.
private final class Poller: @unchecked Sendable {
    static let shared = Poller()

    private let lock = NSLock()
    private var watched: [ObjectIdentifier: PolledSource] = [:]
    /// A byte is on its way to `wakeIn`.
    private var waking = false
    private let wakeOut: Int32
    private let wakeIn: Int32

    private init() {
        var ends: [Int32] = [-1, -1]
        precondition(pipe(&ends) == 0, "no pipe for the poller")
        for end in ends {
            _ = fcntl(end, F_SETFD, FD_CLOEXEC)
            UnixSocket.setNonBlocking(end)
        }
        (wakeOut, wakeIn) = (ends[0], ends[1])
        let thread = Thread { [self] in while true { wait() } }
        thread.name = "agterm.poller"
        thread.start()
    }

    func add(_ source: PolledSource) {
        lock.withLock {
            watched[ObjectIdentifier(source)] = source
            wakeLocked()
        }
    }

    /// The wait under way holds the file open, so its other end would see no close until it's over.
    func remove(_ source: PolledSource) {
        lock.withLock { if watched.removeValue(forKey: ObjectIdentifier(source)) != nil { wakeLocked() } }
    }

    private func wakeLocked() {
        guard !waking else { return }
        waking = true
        var byte: UInt8 = 0
        _ = Foundation.write(wakeIn, &byte, 1)
    }

    private func wait() {
        let sources = lock.withLock { Array(watched.values) }
        var polls = [pollfd(fd: wakeOut, events: Int16(POLLIN), revents: 0)] + sources.map { pollfd(fd: $0.fd, events: $0.events, revents: 0) }
        guard poll(&polls, nfds_t(polls.count), -1) > 0 else {
            // More than the process may have open, or no memory: not worth a busy loop.
            if errno != EINTR { usleep(50_000) }
            return
        }
        if polls[0].revents != 0 {
            lock.withLock {
                var bytes = [UInt8](repeating: 0, count: 16)
                _ = Foundation.read(wakeOut, &bytes, bytes.count)
                waking = false
            }
        }
        for (source, result) in zip(sources, polls.dropFirst()) where result.revents != 0 {
            // Only one still watched: this descriptor may have been closed, and its number used again.
            if lock.withLock({ watched.removeValue(forKey: ObjectIdentifier(source)) }) != nil { source.ready() }
        }
    }
}
#endif
