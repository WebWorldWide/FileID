import Foundation
import Testing
import FileIDShared
@testable import FileID

@MainActor
@Suite("A bulk waiter and the engine's command_decode_failed error")
struct BulkResultDecodeFailureTests {
    private func decodeFailed(_ id: String?) -> IPCEvent {
        IPCEvent(payload: .error(EngineError(kind: "command_decode_failed", message: "The engine could not read a command.", commandID: id)))
    }

    private func waiter(_ engine: EngineClient, commandID: String) async -> Task<BulkActionResult?, Never> {
        let signal = engine.bulkActionResultSignal
        let task = Task { await engine.bulkActionResult(after: signal, prefix: "trashFiles", commandID: commandID, timeout: .seconds(60)) }
        for _ in 0..<20 { await Task.yield() }
        return task
    }

    @Test func aMatchingIDEndsTheWaitAtOnce() async {
        let engine = EngineClient()
        let started = ContinuousClock.now
        let task = await waiter(engine, commandID: "sent")
        engine.handleEvent(decodeFailed("sent"))
        #expect(await task.value == nil)
        #expect(ContinuousClock.now - started < .seconds(10))
    }

    @Test func anotherCommandsFailureLeavesTheWaiterForItsResult() async {
        let engine = EngineClient()
        let task = await waiter(engine, commandID: "sent")
        engine.handleEvent(decodeFailed("other"))
        engine.handleEvent(decodeFailed(nil))
        engine.handleEvent(IPCEvent(payload: .error(EngineError(kind: "db_failed", message: "x", commandID: "sent"))))
        engine.handleEvent(IPCEvent(payload: .bulkActionResult(
            BulkActionResult(action: "trashFiles:batch", succeeded: 2, failed: 0, messages: [], commandID: "sent"))))
        let result = await task.value
        #expect(result?.succeeded == 2)
        #expect(result?.commandID == "sent")
    }
}
