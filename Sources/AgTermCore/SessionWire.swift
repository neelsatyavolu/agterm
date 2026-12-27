import Foundation

/// The protocol between the app and the sessions helper (`agterm --sessions-helper`), which owns every tab's shell.
/// Frames travel over a Unix socket: 4-byte big-endian length, 1-byte tag, payload.
public enum SessionWire {
    public static let protocolVersion = 1
    /// Largest accepted length field (tag + payload).
    public static let maxFrameLength = 16 * 1024 * 1024
    /// The `error` text a client gets when another client attaches to its session; it must not reattach.
    public static let superseded = "superseded"
}

public struct SpawnRequest: Codable, Equatable {
    public var executable: String
    public var argv: [String]
    /// `KEY=VALUE` entries.
    public var env: [String]
    public var cwd: String
    public var cols: UInt16
    public var rows: UInt16

    public init(executable: String, argv: [String], env: [String], cwd: String, cols: UInt16, rows: UInt16) {
        self.executable = executable
        self.argv = argv
        self.env = env
        self.cwd = cwd
        self.cols = cols
        self.rows = rows
    }
}

public struct SessionInfo: Codable, Equatable {
    public var id: String
    public var pid: Int32
    public var cwd: String
    public var startedAt: Date
    /// A client is showing it (another agterm, say). Helpers from before this field send none,
    /// which reads as false; older apps ignore it.
    public var attached: Bool

    public init(id: String, pid: Int32, cwd: String, startedAt: Date, attached: Bool = false) {
        self.id = id
        self.pid = pid
        self.cwd = cwd
        self.startedAt = startedAt
        self.attached = attached
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        pid = try c.decode(Int32.self, forKey: .pid)
        cwd = try c.decode(String.self, forKey: .cwd)
        startedAt = try c.decode(Date.self, forKey: .startedAt)
        attached = try c.decodeIfPresent(Bool.self, forKey: .attached) ?? false
    }
}

/// A terminal size, as a client without the pty (over the network) reports it with `resize`.
public struct WindowSize: Codable, Equatable {
    public var cols: UInt16
    public var rows: UInt16
    /// Pixels, which some programs read; 0 if unknown.
    public var width: UInt16
    public var height: UInt16

    public init(cols: UInt16, rows: UInt16, width: UInt16 = 0, height: UInt16 = 0) {
        self.cols = cols
        self.rows = rows
        self.width = width
        self.height = height
    }
}

/// What a session's pty has in the foreground, as a cloud machine's helper reports it (`inspect`):
/// the app can't look at processes there itself.
public struct ForegroundInfo: Codable, Equatable {
    /// The foreground process group on that machine, or the shell's pid when it is the shell.
    public var pid: Int32
    public var isShell: Bool
    public var name: String
    public var argv: [String]
    /// The foreground process's folder, else the shell's.
    public var cwd: String?
    /// Claude Code's record of its session, when Claude is in the foreground.
    public var claudeSessionID: String?
    public var claudeBusy: Bool?
    /// The conversation Codex has open (its rollout file's id), when Codex is in the foreground.
    public var codexSessionID: String?

    public init(pid: Int32, isShell: Bool, name: String, argv: [String], cwd: String?,
                claudeSessionID: String? = nil, claudeBusy: Bool? = nil, codexSessionID: String? = nil) {
        self.pid = pid
        self.isShell = isShell
        self.name = name
        self.argv = argv
        self.cwd = cwd
        self.claudeSessionID = claudeSessionID
        self.claudeBusy = claudeBusy
        self.codexSessionID = codexSessionID
    }
}

public enum WireMessage: Equatable {
    case hello(version: Int, build: String)
    case list
    case sessions([SessionInfo])
    case spawn(SpawnRequest)
    case attach(id: String)
    case attached(SessionInfo)
    /// Screen history sent right after `attached`; raw bytes.
    case replay(Data)
    /// Live terminal bytes; raw.
    case output(Data)
    case exited(id: String, status: Int32)
    case kill(id: String, signal: Int32)
    case shutdownIfIdle
    case error(String)
    /// Keystrokes for the attached session's shell, from a client that has no pty descriptor
    /// (one connected through the gateway); raw. Helpers before cloud sessions skip it.
    case input(Data)
    /// The attached session's new size, from a client that has no pty descriptor.
    case resize(WindowSize)
    /// A gateway client's first frame: the account token. The gateway never forwards it.
    case auth(token: String)
    /// Asks what the attached session has in the foreground; answered with `foreground`.
    case inspect
    case foreground(ForegroundInfo)
    /// Runs a command on the gateway's machine with plain pipes, not a pty (rsync's other end,
    /// when moving tabs). Its stdin comes as `input` (empty: end of input), its stdout goes out
    /// as `output` and its stderr as `stderr`, then `exited`. The connection is used for nothing else.
    case exec(argv: [String])
    case stderr(Data)
    /// Signals the attached session's foreground job (an agent), leaving the shell, for a client
    /// that has no pty descriptor to find the job with.
    case signalForeground(Int32)
    /// A question to a paired PC about its tabs, and its answer, as JSON (`ComputerTabs`).
    case call(Data)
    case reply(Data)
}

public enum WireFrameError: Error, Equatable {
    case frameTooLarge(Int)
    case badPayload
}

public enum WireFrame {
    /// Tags are a contract between app and helper versions: never renumber, only add.
    private enum Tag: UInt8 {
        case hello = 1, list = 2, sessions = 3, spawn = 4, attach = 5, attached = 6
        case replay = 7, output = 8, exited = 9, kill = 10, shutdownIfIdle = 11, error = 12
        case input = 13, resize = 14, auth = 15, inspect = 16, foreground = 17, exec = 18, stderr = 19, signalForeground = 20
        case call = 21, reply = 22
    }

