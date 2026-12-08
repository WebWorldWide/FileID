/// The `Split` regexes the catalog tokenizers use, matched by hand. Each function returns the end
/// of the match at `i` exactly as ICU's leftmost, ordered-alternation backtracking would, or `i`
/// when nothing matches there.
enum SplitPattern: Sendable, Equatable {
    /// GPT-2 / Qwen2 family: contractions, letters, digits (up to `maxDigits`), punctuation, whitespace.
    case qwen(maxDigits: Int, marksInWords: Bool)
    /// Mistral Tekken: case-aware words.
    case tekken
    /// The ByteLevel pre-tokenizer's built-in GPT-2 regex.
    case gpt2
    /// `Digits`: runs of non-digits and single (or grouped) digits.
    case digits(individual: Bool)

    static func recognise(_ regex: String) -> SplitPattern? {
        switch regex {
        case #"(?i:'s|'t|'re|'ve|'m|'ll|'d)|[^\r\n\p{L}\p{N}]?\p{L}+|\p{N}| ?[^\s\p{L}\p{N}]+[\r\n]*|\s*[\r\n]+|\s+(?!\S)|\s+"#:
            .qwen(maxDigits: 1, marksInWords: false)
        case #"(?i:'s|'t|'re|'ve|'m|'ll|'d)|[^\r\n\p{L}\p{N}]?\p{L}+|\p{N}{1,3}| ?[^\s\p{L}\p{N}]+[\r\n]*|\s*[\r\n]+|\s+(?!\S)|\s+"#:
            .qwen(maxDigits: 3, marksInWords: false)
        case #"(?i:'s|'t|'re|'ve|'m|'ll|'d)|[^\r\n\p{L}\p{N}]?[\p{L}\p{M}]+|\p{N}| ?[^\s\p{L}\p{M}\p{N}]+[\r\n]*|\s*[\r\n]+|\s+(?!\S)|\s+"#:
            .qwen(maxDigits: 1, marksInWords: true)
        case #"[^\r\n\p{L}\p{N}]?[\p{Lu}\p{Lt}\p{Lm}\p{Lo}\p{M}]*[\p{Ll}\p{Lm}\p{Lo}\p{M}]+|[^\r\n\p{L}\p{N}]?[\p{Lu}\p{Lt}\p{Lm}\p{Lo}\p{M}]+[\p{Ll}\p{Lm}\p{Lo}\p{M}]*|\p{N}| ?[^\s\p{L}\p{N}]+[\r\n/]*|\s*[\r\n]+|\s+(?!\S)|\s+"#:
            .tekken
        case #"'s|'t|'re|'ve|'m|'ll|'d| ?\p{L}+| ?\p{N}+| ?[^\s\p{L}\p{N}]+|\s+(?!\S)|\s+"#:
            .gpt2
        default: nil
        }
    }

    /// Splits scalars `lo..<hi` into matches and the unmatched gaps between them, in order.
    func split(_ values: UnsafeBufferPointer<UInt32>, _ classes: UnsafeBufferPointer<ScalarClass>,
               _ lo: Int, _ hi: Int, into pieces: inout [Range<Int>]) {
        var i = lo
        var gapStart = lo
        while i < hi {
            let end = match(values, classes, i, hi)
            if end > i {
                if gapStart < i { pieces.append(gapStart..<i) }
                pieces.append(i..<end)
                i = end
                gapStart = end
            } else {
                i += 1
            }
        }
        if gapStart < hi { pieces.append(gapStart..<hi) }
    }

    @inline(__always)
    private func match(_ v: UnsafeBufferPointer<UInt32>, _ c: UnsafeBufferPointer<ScalarClass>, _ i: Int, _ hi: Int) -> Int {
        switch self {
        case .qwen(let maxDigits, let marks): Self.qwen(v, c, i, hi, maxDigits: maxDigits, marks: marks)
        case .tekken: Self.tekken(v, c, i, hi)
        case .gpt2: Self.gpt2(v, c, i, hi)
        case .digits(let individual):
            if c[i].any(.decimal) {
                individual ? i + 1 : Self.run(c, i, hi, .decimal)
            } else {
                Self.runNot(c, i, hi, .decimal)
            }
        }
    }

    @inline(__always) private static func run(_ c: UnsafeBufferPointer<ScalarClass>, _ i: Int, _ hi: Int, _ set: ScalarClass) -> Int {
        var e = i
        while e < hi, c[e].any(set) { e += 1 }
        return e
    }

    @inline(__always) private static func runNot(_ c: UnsafeBufferPointer<ScalarClass>, _ i: Int, _ hi: Int, _ set: ScalarClass) -> Int {
        var e = i
        while e < hi, !c[e].any(set) { e += 1 }
        return e
    }

    private static func lower(_ value: UInt32) -> UInt32 { (0x41...0x5A).contains(value) ? value | 0x20 : value }

