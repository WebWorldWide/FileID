import Foundation
import ImageIO
import CoreGraphics
import UniformTypeIdentifiers

let args = CommandLine.arguments
guard args.count >= 4 else { FileHandle.standardError.write("usage: topix in out.ppm out.png [maxEdge]\n".data(using: .utf8)!); exit(2) }
let maxEdge = args.count > 4 ? Int(args[4])! : 0
guard let src = CGImageSourceCreateWithURL(URL(fileURLWithPath: args[1]) as CFURL, nil),
      let img = CGImageSourceCreateImageAtIndex(src, 0, nil) else { print("decode failed"); exit(1) }
var w = img.width, h = img.height
if maxEdge > 0 && max(w, h) > maxEdge {
    let s = Double(maxEdge) / Double(max(w, h))
    w = max(1, Int((Double(w) * s).rounded())); h = max(1, Int((Double(h) * s).rounded()))
}
let cs = CGColorSpace(name: CGColorSpace.sRGB)!
var buf = [UInt8](repeating: 255, count: w * h * 4)
let ctx = CGContext(data: &buf, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: cs,
                    bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
ctx.setFillColor(CGColor(red: 1, green: 1, blue: 1, alpha: 1)); ctx.fill(CGRect(x: 0, y: 0, width: w, height: h))
ctx.interpolationQuality = .high
ctx.draw(img, in: CGRect(x: 0, y: 0, width: w, height: h))
var rgb = [UInt8](); rgb.reserveCapacity(w * h * 3)
for i in 0..<(w * h) { rgb.append(buf[i*4]); rgb.append(buf[i*4+1]); rgb.append(buf[i*4+2]) }
var ppm = Data("P6\n\(w) \(h)\n255\n".utf8); ppm.append(contentsOf: rgb)
try ppm.write(to: URL(fileURLWithPath: args[2]))
// PNG without alpha
var opaque = [UInt8](repeating: 0, count: w * h * 4)
for i in 0..<(w * h) { opaque[i*4] = rgb[i*3]; opaque[i*4+1] = rgb[i*3+1]; opaque[i*4+2] = rgb[i*3+2]; opaque[i*4+3] = 255 }
let ctx2 = CGContext(data: &opaque, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: cs,
                     bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)!
let out = ctx2.makeImage()!
let dest = CGImageDestinationCreateWithURL(URL(fileURLWithPath: args[3]) as CFURL, UTType.png.identifier as CFString, 1, nil)!
CGImageDestinationAddImage(dest, out, nil)
CGImageDestinationFinalize(dest)
print("\(w)x\(h)")
