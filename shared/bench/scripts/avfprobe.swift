// AVFoundation header probe and key-frame extraction timings: `avfprobe <runs> <file>...`.
// Header probe is what the Mac path needs to describe a video (duration and video track size); the key frame is a
// decoded image at 25% of the duration from AVAssetImageGenerator.
import AVFoundation
import Foundation

func median(_ values: [Double]) -> Double {
    let sorted = values.sorted()
    return sorted[sorted.count / 2]
}

let runs = Int(CommandLine.arguments[1])!
for path in CommandLine.arguments.dropFirst(2) {
    var probe: [Double] = [], frame: [Double] = []
    var supported = true
    for _ in 0..<runs {
        var start = DispatchTime.now()
        let asset = AVURLAsset(url: URL(fileURLWithPath: path))
        let duration = CMTimeGetSeconds(asset.duration)
        let size = asset.tracks(withMediaType: .video).first?.naturalSize ?? .zero
        probe.append(Double(DispatchTime.now().uptimeNanoseconds - start.uptimeNanoseconds) / 1e6)
        start = DispatchTime.now()
        let generator = AVAssetImageGenerator(asset: asset)
        generator.appliesPreferredTrackTransform = true
        generator.requestedTimeToleranceBefore = .positiveInfinity
        generator.requestedTimeToleranceAfter = .positiveInfinity
        let image = try? generator.copyCGImage(at: CMTime(seconds: duration * 0.25, preferredTimescale: 600), actualTime: nil)
        frame.append(Double(DispatchTime.now().uptimeNanoseconds - start.uptimeNanoseconds) / 1e6)
        if image == nil || size == .zero { supported = false }
    }
    let name = (path as NSString).lastPathComponent
    if !supported {
        print("{\"impl\":\"avfoundation\",\"file\":\"\(name)\",\"supported\":false,\"probe_ms\":null,\"keyframe_decode_ms\":null,\"runs\":\(runs)}")
    } else {
        print("{\"impl\":\"avfoundation\",\"file\":\"\(name)\",\"supported\":true,\"probe_ms\":\(median(probe)),\"keyframe_decode_ms\":\(median(frame)),\"runs\":\(runs)}")
    }
}