    private struct Hello: Codable { var version: Int; var build: String }
    private struct SessionID: Codable { var id: String }
    private struct Exited: Codable { var id: String; var status: Int32 }
    private struct Kill: Codable { var id: String; var signal: Int32 }
    private struct Signal: Codable { var signal: Int32 }

    /// Largest payload one frame can carry. Senders split larger `output` and `replay` data
    /// into several frames, which receivers feed in order.
    public static let maxPayload = SessionWire.maxFrameLength - 1

    public static func encode(_ m: WireMessage) -> Data {
        let (tag, payload) = parts(of: m)
        precondition(payload.count <= maxPayload, "wire payload of \(payload.count) bytes exceeds \(maxPayload)")
        var frame = Data(capacity: 5 + payload.count)
        let length = UInt32(1 + payload.count)
        for shift in stride(from: 24, through: 0, by: -8) { frame.append(UInt8((length >> UInt32(shift)) & 0xff)) }
        frame.append(tag.rawValue)
        frame.append(payload)
        return frame
    }

    /// Takes one complete frame off the front of `buffer`. Returns nil, leaving `buffer` alone, while the frame is incomplete.
    /// Frames with a tag this version doesn't know come from a newer app or helper; they are
    /// taken off and skipped, so old and new versions keep talking (see AGENTS.md).
    /// After any throw the caller must drop the connection: the buffer is left as-is, so retrying would fail forever.
    public static func decode(_ buffer: inout Data) throws -> WireMessage? {
        while true {
            let base = buffer.startIndex
            guard buffer.count >= 4 else { return nil }
            let length = buffer[base..<base + 4].reduce(0) { ($0 << 8) | Int($1) }
            guard length <= SessionWire.maxFrameLength else { throw WireFrameError.frameTooLarge(length) }
            guard length >= 1 else { throw WireFrameError.badPayload }
            guard buffer.count >= 4 + length else { return nil }
            guard let tag = Tag(rawValue: buffer[base + 4]) else {
                buffer.removeSubrange(base..<base + 4 + length)
                continue
            }
            let payload = Data(buffer[base + 5..<base + 4 + length])
            let message = try message(tag: tag, payload: payload)
            buffer.removeSubrange(base..<base + 4 + length)
            return message
        }
    }

    private static func parts(of m: WireMessage) -> (Tag, Data) {
        switch m {
        case .hello(let version, let build): return (.hello, json(Hello(version: version, build: build)))
        case .list: return (.list, Data())
        case .sessions(let infos): return (.sessions, json(infos))
        case .spawn(let request): return (.spawn, json(request))
        case .attach(let id): return (.attach, json(SessionID(id: id)))
        case .attached(let info): return (.attached, json(info))
        case .replay(let bytes): return (.replay, bytes)
        case .output(let bytes): return (.output, bytes)
        case .exited(let id, let status): return (.exited, json(Exited(id: id, status: status)))
        case .kill(let id, let signal): return (.kill, json(Kill(id: id, signal: signal)))
        case .shutdownIfIdle: return (.shutdownIfIdle, Data())
        case .error(let text): return (.error, Data(text.utf8))
        case .input(let bytes): return (.input, bytes)
        case .resize(let size): return (.resize, json(size))
        case .auth(let token): return (.auth, Data(token.utf8))
        case .inspect: return (.inspect, Data())
        case .foreground(let info): return (.foreground, json(info))
        case .exec(let argv): return (.exec, json(argv))
        case .stderr(let bytes): return (.stderr, bytes)
        case .signalForeground(let signal): return (.signalForeground, json(Signal(signal: signal)))
        case .call(let bytes): return (.call, bytes)
        case .reply(let bytes): return (.reply, bytes)
        }
    }

    private static func message(tag: Tag, payload: Data) throws -> WireMessage {
        switch tag {
        case .hello: let h: Hello = try object(payload); return .hello(version: h.version, build: h.build)
        case .list: return .list
        case .sessions: return .sessions(try object(payload))
        case .spawn: return .spawn(try object(payload))
        case .attach: return .attach(id: try object(payload, as: SessionID.self).id)
        case .attached: return .attached(try object(payload))
        case .replay: return .replay(payload)
        case .output: return .output(payload)
        case .exited: let e: Exited = try object(payload); return .exited(id: e.id, status: e.status)
        case .kill: let k: Kill = try object(payload); return .kill(id: k.id, signal: k.signal)
        case .shutdownIfIdle: return .shutdownIfIdle
        case .error: return .error(String(decoding: payload, as: UTF8.self))
        case .input: return .input(payload)
        case .resize: return .resize(try object(payload))
        case .auth: return .auth(token: String(decoding: payload, as: UTF8.self))
        case .inspect: return .inspect
        case .foreground: return .foreground(try object(payload))
        case .exec: return .exec(argv: try object(payload))
        case .stderr: return .stderr(payload)
        case .signalForeground: return .signalForeground(try object(payload, as: Signal.self).signal)
        case .call: return .call(payload)
        case .reply: return .reply(payload)
        }
    }

    private static func json<T: Encodable>(_ value: T) -> Data {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys]
        encoder.dateEncodingStrategy = .iso8601
        // These types always encode; an empty payload would fail decode loudly rather than corrupt state.
        return (try? encoder.encode(value)) ?? Data()
    }

    private static func object<T: Decodable>(_ payload: Data, as type: T.Type = T.self) throws -> T {
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .iso8601
        do { return try decoder.decode(T.self, from: payload) } catch { throw WireFrameError.badPayload }
    }
}
