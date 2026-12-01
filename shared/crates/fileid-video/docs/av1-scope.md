# AV1 key-frame decoder: scope

Status: scope only. Nothing is implemented, and the recommendation is not to build it yet.

## What a key-frame-only decoder still needs

- OBU framing, sequence header and frame header parsing (the sequence header alone gives the frame size and is cheap).
- The symbol decoder with adaptive CDFs. The default CDF tables are tens of thousands of normative constants.
- Intra block decoding: partition tree, 13 directional and smooth predictors with edge filtering and upsampling, palette, chroma-from-luma, intra block copy.
- Transforms: DCT and ADST up to 64 points, identity, Walsh-Hadamard, rectangular sizes, all bit-exact.
- In-loop filters: deblocking, CDEF, loop restoration (Wiener and self-guided), plus film grain synthesis for conforming output.
- Estimated size: 8,000 to 12,000 lines of Rust and about 30,000 table entries, against roughly 2,000 lines for VP8.

## Why it waits

- Correctness is judged bit-exact against libaom or dav1d, so any wrong table entry is silent until a clip hits it.
- The corpus value is low: AV1 is rare in the round-5 corpus compared with H.264 and HEVC, which stay on OS decoders.
- AOMedia grants a royalty-free licence, but a residual patent-pool claim risk (Sisvel) remains, so counsel should clear it first.

## Cheap parts worth doing first

- Demux AV1 from MP4 (`av1C`), Matroska (`V_AV1`) and WebM, which the crate already does.
- Parse the sequence header OBU to report profile, bit depth and frame size without decoding.
- Hand the single key-frame sample (OBU temporal unit) plus `av1C` to an OS decoder, as with H.264.
