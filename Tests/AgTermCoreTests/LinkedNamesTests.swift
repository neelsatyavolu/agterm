import AgTermCore
import XCTest

final class LinkedNamesTests: XCTestCase {
    func testPairedComputersAreNotOfferedAgain() {
        let all = [(id: "1", name: "Studio"), (id: "2", name: "Air"), (id: "3", name: "Old name")]
        XCTAssertEqual(LinkedNames.unpaired(all, paired: ["studio", "New name"], linked: ["3": "New name"]), [1])
        XCTAssertEqual(LinkedNames.unpaired(all, paired: [], linked: ["3": "New name"]), [0, 1, 2])
    }

    func testTwoComputersWithOneName() {
        let all = [(id: "1", name: "Mac"), (id: "2", name: "Mac")]
        XCTAssertEqual(LinkedNames.unpaired(all, paired: ["Mac"], linked: ["1": "Mac"]), [1])
        XCTAssertTrue(LinkedNames.isAnothers("Mac", id: "2", linked: ["1": "Mac"]))
        XCTAssertFalse(LinkedNames.isAnothers("Mac", id: "1", linked: ["1": "Mac"]))
        // Signed in again, so it has a new id: still the paired one.
        XCTAssertEqual(LinkedNames.unpaired([(id: "9", name: "Mac")], paired: ["Mac"], linked: ["1": "Mac"]), [])
    }
}
