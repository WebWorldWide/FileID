import Foundation
import PDFKit
let list = try String(contentsOfFile: CommandLine.arguments[1], encoding: .utf8).split(separator: "\n").map(String.init)
let outDir = CommandLine.arguments[2]
var total = 0.0, ok = 0
let t0 = Date()
for (i, p) in list.enumerated() {
    let s = Date()
    guard let d = PDFDocument(url: URL(fileURLWithPath: p)) else { try? "FAIL\n".write(toFile: "\(outDir)/\(i).txt", atomically: true, encoding: .utf8); continue }
    let n = d.pageCount
    let text = d.string ?? ""
    total += Date().timeIntervalSince(s)
    ok += 1
    try? "\(p)\t\(n)\n\(text)".write(toFile: "\(outDir)/\(i).txt", atomically: true, encoding: .utf8)
}
print("opened \(ok)/\(list.count) pdfkit_seconds \(total) wall \(Date().timeIntervalSince(t0))")
