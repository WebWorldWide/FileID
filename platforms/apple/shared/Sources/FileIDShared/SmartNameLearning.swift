import Foundation

/// Local learning of smart-name style corrections. Each sample pairs the name
/// the engine would propose without learning (`base`) with the name the user
/// applied; preferences are what a clear majority of the newest samples show.
/// Lockstep with Rust `util/smart_name_learning.rs`; both run
/// `shared/test-corpus/naming/learning-cases.json`.
public enum SmartNameLearning {
    typealias S = SmartNameStyle

    public static let window = 50
    public static let keep = 200
    public static let keys = ["dropWords", "people", "words", "leadingDate", "trailingDate", "dateFormat", "separator", "case"]
    static let trim: Set<Unicode.Scalar> = [" ", "-", "_", "."]

    public struct Learned: Sendable, Equatable {
        public var separator: String?
        public var letterCase: String?
        public var leadingDate: String?
        public var trailingDate: String?
        public var dateFormat: String?
        public var omitPeople = false
        public var maxWords: Int?
        public var dropWords: [String] = []
        public init() {}

        public func without(_ key: String) -> Learned {
            var copy = self
            switch key {
            case "dropWords": copy.dropWords = []
            case "people": copy.omitPeople = false
            case "words": copy.maxWords = nil
            case "leadingDate": copy.leadingDate = nil
            case "trailingDate": copy.trailingDate = nil
            case "dateFormat": copy.dateFormat = nil
            case "separator": copy.separator = nil
            case "case": copy.letterCase = nil
            default: break
            }
            return copy
        }

        public func values(_ key: String) -> [String] {
            switch key {
            case "dropWords": return dropWords
            case "people": return omitPeople ? ["omit"] : []
            case "words": return maxWords.map { [String($0)] } ?? []
            case "leadingDate": return leadingDate.map { [$0] } ?? []
            case "trailingDate": return trailingDate.map { [$0] } ?? []
            case "dateFormat": return dateFormat.map { [$0] } ?? []
            case "separator": return separator.map { [$0] } ?? []
            case "case": return letterCase.map { [$0] } ?? []
            default: return []
            }
        }
    }

    public struct Sample: Sendable, Equatable {
        public var base: String
        public var applied: String
        public var people: [String]
        public init(base: String, applied: String, people: [String] = []) {
            self.base = base; self.applied = applied; self.people = people
        }
    }

    struct Observation {
        var leading: String?
        var trailing: String?
        var dateFormat: String?
        var separator: Unicode.Scalar?
        var letterCase: String?
        var length: (count: Int, available: Int)?
    }

    static func isDigit(_ s: Unicode.Scalar) -> Bool { ("0"..."9").contains(s) }

    static func digit(_ text: [Unicode.Scalar], _ index: Int) -> Bool { index >= 0 && index < text.count && isDigit(text[index]) }

    static func find(_ text: [Unicode.Scalar], _ pattern: [Unicode.Scalar], month: Bool) -> Int? {
        guard pattern.count <= text.count else { return nil }
        for start in 0...(text.count - pattern.count) {
            let end = start + pattern.count
            guard Array(text[start..<end]) == pattern, !digit(text, start - 1), !digit(text, end) else { continue }
            if month, end < text.count, ["-", "_", "."].contains(text[end]), digit(text, end + 1) { continue }
            return start
        }
        return nil
    }

    static func body(_ text: [Unicode.Scalar], cut: Range<Int>?) -> String {
        var scalars = text
        if let cut { scalars.removeSubrange(cut) }
        while let first = scalars.first, trim.contains(first) { scalars.removeFirst() }
        while let last = scalars.last, trim.contains(last) { scalars.removeLast() }
        return S.string(scalars)
    }

    static func letterCase(_ text: String) -> String? {
        var found: String?
        for part in S.split(text, where: { !(S.isWordScalar($0) || $0 == "'") }) {
            let token = S.string(part.filter { $0 != "'" })
            let lowered = S.key(S.lower(token)), raised = S.key(S.upper(token)), own = S.key(token)
            if lowered == own && raised == own { continue }
            let scalars = Array(token.unicodeScalars)
            let first = S.string(Array(scalars.prefix(1))), rest = S.string(Array(scalars.dropFirst()))
            let firstUpper = S.key(S.upper(first)) == S.key(first) && S.key(S.lower(first)) != S.key(first)
            let className: String
            if lowered == own { className = "lower" }
            else if firstUpper && S.key(S.lower(rest)) == S.key(rest) { className = "title" }
            else if raised == own { className = "upper" }
            else { return nil }
            if let found, found != className { return nil }
            found = className
        }
        return found
    }

    static func numeric(_ word: String) -> Bool { word.unicodeScalars.allSatisfy(S.isNumeric) }

    public static func tagged(_ reason: String, _ learned: [String]) -> String {
        learned.isEmpty ? reason : reason + "|learned:" + learned.joined(separator: ",")
    }

    /// Splits a proposeNames reason into the plain reason and the learned
    /// preferences named after `|learned:`.
    public static func splitReason(_ reason: String) -> (reason: String, learned: [String]) {
        guard let marker = reason.range(of: "|learned:") else { return (reason, []) }
        return (String(reason[..<marker.lowerBound]), reason[marker.upperBound...].split(separator: ",").map(String.init))
    }
}
