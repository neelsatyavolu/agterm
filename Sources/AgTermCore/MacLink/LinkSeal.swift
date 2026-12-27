#if canImport(CryptoKit)
import CryptoKit
import Foundation

/// How one of your computers hands another its pairing code through agterm Teams without the server
/// being able to read it (docs/my-machines.md). The asking computer sends a one-time X25519 key; the
/// other seals its code to that key. `windows-worker/src/link_seal.rs` does the same.
/// Sealed: base64url of the sealer's own one-time key (32 bytes), then AES-256-GCM's nonce, text and tag.
public enum LinkSeal {
    private static let info = Data("agterm-link-v1".utf8)
    private static let keyLength = 32
    /// No 0, 1, I or O, which look alike.
    private static let alphabet = Array("ABCDEFGHJKLMNPQRSTUVWXYZ23456789")

    public struct Asker: Sendable {
        private let key: Curve25519.KeyAgreement.PrivateKey

        public init() { key = Curve25519.KeyAgreement.PrivateKey() }

        init(rawKey: Data) throws { key = try Curve25519.KeyAgreement.PrivateKey(rawRepresentation: rawKey) }

        /// Sent with the request.
        public var publicKey: String { MacPairing.base64url(key.publicKey.rawRepresentation) }

        /// The text sealed to this key; throws if it was sealed to another or changed on the way.
        public func open(_ sealed: String) throws -> String {
            guard let data = MacPairing.data(base64url: sealed), data.count > LinkSeal.keyLength else { throw CocoaError(.coderReadCorrupt) }
            let theirs = try Curve25519.KeyAgreement.PublicKey(rawRepresentation: data.prefix(LinkSeal.keyLength))
            let secret = try LinkSeal.key(key.sharedSecretFromKeyAgreement(with: theirs), asker: key.publicKey, sealer: theirs)
            let text = try AES.GCM.open(AES.GCM.SealedBox(combined: data.dropFirst(LinkSeal.keyLength)), using: secret)
            return String(decoding: text, as: UTF8.self)
        }
    }

    public static func seal(_ text: String, to publicKey: String) throws -> String {
        guard let raw = MacPairing.data(base64url: publicKey), raw.count == keyLength else { throw CocoaError(.coderReadCorrupt) }
        let asker = try Curve25519.KeyAgreement.PublicKey(rawRepresentation: raw)
        let mine = Curve25519.KeyAgreement.PrivateKey()
        let secret = try key(mine.sharedSecretFromKeyAgreement(with: asker), asker: asker, sealer: mine.publicKey)
        guard let box = try AES.GCM.seal(Data(text.utf8), using: secret).combined else { throw CocoaError(.coderInvalidValue) }
        return MacPairing.base64url(mine.publicKey.rawRepresentation + box)
    }

    /// "K7QF-2MXA", shown on both computers: the same key gives the same code, so a request that isn't
    /// yours, or a key swapped on the way, shows another.
    public static func matchCode(_ publicKey: String) -> String {
        let bits = CryptoKit.SHA256.hash(data: Data(publicKey.utf8)).prefix(5).reduce(UInt64(0)) { $0 << 8 | UInt64($1) }
        let letters = (0..<8).map { alphabet[Int(bits >> (35 - 5 * UInt64($0)) & 31)] }
        return String(letters[0..<4]) + "-" + String(letters[4..<8])
    }

    private static func key(_ shared: SharedSecret, asker: Curve25519.KeyAgreement.PublicKey,
                            sealer: Curve25519.KeyAgreement.PublicKey) throws -> SymmetricKey {
        shared.hkdfDerivedSymmetricKey(using: CryptoKit.SHA256.self, salt: asker.rawRepresentation + sealer.rawRepresentation,
                                       sharedInfo: info, outputByteCount: 32)
    }
}
#endif
