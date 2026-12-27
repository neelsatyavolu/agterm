import XCTest
@testable import AgTermCore

final class ComputerTabsTests: XCTestCase {
    func testReadsAList() throws {
        let json = #"{"id":1,"result":{"stamp":"ab","tabs":[{"tab_id":"t","title":"Fix","shell":"Ubuntu","cwd":"/home/me/app","branch":null,"agent":"claude","status":"needs_you","need":"Run tests?","unread":false,"model":"Opus 5","tokens":1200,"cost_usd":1.5,"cost_is_partial":false,"added":3,"removed":1}]}}"#
        let list: ComputerTabs.List = try ComputerTabs.result(Data(json.utf8))
        XCTAssertEqual(list.stamp, "ab")
        XCTAssertEqual(list.tabs[0].tabStatus, .waiting)
        XCTAssertEqual(list.tabs[0].folder, "app")
        XCTAssertNil(list.shells)
    }

    func testFolderOfAWindowsPath() throws {
        let json = #"{"id":1,"result":{"stamp":"a","tabs":[{"tab_id":"t","title":"T","shell":"PowerShell","cwd":"C:\\Users\\me\\site\\","status":"idle"}]}}"#
        let list: ComputerTabs.List = try ComputerTabs.result(Data(json.utf8))
        XCTAssertEqual(list.tabs[0].folder, "site")
    }

    func testARefusalSaysWhy() {
        let reply = Data(#"{"id":1,"error":"agterm isn't open on this PC."}"#.utf8)
        XCTAssertThrowsError(try ComputerTabs.result(reply, as: ComputerTabs.List.self)) {
            XCTAssertEqual("\($0)", "agterm isn't open on this PC.")
        }
    }

    func testCallsAndRepliesCrossTheWire() throws {
        let call = WireMessage.call(ComputerTabs.call(id: 3, "window.tabs", ["start": true]))
        var buffer = WireFrame.encode(call)
        XCTAssertEqual(try WireFrame.decode(&buffer), call)
    }
}