    /// `(?i:'s|'t|'re|'ve|'m|'ll|'d)`; ICU's case folding also maps U+017F (long s) to s.
    @inline(__always) private static func contraction(_ v: UnsafeBufferPointer<UInt32>, _ i: Int, _ hi: Int, caseless: Bool) -> Int? {
        guard v[i] == 0x27, i + 1 < hi else { return nil }
        let a = caseless ? lower(v[i + 1]) : v[i + 1]
        switch a {
        case 0x73, 0x74, 0x6D, 0x64: return i + 2
        case 0x17F: return caseless ? i + 2 : nil
        case 0x72, 0x76:
            guard i + 2 < hi else { return nil }
            return (caseless ? lower(v[i + 2]) : v[i + 2]) == 0x65 ? i + 3 : nil
        case 0x6C:
            guard i + 2 < hi else { return nil }
            return (caseless ? lower(v[i + 2]) : v[i + 2]) == 0x6C ? i + 3 : nil
        default: return nil
        }
    }

    /// `\s*[\r\n]+|\s+(?!\S)|\s+` at a whitespace scalar.
    @inline(__always) private static func whitespace(_ c: UnsafeBufferPointer<ScalarClass>, _ i: Int, _ hi: Int, newlines: Bool) -> Int {
        let e = run(c, i, hi, .space)
        if newlines {
            var q = e - 1
            while q >= i, !c[q].any(.newline) { q -= 1 }
            if q >= i { return q + 1 }
        }
        if e == hi || e - i < 2 { return e }
        return e - 1
    }

    private static func qwen(_ v: UnsafeBufferPointer<UInt32>, _ c: UnsafeBufferPointer<ScalarClass>, _ i: Int, _ hi: Int,
                             maxDigits: Int, marks: Bool) -> Int {
        if let end = contraction(v, i, hi, caseless: true) { return end }
        let ci = c[i]
        let word: ScalarClass = marks ? ScalarClass.letter.union(.mark) : .letter
        if !ci.any([.newline, .letter, .number]), i + 1 < hi, c[i + 1].any(word) { return run(c, i + 1, hi, word) }
        if ci.any(word) { return run(c, i, hi, word) }
        if ci.any(.number) {
            var e = i + 1
            while e < hi, e - i < maxDigits, c[e].any(.number) { e += 1 }
            return e
        }
        let symbol: ScalarClass = marks ? [.space, .lu, .ll, .lt, .lm, .lo, .mark, .decimal, .otherNumber] : [.space, .lu, .ll, .lt, .lm, .lo, .decimal, .otherNumber]
        var start = -1
        if v[i] == 0x20, i + 1 < hi, !c[i + 1].any(symbol) { start = i + 1 } else if !ci.any(symbol) { start = i }
        if start >= 0 { return run(c, runNot(c, start, hi, symbol), hi, .newline) }
        if ci.any(.space) { return whitespace(c, i, hi, newlines: true) }
        return i
    }

    private static func tekken(_ v: UnsafeBufferPointer<UInt32>, _ c: UnsafeBufferPointer<ScalarClass>, _ i: Int, _ hi: Int) -> Int {
        let upper: ScalarClass = [.lu, .lt, .lm, .lo, .mark]
        let lowerish: ScalarClass = [.ll, .lm, .lo, .mark]
        let prefix = !c[i].any([.newline, .letter, .number]) && i + 1 < hi
        func casedWord(_ j: Int) -> Int? {
            let u = run(c, j, hi, upper)
            if u < hi, c[u].any(lowerish) { return run(c, u, hi, lowerish) }
            var k = u - 1
            while k >= j, !c[k].any(lowerish) { k -= 1 }
            return k >= j ? k + 1 : nil
        }
        func upperWord(_ j: Int) -> Int? {
            guard j < hi, c[j].any(upper) else { return nil }
            return run(c, run(c, j, hi, upper), hi, lowerish)
        }
        if prefix, let end = casedWord(i + 1) { return end }
        if let end = casedWord(i) { return end }
        if prefix, let end = upperWord(i + 1) { return end }
        if let end = upperWord(i) { return end }
        if c[i].any(.number) { return i + 1 }
        let symbol: ScalarClass = [.space, .lu, .ll, .lt, .lm, .lo, .decimal, .otherNumber]
        var start = -1
        if v[i] == 0x20, i + 1 < hi, !c[i + 1].any(symbol) { start = i + 1 } else if !c[i].any(symbol) { start = i }
        if start >= 0 {
            var e = runNot(c, start, hi, symbol)
            while e < hi, c[e].any(.newline) || v[e] == 0x2F { e += 1 }
            return e
        }
        if c[i].any(.space) { return whitespace(c, i, hi, newlines: true) }
        return i
    }

    private static func gpt2(_ v: UnsafeBufferPointer<UInt32>, _ c: UnsafeBufferPointer<ScalarClass>, _ i: Int, _ hi: Int) -> Int {
        if let end = contraction(v, i, hi, caseless: false) { return end }
        let space = v[i] == 0x20 && i + 1 < hi
        if space, c[i + 1].any(.letter) { return run(c, i + 1, hi, .letter) }
        if c[i].any(.letter) { return run(c, i, hi, .letter) }
        if space, c[i + 1].any(.number) { return run(c, i + 1, hi, .number) }
        if c[i].any(.number) { return run(c, i, hi, .number) }
        let symbol: ScalarClass = [.space, .lu, .ll, .lt, .lm, .lo, .decimal, .otherNumber]
        if space, !c[i + 1].any(symbol) { return runNot(c, i + 1, hi, symbol) }
        if !c[i].any(symbol) { return runNot(c, i, hi, symbol) }
        if c[i].any(.space) { return whitespace(c, i, hi, newlines: false) }
        return i
    }
}
