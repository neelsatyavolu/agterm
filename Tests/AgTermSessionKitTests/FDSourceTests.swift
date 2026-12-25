import XCTest
@testable import AgTermSessionKit

final class FDSourceTests: XCTestCase {
    private let queue = DispatchQueue(label: "test.fd-source")

    private func pair() -> (Int32, Int32) {
        var ends: [Int32] = [-1, -1]
        XCTAssertEqual(socketpair(AF_UNIX, UnixSocket.streamType, 0, &ends), 0)
        return (ends[0], ends[1])
    }

    /// With dispatch sources this crashed the test process on Linux within a few seconds.
    func testManyHangUpsInARow() {
        // Not made with 24: one released below the count it was made with traps.
        let slots = DispatchSemaphore(value: 0)
        for _ in 0..<24 { slots.signal() }
        let end = Date().addingTimeInterval(3)
        while Date() < end {
            guard slots.wait(timeout: .now() + 5) == .success else { return XCTFail("a hang-up went unseen") }
            var ours: Int32 = -1, theirs: Int32 = -1
            // A Mac is slow to make terminals, and hasn't the bug.
            #if canImport(Darwin)
            (ours, theirs) = pair()
            #else
            XCTAssertEqual(openpty(&ours, &theirs, nil, nil, nil), 0)
            #endif
            let (fd, other) = (ours, theirs)
            queue.async { [queue] in
                let source = FDSource.read(fd, queue: queue)
                source.setEventHandler { source.cancel() }
                source.setCancelHandler {
                    close(fd)
                    slots.signal()
                }
                source.resume()
                DispatchQueue.global().async { close(other) }
            }
        }
        for _ in 0..<24 { XCTAssertEqual(slots.wait(timeout: .now() + 5), .success, "every one ends") }
    }

    func testSuspendHoldsEventsAndCancelEndsThem() {
        let (ours, theirs) = pair()
        defer { close(theirs) }
        let read = expectation(description: "read"), closed = expectation(description: "closed")
        var events = 0
        let source = FDSource.read(ours, queue: queue)
        source.setEventHandler {
            var byte: UInt8 = 0
            XCTAssertEqual(Foundation.read(ours, &byte, 1), 1)
            events += 1
            if events == 2 { read.fulfill() }
        }
        source.setCancelHandler {
            close(ours)
            closed.fulfill()
        }
        source.resume()
        source.suspend()
        XCTAssertEqual(Foundation.write(theirs, "ab", 2), 2)
        Thread.sleep(forTimeInterval: 0.1)
        queue.sync { XCTAssertEqual(events, 0) }
        source.resume()
        wait(for: [read], timeout: 5) // Both bytes, though the handler took one at a time.
        XCTAssertFalse(source.isCancelled)
        source.cancel()
        source.cancel()
        wait(for: [closed], timeout: 5)
        XCTAssertTrue(source.isCancelled)
        queue.sync { XCTAssertEqual(events, 2) }
    }

    func testClosingAWatchedDescriptorEndsTheOtherSide() {
        let (ours, theirs) = pair()
        defer { close(theirs) }
        let source = FDSource.read(ours, queue: queue)
        source.setEventHandler {}
        source.setCancelHandler { close(ours) }
        source.resume()
        Thread.sleep(forTimeInterval: 0.1)
        source.cancel()
        var poller = pollfd(fd: theirs, events: Int16(POLLIN), revents: 0)
        XCTAssertEqual(poll(&poller, 1, 2000), 1)
        var byte: UInt8 = 0
        XCTAssertEqual(Foundation.read(theirs, &byte, 1), 0)
    }

    func testWriteWaitsForRoom() {
        let (ours, theirs) = pair()
        defer { close(theirs) }
        UnixSocket.setNonBlocking(ours)
        let chunk = [UInt8](repeating: 1, count: 64 * 1024)
        var sent = 0
        while case let count = Foundation.write(ours, chunk, chunk.count), count > 0 { sent += count }
        let room = expectation(description: "room"), closed = expectation(description: "closed")
        let source = FDSource.write(ours, queue: queue)
        var writable = false
        source.setEventHandler {
            guard !writable else { return }
            writable = true
            room.fulfill()
            source.cancel()
        }
        source.setCancelHandler {
            close(ours)
            closed.fulfill()
        }
        source.resume()
        Thread.sleep(forTimeInterval: 0.1)
        queue.sync { XCTAssertFalse(writable) }
        var buffer = chunk
        while sent > 0 { sent -= Foundation.read(theirs, &buffer, buffer.count) }
        wait(for: [room, closed], timeout: 5)
    }
}
