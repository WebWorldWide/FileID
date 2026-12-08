// RAM++'s custom Metal kernels stand in for MLX ops and must stay bit-identical
// to them, so tags never move. They need MLX's Metal library beside the test
// binary; without it (CI builds none) the suite is skipped.
import Foundation
import MLX
import Testing
@testable import FileIDImaging

private func ramPlusMetallibPresent() -> Bool {
    var info = Dl_info()
    guard dladdr(#dsohandle, &info) != 0, let name = info.dli_fname else { return false }
    let folder = URL(fileURLWithPath: String(cString: name)).deletingLastPathComponent()
    return FileManager.default.fileExists(atPath: folder.appendingPathComponent("mlx.metallib").path)
}

@Suite("RAM++ kernels", .enabled(if: ramPlusMetallibPresent()))
struct RamPlusKernelTests {

    private static func identical(_ a: MLXArray, _ b: MLXArray) -> Bool {
        a.shape == b.shape && a.dtype == b.dtype && all(a .== b).item(Bool.self)
    }

    @Test func layerNormMatchesTheFloat32RoundTrip() {
        for (index, d) in [192, 768, 3072, 100].enumerated() {
            for eps: Float in [1e-5, 1e-12] {
                let key = MLXRandom.key(UInt64(index))
                let x = (MLXRandom.normal([257, d], key: key) * 3 + 0.5).asType(.float16)
                let w = MLXRandom.normal([d], key: MLXRandom.key(UInt64(index + 10))) * 0.5 + 1
                let b = MLXRandom.normal([d], key: MLXRandom.key(UInt64(index + 20))) * 0.2
                let reference = MLXFast.layerNorm(x.asType(.float32), weight: w, bias: b, eps: eps).asType(.float16)
                #expect(Self.identical(RamPlusMLX.norm(x, w, b, eps), reference), "d=\(d) eps=\(eps)")
            }
        }
    }

    @Test func windowAttentionMatchesTheMLXOps() {
        let count = 2, t = 144
        for (heads, nW, masked) in [(6, 4, true), (6, 4, false), (48, 1, false)] {
            let c = heads * 32
            let qkv = (MLXRandom.normal([count, nW, t, 3 * c], key: MLXRandom.key(1)) * 2).asType(.float16)
            let qkvBias = (MLXRandom.normal([3 * c], key: MLXRandom.key(2)) * 0.5).asType(.float16)
            let bias = (MLXRandom.normal([heads, t, t], key: MLXRandom.key(3)) * 2).asType(.float16)
            let mask = masked
                ? which(MLXRandom.uniform(0 ..< 1, [nW, t, t], key: MLXRandom.key(4)) .< 0.3, MLXArray(Float16(-100)), MLXArray(Float16(0)))
                : nil

            let split = (qkv + qkvBias).reshaped([count, nW, t, 3, heads, 32]).transposed(axes: [3, 0, 1, 4, 2, 5])
            var scores = matmul(split[0] * RamPlusMLX.swinScale, split[1].swappedAxes(-1, -2)) + bias.reshaped([1, 1, heads, t, t])
            if let mask { scores = scores + mask.reshaped([1, nW, 1, t, t]) }
            let reference = matmul(softmax(scores, axis: -1, precise: true), split[2])
                .transposed(axes: [0, 1, 3, 2, 4]).reshaped([count, nW, t, c])

            let fused = RamPlusMLX.windowAttention(qkv, qkvBias: qkvBias, bias: bias, mask: mask, heads: heads, count: count, nW: nW)
            #expect(Self.identical(fused, reference), "heads=\(heads) nW=\(nW) masked=\(masked)")
        }
    }
}
