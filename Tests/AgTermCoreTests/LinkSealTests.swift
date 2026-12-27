// Linux has no CryptoKit, and cloud machines aren't linked this way.
#if canImport(CryptoKit)
@testable import AgTermCore
import XCTest

final class LinkSealTests: XCTestCase {
    /// `windows-worker/src/link_seal.rs` has the same key; each side opens a text the other sealed
    /// (`PRINT_SEAL=1` prints a new one).
    static let rawKey = Data((1...32).map(UInt8.init))

    func testOnlyTheAskerReadsIt() throws {
        let asker = LinkSeal.Asker()
        let sealed = try LinkSeal.seal("agterm-mac:abc", to: asker.publicKey)
        XCTAssertFalse(sealed.contains("abc"))
        XCTAssertEqual(try asker.open(sealed), "agterm-mac:abc")
        XCTAssertThrowsError(try LinkSeal.Asker().open(sealed))
        var changed = Array(sealed)
        changed[60] = changed[60] == "A" ? "B" : "A"
        XCTAssertThrowsError(try asker.open(String(changed)))
        XCTAssertThrowsError(try asker.open("short"))
        XCTAssertThrowsError(try LinkSeal.seal("x", to: "nonsense"))
    }

    func testBothSidesShowTheSameCode() {
        let asker = LinkSeal.Asker()
        let code = LinkSeal.matchCode(asker.publicKey)
        XCTAssertEqual(code, LinkSeal.matchCode(asker.publicKey))
        XCTAssertNotEqual(code, LinkSeal.matchCode(LinkSeal.Asker().publicKey))
        XCTAssertNotNil(code.range(of: "^[A-HJ-NP-Z2-9]{4}-[A-HJ-NP-Z2-9]{4}$", options: .regularExpression))
    }

    func testAgreesWithWindows() throws {
        let asker = try LinkSeal.Asker(rawKey: Self.rawKey)
        XCTAssertEqual(asker.publicKey, "B6N8vBQgk8i3VdwbEOhstCY3StFqqFPtC9_AsrhtHHw")
        XCTAssertEqual(LinkSeal.matchCode(asker.publicKey), "LWXR-4BQ4")
        let sealed = "DrHiIezmnk12iDldk2DW3MtCITmZkv38TTK__jXo6xIdAvuhjcmpnyH77zGxC0pa5uprWy1DrreRt1pkG_aAsTkqTybiQovk9dNXxQKN"
        XCTAssertEqual(try asker.open(sealed), "agterm-mac:from-pc")
        if ProcessInfo.processInfo.environment["PRINT_SEAL"] != nil {
            print("SEAL", LinkSeal.matchCode(asker.publicKey), try LinkSeal.seal("agterm-mac:from-mac", to: asker.publicKey))
        }
    }
}
#endif
