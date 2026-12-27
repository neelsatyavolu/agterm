import AgTermCore
import AgTermSessionKit
import Foundation

/// A paired PC's or Mac's live tabs, over the same link as its tasks (`MacHost`) and straight to it, with no
/// server between. One connection asks for the tab list and is answered when it changes; the tab on
/// screen has one of its own (`HelperLink`). Nothing runs once `stop` is called.
final class PcLink: SessionEndpoint {
    private static let timeout: TimeInterval = 5
    /// The PC answers within 25 s even when nothing changed; past this it has gone.
    private static let silence: TimeInterval = 40
    /// A Mac's worker from before 1.8.1 never answers about tabs; opening agterm there takes 15 s at most.
    private static let firstAnswer: TimeInterval = 20
    private static let retries: [TimeInterval] = [1, 2, 5, 10, 30]

    let host: MacHost
    /// The tabs, or why they can't be had. Main queue.
    var onUpdate: ((Result<ComputerTabs.List, Error>) -> Void)?

    private let queue = DispatchQueue(label: "agterm.pc-link", qos: .userInitiated)
    // On `queue`.
    private var watch: WireConnection?
    private var stopped = false
    private var failures = 0
    private var deadline: DispatchWorkItem?

    init(_ pairing: MacPairing) { host = MacHost(pairing) }

    func start() { queue.async { self.connectWatch(first: true) } }

    func stop() {
        onUpdate = nil
        queue.async {
            self.stopped = true
            self.deadline?.cancel()
            self.watch?.close()
            self.watch = nil
        }
    }

    // MARK: The tab list

    private func connectWatch(first: Bool) {
        guard !stopped else { return }
        do {
            let connection = try greeted()
            watch = connection
            connection.onMessage = { [weak self, weak connection] message in
                guard let self, let connection, case .reply(let data) = message else { return }
                self.received(data, on: connection)
            }
            connection.onClose = { [weak self, weak connection] in
                guard let self, let connection else { return }
                self.lost(connection, WireError.closed)
            }
            connection.startReading(queue: queue)
            // Opening the PC opens its agterm; coming back after a break doesn't.
            ask(connection, first ? ["start": true] : [:])
        } catch {
            retry(error)
        }
    }

    private func ask(_ connection: WireConnection, _ params: [String: Any]) {
        let first = params["after"] == nil
        try? connection.send(.call(ComputerTabs.call(id: 0, "window.tabs", params)))
        deadline?.cancel()
        let item = DispatchWorkItem { [weak self, weak connection] in
            guard let self, let connection else { return }
            self.lost(connection, first && !self.host.pairing.isWindows ? self.tooOld : WireError.timedOut)
        }
        deadline = item
        queue.asyncAfter(deadline: .now() + (first ? Self.firstAnswer : Self.silence), execute: item)
    }

    private func received(_ data: Data, on connection: WireConnection) {
        guard connection === watch else { return }
        do {
            let list: ComputerTabs.List = try ComputerTabs.result(data)
            failures = 0
            tell(.success(list))
            ask(connection, ["after": list.stamp])
        } catch {
            lost(connection, error)
        }
    }

    private func lost(_ connection: WireConnection, _ error: Error) {
        guard connection === watch else { return }
        watch = nil
        deadline?.cancel()
        connection.close()
        retry(error)
    }

    private func retry(_ error: Error) {
        guard !stopped else { return }
        tell(.failure(error))
        let delay = Self.retries[min(failures, Self.retries.count - 1)]
        failures += 1
        queue.asyncAfter(deadline: .now() + delay) { [weak self] in self?.connectWatch(first: false) }
    }

    private func tell(_ result: Result<ComputerTabs.List, Error>) {
        DispatchQueue.main.async { [weak self] in self?.onUpdate?(result) }
    }

    // MARK: One tab

    struct Answer: Decodable {
        var tab_id: String
        /// `window.close` left the tab open: something is running in it.
        var running: Bool?
    }

    /// Asks the PC to do something with its tabs; the answer comes on the main queue.
    func call(_ method: String, _ params: [String: Any], done: ((Result<Answer, Error>) -> Void)? = nil) {
        DispatchQueue.global(qos: .userInitiated).async {
            let result = Result<Answer, Error> {
                let connection = try self.greeted()
                defer { connection.close() }
                try connection.send(.call(ComputerTabs.call(id: 1, method, params)))
                while true {
                    if case .reply(let data) = try connection.receive(timeout: 20) { return try ComputerTabs.result(data, as: Answer.self) }
                }
            }
            DispatchQueue.main.async { done?(result) }
        }
    }

    /// Shows tab `id`. Its link is made on the main queue, where its output is wanted from the start.
    func attach(_ id: String, done: @escaping (Result<HelperLink, Error>) -> Void) {
        DispatchQueue.global(qos: .userInitiated).async {
            let result = Result { try self.attached(id) }
            DispatchQueue.main.async {
                done(result.map { HelperLink(endpoint: self, connection: $0.0, info: $0.1, ptyFd: nil, showReplay: true) })
            }
        }
    }

    func reattach(id: String) throws -> (WireConnection, Int32?) { (try attached(id).0, nil) }

    private func attached(_ id: String) throws -> (WireConnection, SessionInfo) {
        let connection = try greeted()
        do {
            try connection.send(.attach(id: id))
            switch try connection.receive(timeout: Self.timeout) {
            case .attached(let info): return (connection, info)
            case .error(let text): throw WireError.remote(text)
            default: throw WireError.unexpectedReply
            }
        } catch {
            connection.close()
            throw error
        }
    }

    private var tooOld: ComputerTabs.Failure {
        let name = host.pairing.name
        guard host.pairing.isWindows else { return ComputerTabs.Failure("Update agterm on \(name) and open it once.") }
        return ComputerTabs.Failure("Update agterm on \(name), then turn on \u{201C}Let my other computers use this PC\u{201D} in its Settings → Computers.")
    }

    /// Connected, and sure the PC's agterm can show its tabs: agterm-worker.exe and agterm before
    /// 1.7 run tasks but never answer `hello`.
    private func greeted() throws -> WireConnection {
        let connection = try host.connect()
        do {
            _ = try connection.handshake(build: SessionHelper.buildID, timeout: Self.timeout)
            return connection
        } catch WireError.timedOut {
            connection.close()
            throw tooOld
        } catch {
            connection.close()
            throw error
        }
    }
}
