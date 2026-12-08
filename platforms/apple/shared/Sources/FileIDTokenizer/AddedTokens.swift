/// Finds added tokens in raw text the way one regex alternation over all of them would: the leftmost
/// match wins, and at one position the token with more characters wins, ties going to file order.
struct AddedTokenMatcher: Sendable {
    private var children = PairMap(capacity: 64)
    private var terminalID: [Int32] = [-1]
    private var terminalPriority: [Int32] = [Int32.max]
    private var firstBytes = [Bool](repeating: false, count: 256)
    private(set) var isEmpty = true

    /// `tokens` in priority order, highest first.
    init(tokens: [(content: [UInt8], id: Int32)]) {
        for (priority, token) in tokens.enumerated() where !token.content.isEmpty {
            isEmpty = false
            firstBytes[Int(token.content[0])] = true
            var node: Int32 = 0
            for byte in token.content {
                let key = PairMap.key(node, Int32(byte))
                let child = children.get(key)
                if child == PairMap.missing {
                    let next = Int32(terminalID.count)
                    terminalID.append(-1)
                    terminalPriority.append(Int32.max)
                    children.set(key, UInt64(next))
                    node = next
                } else {
                    node = Int32(child)
                }
            }
            if terminalPriority[Int(node)] == Int32.max {
                terminalPriority[Int(node)] = Int32(priority)
                terminalID[Int(node)] = token.id
            }
        }
    }

    /// The token that matches at `start`, as (end, id).
    @inline(__always)
    func match(_ bytes: UnsafeBufferPointer<UInt8>, at start: Int) -> (end: Int, id: Int32)? {
        guard firstBytes[Int(bytes[start])] else { return nil }
        var node: Int32 = 0
        var bestPriority = Int32.max
        var best: (Int, Int32)?
        var index = start
        while index < bytes.count {
            let child = children.get(PairMap.key(node, Int32(bytes[index])))
            if child == PairMap.missing { break }
            node = Int32(child)
            index += 1
            let priority = terminalPriority[Int(node)]
            if priority < bestPriority {
                bestPriority = priority
                best = (index, terminalID[Int(node)])
            }
        }
        return best
    }
}
