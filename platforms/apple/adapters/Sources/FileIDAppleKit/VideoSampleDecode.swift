import CoreGraphics
import CoreMedia
import Foundation
import VideoToolbox

/// Decodes one H.264 or HEVC key frame that the engine's own demuxer cut out of a container AVFoundation
/// cannot open (mkv, avi, webm). The engine passes the parameter sets and the length-prefixed sample.
enum VideoSampleDecode {
    private final class Result: @unchecked Sendable {
        var image: CGImage?
        var status: OSStatus = -1
    }

    static func formatDescription(hevc: Bool, nalLengthSize: Int, sets: [[UInt8]]) -> CMVideoFormatDescription? {
        guard !sets.isEmpty, sets.count <= 16, (1...4).contains(nalLengthSize) else { return nil }
        var description: CMVideoFormatDescription?
        let sizes = sets.map(\.count)
        let status: OSStatus = withPointers(sets) { pointers in
            if hevc {
                return CMVideoFormatDescriptionCreateFromHEVCParameterSets(
                    allocator: nil, parameterSetCount: pointers.count, parameterSetPointers: pointers,
                    parameterSetSizes: sizes, nalUnitHeaderLength: Int32(nalLengthSize), extensions: nil,
                    formatDescriptionOut: &description)
            }
            return CMVideoFormatDescriptionCreateFromH264ParameterSets(
                allocator: nil, parameterSetCount: pointers.count, parameterSetPointers: pointers,
                parameterSetSizes: sizes, nalUnitHeaderLength: Int32(nalLengthSize),
                formatDescriptionOut: &description)
        }
        return status == noErr ? description : nil
    }

    private static func withPointers<T>(_ sets: [[UInt8]], _ body: ([UnsafePointer<UInt8>]) -> T) -> T {
        let copies = sets.map { set -> UnsafeMutablePointer<UInt8> in
            let pointer = UnsafeMutablePointer<UInt8>.allocate(capacity: max(1, set.count))
            pointer.initialize(from: set, count: set.count)
            return pointer
        }
        defer { copies.forEach { $0.deallocate() } }
        return body(copies.map { UnsafePointer($0) })
    }

    static func image(hevc: Bool, nalLengthSize: Int, sets: [[UInt8]], sample: [UInt8]) -> CGImage? {
        guard !sample.isEmpty, let description = formatDescription(hevc: hevc, nalLengthSize: nalLengthSize, sets: sets) else { return nil }
        var session: VTDecompressionSession?
        let attributes: [CFString: Any] = [kCVPixelBufferPixelFormatTypeKey: kCVPixelFormatType_32BGRA]
        guard VTDecompressionSessionCreate(allocator: nil, formatDescription: description, decoderSpecification: nil,
                                           imageBufferAttributes: attributes as CFDictionary, outputCallback: nil,
                                           decompressionSessionOut: &session) == noErr, let session else { return nil }
        defer { VTDecompressionSessionInvalidate(session) }
        var block: CMBlockBuffer?
        guard CMBlockBufferCreateWithMemoryBlock(allocator: nil, memoryBlock: nil, blockLength: sample.count, blockAllocator: nil,
                                                 customBlockSource: nil, offsetToData: 0, dataLength: sample.count, flags: 0,
                                                 blockBufferOut: &block) == noErr, let block,
              CMBlockBufferReplaceDataBytes(with: sample, blockBuffer: block, offsetIntoDestination: 0,
                                            dataLength: sample.count) == noErr else { return nil }
        var buffer: CMSampleBuffer?
        var size = sample.count
        guard CMSampleBufferCreateReady(allocator: nil, dataBuffer: block, formatDescription: description, sampleCount: 1,
                                        sampleTimingEntryCount: 0, sampleTimingArray: nil, sampleSizeEntryCount: 1,
                                        sampleSizeArray: &size, sampleBufferOut: &buffer) == noErr, let buffer else { return nil }
        let result = Result()
        let started = VTDecompressionSessionDecodeFrame(session, sampleBuffer: buffer, flags: [], infoFlagsOut: nil) { status, _, pixels, _, _ in
            result.status = status
            guard status == noErr, let pixels else { return }
            var image: CGImage?
            VTCreateCGImageFromCVPixelBuffer(pixels, options: nil, imageOut: &image)
            result.image = image
        }
        guard started == noErr else { return nil }
        VTDecompressionSessionWaitForAsynchronousFrames(session)
        return result.status == noErr ? result.image : nil
    }

    /// Parameter sets arrive as a blob of big-endian u16 lengths followed by the bytes.
    static func splitSets(_ blob: UnsafeBufferPointer<UInt8>) -> [[UInt8]]? {
        var sets: [[UInt8]] = []
        var position = 0
        while position < blob.count {
            guard position + 2 <= blob.count else { return nil }
            let length = Int(blob[position]) << 8 | Int(blob[position + 1])
            position += 2
            guard length > 0, position + length <= blob.count else { return nil }
            sets.append(Array(blob[position..<position + length]))
            position += length
        }
        return sets
    }

    static func fitted(_ image: CGImage, maxEdge: Int) -> (width: Int, height: Int) {
        let longest = max(image.width, image.height)
        guard maxEdge >= 2, longest > maxEdge else { return (image.width, image.height) }
        let scale = Double(maxEdge) / Double(longest)
        return (max(2, Int((Double(image.width) * scale).rounded())), max(2, Int((Double(image.height) * scale).rounded())))
    }
}

@_cdecl("fileid_apple_decode_sample")
public func fileid_apple_decode_sample(
    _ hevc: Bool, _ nalLengthSize: UInt32,
    _ sets: UnsafePointer<UInt8>?, _ setsLength: Int,
    _ sample: UnsafePointer<UInt8>?, _ sampleLength: Int,
    _ maxEdge: UInt32,
    _ outWidth: UnsafeMutablePointer<UInt32>?, _ outHeight: UnsafeMutablePointer<UInt32>?
) -> UnsafeMutablePointer<UInt8>? {
    outWidth?.pointee = 0
    outHeight?.pointee = 0
    guard let sets, let sample, setsLength > 0, sampleLength > 0,
          let parameterSets = VideoSampleDecode.splitSets(UnsafeBufferPointer(start: sets, count: setsLength)) else { return nil }
    let bytes = Array(UnsafeBufferPointer(start: sample, count: sampleLength))
    return autoreleasepool {
        guard let image = VideoSampleDecode.image(hevc: hevc, nalLengthSize: Int(nalLengthSize), sets: parameterSets, sample: bytes) else { return nil }
        let size = VideoSampleDecode.fitted(image, maxEdge: Int(maxEdge))
        guard let rgb = try? MediaFrames.rgb(image, width: size.width, height: size.height) else { return nil }
        outWidth?.pointee = UInt32(size.width)
        outHeight?.pointee = UInt32(size.height)
        return MediaBridge.copy(rgb)
    }
}
