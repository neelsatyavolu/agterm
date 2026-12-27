import AgTermCore
import Foundation

/// The app's own socket for showing its tabs on another Mac (docs/pc-tabs.md): `SharedTabs` in the
/// app answers there, and the worker passes a paired Mac's connection on to it. The sessions helper
/// allows one client a tab, and the app is that client, so the app is what shares them.
public struct WindowSocket {
    /// How long agterm may take to open when another Mac asks to see its tabs.
    private static let start: TimeInterval = 15

    struct Closed: Error, CustomStringConvertible {
        var description: String { "agterm isn't open on that Mac." }
    }

    private let path: String

    public init(_ path: String) { self.path = path }

    /// Off the caller's thread, since opening agterm takes seconds.
    func connect(opening: Bool, done: @escaping (Result<WireConnection, Error>) -> Void) {
        let path = self.path
        DispatchQueue.global(qos: .userInitiated).async {
            if let connection = try? WireConnection.connect(path: path) { return done(.success(connection)) }
            guard opening, Self.openApp() else { return done(.failure(Closed())) }
            let deadline = Date().addingTimeInterval(Self.start)
            while Date() < deadline {
                usleep(200_000)
                if let connection = try? WireConnection.connect(path: path) { return done(.success(connection)) }
            }
            done(.failure(Closed()))
        }
    }

    /// Opens the app this helper is part of, as from the Dock.
    private static func openApp() -> Bool {
        guard Bundle.main.bundlePath.hasSuffix(".app") else { return false }
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/usr/bin/open")
        process.arguments = [Bundle.main.bundlePath]
        return (try? process.run()) != nil
    }

    static func asksToOpen(_ message: WireMessage) -> Bool {
        guard case .call(let data) = message, let call = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] else { return false }
        return (call["params"] as? [String: Any])?["start"] as? Bool == true
    }

    /// What to say to `message` when the window can't be reached.
    static func refusal(of message: WireMessage, _ why: String) -> WireMessage {
        guard case .call(let data) = message else { return .error(why) }
        let id = ((try? JSONSerialization.jsonObject(with: data)) as? [String: Any])?["id"] ?? NSNull()
        return .reply((try? JSONSerialization.data(withJSONObject: ["id": id, "error": why])) ?? Data())
    }
}

/// Accepts connections at a Unix socket from this user's processes.
public final class WireListener {
    private let path: String
    private let source: FDSource.Source

    /// Listens at `path`, replacing a socket file a previous run left behind. `accepted` is called on `queue`.
    public init(path: String, queue: DispatchQueue, accepted: @escaping (WireConnection) -> Void) throws {
        self.path = path
        try SessionPaths.prepareDirectory((path as NSString).deletingLastPathComponent)
        if (try? FileManager.default.attributesOfItem(atPath: path)[.type] as? FileAttributeType) == .typeSocket { unlink(path) }
        let fd = try UnixSocket.listen(path: path)
        source = FDSource.read(fd, queue: queue)
        source.setEventHandler {
            while true {
                let client = accept(fd, nil, nil)
                guard client >= 0 else { return }
                UnixSocket.configure(client)
                guard (try? UnixSocket.requirePeer(client, uid: getuid())) != nil else { _ = close(client); continue }
                accepted(WireConnection(fd: client))
            }
        }
        source.setCancelHandler { close(fd) }
        source.resume()
    }

    public func stop() {
        source.cancel()
        unlink(path)
    }
}
