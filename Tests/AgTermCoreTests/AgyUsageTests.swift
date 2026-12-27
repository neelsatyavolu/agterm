import XCTest
@testable import AgTermCore

final class AgyUsageTests: XCTestCase {
    private typealias Proto = AgyTimelineTests

    private func call(_ model: String, input: Int, output: Int, cached: Int? = nil) -> Data {
        var counts: [Proto.Field] = [.int(1, 1532), .int(2, input), .int(3, output)]
        if let cached { counts.append(.int(5, cached)) }
        return Proto.encode([.message(1, [.message(4, counts), .text(19, model)])])
    }

    func testTokensModelAndCost() throws {
        var usage = AgyUsage()
        usage.add(generation: 0, call("gemini-9-neon", input: 1_000_000, output: 100_000))
        usage.add(generation: 1, call("gemini-9-neon", input: 0, output: 5, cached: 1_000_000))
        // The last call is read again once it's finished.
        XCTAssertEqual(usage.nextGeneration, 1)
        usage.add(generation: 1, call("gemini-9-neon", input: 0, output: 100_000, cached: 1_000_000))
        XCTAssertEqual(usage.tokens, 1_200_000)
        XCTAssertEqual(usage.model, "gemini-9-neon")
        XCTAssertEqual(ModelName.short("gemini-9-neon"), "Gemini 9 Neon")
        let row = #"{"data":[{"id":"google/gemini-9-neon","pricing":{"prompt":"0.000003","completion":"0.000015","input_cache_read":"0.0000003"}}]}"#
        let prices = PriceCatalog(entries: try PriceCatalog.entries(fromOpenRouter: JSONValue.parse(row)?["data"]?.array ?? []), fetchedAt: Date())
        let cost = usage.cost(prices)
        XCTAssertEqual(cost.usd, 3 + 3 + 0.3, accuracy: 0.0001)
        XCTAssertFalse(cost.incomplete)
        XCTAssertTrue(usage.cost(.builtIn).incomplete)
    }

    /// Two calls at once: the first can get its counts after the second.
    func testACallThatFinishesLateIsReadAgain() {
        var usage = AgyUsage()
        usage.add(generation: 5, Data())
        usage.add(generation: 6, call("gemini-4-neon", input: 10, output: 1))
        XCTAssertEqual(usage.nextGeneration, 5)
        usage.add(generation: 5, call("gemini-4-neon", input: 20, output: 2))
        XCTAssertEqual(usage.nextGeneration, 6)
        XCTAssertEqual(usage.tokens, 33)
        usage.add(generation: 7, Data())
        usage.add(generation: 15, call("gemini-4-neon", input: 1, output: 1))
        XCTAssertEqual(usage.nextGeneration, 15, "a failed call isn't waited for forever")
    }

    func testACallWithoutCountsYetAndGarbage() {
        var usage = AgyUsage()
        usage.add(generation: 3, Data([0xFF, 0x01, 0x02]))
        XCTAssertEqual(usage, { var u = AgyUsage(); u.add(generation: 3, Data()); return u }())
        XCTAssertEqual(usage.tokens, 0)
        XCTAssertNil(usage.model)
    }

    func testLinesChangedCountOnceAndOnlyWhenDone() {
        let edit = Proto.call("1", "write_to_file", #"{"TargetFile":"/a","CodeContent":"x\ny\nz"}"#)
        var usage = AgyUsage()
        usage.add(steps: [Proto.user(0, "hi"), Proto.reply(1, calls: [edit]), Proto.run(2, edit, status: 2)])
        XCTAssertEqual(usage.firstPrompt, "hi")
        XCTAssertEqual(usage.added, 0)
        XCTAssertEqual(usage.nextStep, 2, "the running step is read again")
        usage.add(steps: [Proto.run(2, edit, output: "ok")])
        usage.add(steps: [])
        XCTAssertEqual(usage.added, 3)
        XCTAssertEqual(usage.nextStep, 3)
    }
}
