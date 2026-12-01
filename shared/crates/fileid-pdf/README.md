# fileid-pdf

A dependency-free PDF reader for FileID. It reports the page count, document metadata, page text and the main image of a page. It does not render pages; rendering and thumbnails stay on PDFKit and pdfium.

The reader forbids unsafe code and carries no runtime dependencies. The only dev-dependency is `miniz_oxide`, used to cross-check the in-house inflate in tests.

## What it reads

- Classic cross-reference tables, cross-reference streams, hybrid files, incremental updates and object streams, with recovery by scanning when the cross-reference data is broken.
- Flate, LZW, ASCII85, ASCIIHex and RunLength filters with the PNG and TIFF predictors. Image codecs (DCT, JPX, JBIG2, CCITT) are not decoded; a DCT page image is handed back as JPEG bytes.
- Simple fonts (standard encodings, Differences, the Adobe Glyph List, CFF and TrueType built-in encodings), composite fonts with ToUnicode, and the four Adobe CJK collections.
- Reading order with two-column splitting.
- Encrypted files are refused with an error.

`TextReport::mostly_unmapped` tells a caller when too many glyphs had no Unicode mapping, so it can fall back to another reader.

## Limits

Every allocation is bounded by `Limits` (objects, decoded stream size, document output, caches, page count, operators per page, form nesting). Object streams and parsed objects are held in bounded caches and page dictionaries are read when a page is used, so the peak memory on a 183 MB, 4,351-page manual stays near 225 MB.

## Tests

- `cargo test` runs unit tests, golden text tests, generated documents, the corpus tests and the fuzz tests.
- `tests/fuzz.rs` mutates documents and builds decompression bombs; `tests/corpus_fuzz.rs` mutates every generated corpus file. Both must finish without a panic, a timeout or an allocation above the caps.
- `FILEID_PDF_FUZZ_MUTANTS` raises the mutant count for a nightly run.
- `src/bin/pdfgate` compares the reader with poppler, PDFKit and pdfium on a folder of PDFs; `tools/` has the corpus generator and the table generators.

## Embedded data and licences

- `src/font/agl_table.rs` is generated from Adobe's Glyph List (BSD-3-Clause, copyright Adobe); the licence is in `tools/AGL_LICENSE.md`.
- `src/font/cid/*.bin` are derived from Adobe's cmap-resources `*-UCS2` CMaps (BSD-3-Clause, copyright Adobe); the notice is in `src/font/cid/NOTICE`.
