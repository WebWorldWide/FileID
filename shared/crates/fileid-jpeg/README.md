# fileid-jpeg

A dependency-free JPEG decoder for FileID. It reads baseline, extended-sequential and progressive Huffman files with 8-bit samples and returns grey, RGB or CMYK pixels at 1/1, 1/2, 1/4 or 1/8 scale.

## What it does

- Scaling happens in the DCT domain: a reduced decode never builds a full-size image. Baseline files skip the coefficients a reduced scale does not need; progressive files keep their full coefficient set until the last scan.
- Output bytes are identical to jpeg-decoder 0.3 at every scale (the IDCT, chroma filters and colour conversion use the same integer arithmetic), and within a few levels of zune-jpeg at full size.
- Chroma upsampling is the triangle filter for 2:1 ratios and replication for other integer ratios; colour transforms follow the JFIF and Adobe rules.
- Rows are decoded in strips and converted as they complete, so working memory is three MCU rows per component plus the output, except for progressive and multi-scan files, which hold their coefficients.
- NEON kernels cover the 8x8 and 4x4 inverse DCT, colour conversion and 2:1 upsampling; other targets use the scalar code, which is the reference the tests compare the vector code with.

EXIF orientation, ICC profiles and RAW containers are the caller's concern.

## Limits

`Limits` caps the frame's pixel count, the output size and the coefficient memory of progressive files; each is checked from the header before anything is allocated. A truncated entropy segment is an error rather than a partial image.

## Not supported

Arithmetic coding, lossless and hierarchical modes, 12-bit samples, a deferred (DNL) frame height, and frames that are neither one, three nor four components. All are errors, so a caller falls back to another decoder.

## Tests

- `tests/differential.rs` compares every fixture and the repository's photographs with jpeg-decoder at every scale, byte for byte; `FILEID_JPEG_CORPUS=<folder>` does the same for a folder of photographs.
- `tests/fuzz.rs` mutates the fixtures (flips, truncation, splices, marker insertion) and requires no panic, a bounded time and a bounded heap; `FILEID_JPEG_FUZZ_MUTANTS` raises the count.
- `tests/make_fixtures.py` rebuilds `tests/data` with libjpeg-turbo's `cjpeg` and ImageMagick; the outputs are committed.
- The benchmark against jpeg-decoder and zune-jpeg is the `jpeg` component of `shared/bench`.
