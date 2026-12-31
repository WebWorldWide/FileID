# FileID portable database

FileID stores searchable metadata and tags in a local `.fidb` file. It can search disconnected drives without reading the indexed files. The standalone `fileid-db` tool uses only FileID code and the Rust standard library. Windows and Linux builds use the same format.

## Export and search

Use a private directory on a local filesystem. The database contains unencrypted paths and tags. Keep it out of uploads and public repositories.

```text
fileid --db library.sqlite snapshot catalog.fidb --benchmark
fileid search --snapshot catalog.fidb --tag landscape
fileid --json search --snapshot catalog.fidb vacation --limit 20
fileid-db stats catalog.fidb
fileid-db search catalog.fidb --kind image --ext jpg --count
fileid-db search catalog.fidb --failed --limit 10
```

The exporter opens SQLite read-only, takes a consistent view, creates a new file, then reopens and compares every projected record. Check the exit status. If verification fails, discard the output. Re-export under a new name to refresh it. There is no automatic synchronization. Tags, kinds, extensions and path fragments are case sensitive. Multiple tags must all match. Search results follow ascending file ID.

The desktop catalog remains authoritative. A snapshot omits timestamps, tag sources and scores, captions, extracted text, thumbnails, embeddings, people, settings, actions and other catalog state. Keep the original catalog and its backups.

## Standalone operations

```text
fileid-db new sample.fidb
fileid-db put sample.fidb 1 42 1200 image jpg beach.jpg coast summer
fileid-db get sample.fidb 42
fileid-db search sample.fidb --tag summer --tag coast
fileid-db delete sample.fidb 2 42
```

The first argument after the database in a write is the current generation, available from `stats`. Each successful write increments it. Put replaces a whole record and clears its failure flag. Delete removes only metadata. No operation renames, deletes or opens an indexed file.

## Format and limits

Version 1 uses little-endian integers. The header is ASCII FIDB followed by bytes 1, 0, 0, 0, a positive u64 generation and a u32 row count. Each row holds an increasing positive i64 ID, u64 byte size, u8 failure flag, u32 tag count, path, kind, extension and sorted distinct tags. Strings are UTF-8 with a u32 byte length. The trailing IEEE CRC-32 covers all preceding bytes and detects accidental corruption. It does not authenticate the file.

Opening verifies bounds and checksum, decodes all rows and builds posting lists for tags, kinds and extensions. The limits are 512 MiB encoded, one million files, four million tag pairs and 1 MiB per string. Decoded rows, verification and indexes need additional memory. Use smaller catalogs on constrained devices.

Creation uses a synced sibling and a hard link to avoid replacing existing files. Use a filesystem with hard links such as NTFS or ext4. For other volumes, create locally and transfer a copy for reading. Edits lock a persistent sibling `.lock` file, check the generation and publish a full replacement by rename. Use a single local path per database. Avoid network writers and aliases. The lock coordinates FileID writers only. An interrupted process may leave a private temporary file. After an I/O error, reopen and inspect the generation before retrying. Full rewrites suit occasional edits. Crash durability across all platforms and high-volume incremental writes are open work.

## Verification

Run these commands at the repository root.

```text
cargo test --locked --manifest-path shared/crates/fileid-store/Cargo.toml
cargo test --locked --manifest-path platforms/cli/Cargo.toml
cargo build --release --locked --manifest-path shared/crates/fileid-store/Cargo.toml
```

An x64 test used a frozen catalog of 132,129 files and 147,764 distinct file/tag pairs. Both exports measured 20,225,542 bytes with identical contents. Independent decoding checked the projected columns, every tag and the checksum.

| Host | Export | Reopen and index | SQLite batch | FileID batch |
| --- | ---: | ---: | ---: | ---: |
| Windows | 235 ms | 118 ms | 24.00 ms | 0.58 ms |
| Ubuntu under WSL, Windows-mounted volume | 1,933 ms | 178 ms | 25.65 ms | 0.90 ms |

Export time excludes read-back verification. Reopen uses the OS cache after writing. The optional benchmark selects 32 frequent tags, samples up to 224 more by frequency and adds a sentinel query. It checks ordered distinct IDs on every run. Each batch above comprises 257 queries. Timings are medians of seven warm batches with alternating order. SQLite uses a prepared statement on the existing catalog. FileID uses resident posting lists. Each fresh CLI invocation pays the reopen cost. These numbers describe exact tag lookups only and cannot establish full-catalog performance or storage savings.
