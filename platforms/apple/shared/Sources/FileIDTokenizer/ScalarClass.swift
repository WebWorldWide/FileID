/// Unicode classes the pre-tokenizer patterns test, as one bit set per scalar.
/// They match `NSRegularExpression` (ICU) on macOS, which the tokenizers' regexes were run with.
struct ScalarClass: OptionSet, Sendable {
    let rawValue: UInt16
    static let lu = ScalarClass(rawValue: 1 << 0)
    static let ll = ScalarClass(rawValue: 1 << 1)
    static let lt = ScalarClass(rawValue: 1 << 2)
    static let lm = ScalarClass(rawValue: 1 << 3)
    static let lo = ScalarClass(rawValue: 1 << 4)
    static let mark = ScalarClass(rawValue: 1 << 5)
    static let decimal = ScalarClass(rawValue: 1 << 6)
    static let otherNumber = ScalarClass(rawValue: 1 << 7)
    static let space = ScalarClass(rawValue: 1 << 8)
    static let newline = ScalarClass(rawValue: 1 << 9)

    static let letter: ScalarClass = [.lu, .ll, .lt, .lm, .lo]
    static let number: ScalarClass = [.decimal, .otherNumber]

    @inline(__always) func any(_ other: ScalarClass) -> Bool { rawValue & other.rawValue != 0 }

    private static let ascii: [ScalarClass] = (0..<128).map { value in
        switch value {
        case 0x0A, 0x0D: return [.space, .newline]
        case 0x09, 0x0B, 0x0C, 0x20: return .space
        case 0x30...0x39: return .decimal
        case 0x41...0x5A: return .lu
        case 0x61...0x7A: return .ll
        default: return []
        }
    }

    @inline(__always) static func of(_ value: UInt32) -> ScalarClass {
        value < 128 ? ascii[Int(value)] : nonASCII(value)
    }

    private static func nonASCII(_ value: UInt32) -> ScalarClass {
        // Apple's ICU gives some private-use scalars letter, mark and number properties.
        if (0xF870...0xF8D6).contains(value) {
            switch value {
            case 0xF8B8: return .lm
            case 0xF882, 0xF89A...0xF89E, 0xF8C1...0xF8D6: return .lo
            case 0xF870...0xF87F, 0xF884...0xF899, 0xF89F: return .mark
            case 0xF8A1...0xF8A7: return .otherNumber
            default: return []
            }
        }
        guard let scalar = Unicode.Scalar(value) else { return [] }
        let properties = scalar.properties
        var result: ScalarClass
        switch properties.generalCategory {
        case .uppercaseLetter: result = .lu
        case .lowercaseLetter: result = .ll
        case .titlecaseLetter: result = .lt
        case .modifierLetter: result = .lm
        case .otherLetter: result = .lo
        case .nonspacingMark, .spacingMark, .enclosingMark: result = .mark
        case .decimalNumber: result = .decimal
        case .letterNumber, .otherNumber: result = .otherNumber
        default: result = []
        }
        if properties.isWhitespace { result.insert(.space) }
        return result
    }
}
