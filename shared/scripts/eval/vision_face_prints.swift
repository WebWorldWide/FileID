// Computes Apple Vision image feature prints (VNGenerateImageFeaturePrintRequest, revision 2) for the aligned face
// crops the engine stores and writes their pairwise distances for `face_embedder_eval.py`. Evaluation only; nothing
// here ships.
//
//   swift vision_face_prints.swift --crops <face_crops dir> --ids <ids.txt> --out <distances.bin>
//
// `ids.txt` holds one face id per line; the crop is `<crops>/<id>.jpg`. The output is n*n little-endian float32
// distances in `ids.txt` order (NaN where a crop could not be read), with the face count printed on stdout.
import Foundation
import Vision

func argument(_ name: String) -> String {
    guard let index = CommandLine.arguments.firstIndex(of: name), index + 1 < CommandLine.arguments.count else {
        FileHandle.standardError.write(Data("missing \(name)\n".utf8))
        exit(2)
    }
    return CommandLine.arguments[index + 1]
}

let crops = URL(fileURLWithPath: argument("--crops"))
let ids = try String(contentsOfFile: argument("--ids"), encoding: .utf8).split(whereSeparator: \.isNewline).map(String.init)

func featurePrint(_ id: String) -> VNFeaturePrintObservation? {
    let request = VNGenerateImageFeaturePrintRequest()
    request.revision = VNGenerateImageFeaturePrintRequestRevision2
    let handler = VNImageRequestHandler(url: crops.appendingPathComponent("\(id).jpg"), options: [:])
    guard (try? handler.perform([request])) != nil else { return nil }
    return request.results?.first
}

let prints = ids.map(featurePrint)
let count = ids.count
var distances = [Float](repeating: .nan, count: count * count)
for row in 0..<count {
    guard let a = prints[row] else { continue }
    distances[row * count + row] = 0
    for column in (row + 1)..<max(count, row + 1) {
        guard let b = prints[column] else { continue }
        var distance = Float.nan
        if (try? a.computeDistance(&distance, to: b)) != nil {
            distances[row * count + column] = distance
            distances[column * count + row] = distance
        }
    }
}
try distances.withUnsafeBufferPointer { Data(buffer: $0) }.write(to: URL(fileURLWithPath: argument("--out")))
print(count)
