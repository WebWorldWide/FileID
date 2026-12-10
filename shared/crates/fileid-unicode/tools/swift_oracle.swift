// Reads lines of space-separated hex scalars and prints `String.count;precomposedStringWithCanonicalMapping as hex`
// per line: the macOS reference for tools/verify.py.
import Foundation

var out = ""
while let line = readLine() {
    var view = String.UnicodeScalarView()
    for h in line.split(separator: " ") { view.append(Unicode.Scalar(UInt32(h, radix: 16)!)!) }
    let s = String(view)
    let nfc = s.precomposedStringWithCanonicalMapping.unicodeScalars.map { String(format: "%04X", $0.value) }
    out += "\(s.count);\(nfc.joined(separator: " "))\n"
    if out.utf8.count > 1 << 20 { FileHandle.standardOutput.write(out.data(using: .utf8)!); out = "" }
}
FileHandle.standardOutput.write(out.data(using: .utf8)!)
