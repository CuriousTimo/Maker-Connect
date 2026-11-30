# Binary G-code (.bgcode): our port against libbgcode

**The one reference:** libbgcode (github.com/prusa3d/libbgcode, AGPL-3.0, Prusa's own) at commit
`d7353765` (`d7353765dfc4b74d2503e4c86f081b5429ecec8b`), in `reference/libbgcode`, with the
versions of its dependencies it pins: heatshrink 0.4.1 (`deps/heatshrink/heatshrink.cmake`, the
archive's SHA-256 checked), zlib 1.2.11 (`deps/ZLIB/ZLIB.cmake`, SHA-256 checked), Boost 1.82.0
(`deps/Boost/Boost.cmake`; only Beast's `detail/base64` is used by the convert, and that file is
the same in 1.82.0 and the 1.92 headers it is built with here, checked by the script).

Ours: `crates/hub/src/bgcode/`, a port file by file and function by function of the read side:
`core.rs` (`core/core.hpp`, `core_impl.hpp`, `core.cpp`), `binarize.rs` (the `read_data` of every
block, `uncompress`, `decode_metadata`, `decode_gcode`, `peek_slicer_metadata_block`),
`meatpack.rs` (`unbinarize`), `convert.rs` (`from_binary_to_ascii`, `trim`, `uncomment`; Beast's
`base64::encode`), `heatshrink.rs` (heatshrink 0.4.1's decoder, ISC). No crate for any of it
(owner, 2026-11-30).

**Deflate:** libbgcode inflates with zlib (`binarize.cpp:352-453`: `inflateInit`, `inflate`,
zlib 1.2.11). Ours inflates with the hub's `flate2` (owner, 2026-11-30: "Deflate may stay on
whatever the hub already uses only if libbgcode itself uses zlib for it"); the checks around it
(the size limit, the exact declared size, bytes after the stream left) are ported.

What uses it: the hub reads a `.bgcode`'s details and thumbnails from the text libbgcode's
convert writes of it, its G-code blocks left out (`gcode.rs` `read_binary`); a Marlin (or MK3)
on the agent downloads a `.bgcode` as the text G-code the port converts it to, named `.gcode`
as libbgcode's command names it (`cmd/main.cpp:182-187`) (`prusa_connect.rs` `raw_file`,
`printer_files.rs` `agent_name`, `bytes_for_agent`); a Buddy printer gets the `.bgcode` itself.
Owner, 2026-11-25 (#279).

Proof: `scripts/libbgcode-audit-check.py` builds libbgcode's own `bgcode` command from its
source and runs it and the port (`bgcode::tests::audit_convert_dir`) on the same files. The Rust
tests per row: `bgcode::tests::libbgcode_test_files_convert_byte_for_byte` (libbgcode's two test
files, against its `_ref.gcode` files, byte for byte), `bgcode::tests::broken_files_fail_as_libbgcode`,
`bgcode::convert::tests::*`, `bgcode::binarize::tests::*`, `gcode::tests::binary_gcode_is_read_as_libbgcode_converts_it`.

## 1. What each writes of a file

<!-- generated: begin -->
libbgcode `d7353765`'s own `bgcode` command (built here from its source with zlib 1.2.11, heatshrink 0.4.1 and Boost.Beast 1.82.0's base64, the versions it pins) and the port, on the same files: what each writes, or its error, compared byte for byte. Run by `scripts/libbgcode-audit-check.py`.

**82 of 82 files identical.**

| File | What it shows | libbgcode | Result |
|---|---|---|---|
| `mini_cube_b` | libbgcode's own test file | 641092 bytes, sha256 `bdbccf44443f` | **identical** |
| `mini_cube_ps2.8.1` | libbgcode's own test file | 85838 bytes, sha256 `d4beadca400f` | **identical** |
| `mini_cube_a-g0e0m0c1` | made by libbgcode from `mini_cube_a.gcode`: G-code None, None; metadata None; CRC32 | 641092 bytes, sha256 `bdbccf44443f` | **identical** |
| `mini_cube_a-g0e0m1c1` | made by libbgcode from `mini_cube_a.gcode`: G-code None, None; metadata Deflate; CRC32 | 641092 bytes, sha256 `bdbccf44443f` | **identical** |
| `mini_cube_a-g0e0m3c0` | made by libbgcode from `mini_cube_a.gcode`: G-code None, None; metadata Heatshrink_12_4; no checksum | 641092 bytes, sha256 `bdbccf44443f` | **identical** |
| `mini_cube_a-g0e1m0c1` | made by libbgcode from `mini_cube_a.gcode`: G-code None, MeatPack; metadata None; CRC32 | 601949 bytes, sha256 `be3e2feabb26` | **identical** |
| `mini_cube_a-g0e1m1c1` | made by libbgcode from `mini_cube_a.gcode`: G-code None, MeatPack; metadata Deflate; CRC32 | 601949 bytes, sha256 `be3e2feabb26` | **identical** |
| `mini_cube_a-g0e1m3c0` | made by libbgcode from `mini_cube_a.gcode`: G-code None, MeatPack; metadata Heatshrink_12_4; no checksum | 601949 bytes, sha256 `be3e2feabb26` | **identical** |
| `mini_cube_a-g0e2m0c1` | made by libbgcode from `mini_cube_a.gcode`: G-code None, MeatPackComments; metadata None; CRC32 | 641092 bytes, sha256 `bdbccf44443f` | **identical** |
| `mini_cube_a-g0e2m1c1` | made by libbgcode from `mini_cube_a.gcode`: G-code None, MeatPackComments; metadata Deflate; CRC32 | 641092 bytes, sha256 `bdbccf44443f` | **identical** |
| `mini_cube_a-g0e2m3c0` | made by libbgcode from `mini_cube_a.gcode`: G-code None, MeatPackComments; metadata Heatshrink_12_4; no checksum | 641092 bytes, sha256 `bdbccf44443f` | **identical** |
| `mini_cube_a-g1e0m0c1` | made by libbgcode from `mini_cube_a.gcode`: G-code Deflate, None; metadata None; CRC32 | 641092 bytes, sha256 `bdbccf44443f` | **identical** |
| `mini_cube_a-g1e0m1c1` | made by libbgcode from `mini_cube_a.gcode`: G-code Deflate, None; metadata Deflate; CRC32 | 641092 bytes, sha256 `bdbccf44443f` | **identical** |
| `mini_cube_a-g1e0m3c0` | made by libbgcode from `mini_cube_a.gcode`: G-code Deflate, None; metadata Heatshrink_12_4; no checksum | 641092 bytes, sha256 `bdbccf44443f` | **identical** |
| `mini_cube_a-g1e1m0c1` | made by libbgcode from `mini_cube_a.gcode`: G-code Deflate, MeatPack; metadata None; CRC32 | 601949 bytes, sha256 `be3e2feabb26` | **identical** |
| `mini_cube_a-g1e1m1c1` | made by libbgcode from `mini_cube_a.gcode`: G-code Deflate, MeatPack; metadata Deflate; CRC32 | 601949 bytes, sha256 `be3e2feabb26` | **identical** |
| `mini_cube_a-g1e1m3c0` | made by libbgcode from `mini_cube_a.gcode`: G-code Deflate, MeatPack; metadata Heatshrink_12_4; no checksum | 601949 bytes, sha256 `be3e2feabb26` | **identical** |
| `mini_cube_a-g1e2m0c1` | made by libbgcode from `mini_cube_a.gcode`: G-code Deflate, MeatPackComments; metadata None; CRC32 | 641092 bytes, sha256 `bdbccf44443f` | **identical** |
| `mini_cube_a-g1e2m1c1` | made by libbgcode from `mini_cube_a.gcode`: G-code Deflate, MeatPackComments; metadata Deflate; CRC32 | 641092 bytes, sha256 `bdbccf44443f` | **identical** |
| `mini_cube_a-g1e2m3c0` | made by libbgcode from `mini_cube_a.gcode`: G-code Deflate, MeatPackComments; metadata Heatshrink_12_4; no checksum | 641092 bytes, sha256 `bdbccf44443f` | **identical** |
| `mini_cube_a-g2e0m0c1` | made by libbgcode from `mini_cube_a.gcode`: G-code Heatshrink_11_4, None; metadata None; CRC32 | 641092 bytes, sha256 `bdbccf44443f` | **identical** |
| `mini_cube_a-g2e0m1c1` | made by libbgcode from `mini_cube_a.gcode`: G-code Heatshrink_11_4, None; metadata Deflate; CRC32 | 641092 bytes, sha256 `bdbccf44443f` | **identical** |
| `mini_cube_a-g2e0m3c0` | made by libbgcode from `mini_cube_a.gcode`: G-code Heatshrink_11_4, None; metadata Heatshrink_12_4; no checksum | 641092 bytes, sha256 `bdbccf44443f` | **identical** |
| `mini_cube_a-g2e1m0c1` | made by libbgcode from `mini_cube_a.gcode`: G-code Heatshrink_11_4, MeatPack; metadata None; CRC32 | 601949 bytes, sha256 `be3e2feabb26` | **identical** |
| `mini_cube_a-g2e1m1c1` | made by libbgcode from `mini_cube_a.gcode`: G-code Heatshrink_11_4, MeatPack; metadata Deflate; CRC32 | 601949 bytes, sha256 `be3e2feabb26` | **identical** |
| `mini_cube_a-g2e1m3c0` | made by libbgcode from `mini_cube_a.gcode`: G-code Heatshrink_11_4, MeatPack; metadata Heatshrink_12_4; no checksum | 601949 bytes, sha256 `be3e2feabb26` | **identical** |
| `mini_cube_a-g2e2m0c1` | made by libbgcode from `mini_cube_a.gcode`: G-code Heatshrink_11_4, MeatPackComments; metadata None; CRC32 | 641092 bytes, sha256 `bdbccf44443f` | **identical** |
| `mini_cube_a-g2e2m1c1` | made by libbgcode from `mini_cube_a.gcode`: G-code Heatshrink_11_4, MeatPackComments; metadata Deflate; CRC32 | 641092 bytes, sha256 `bdbccf44443f` | **identical** |
| `mini_cube_a-g2e2m3c0` | made by libbgcode from `mini_cube_a.gcode`: G-code Heatshrink_11_4, MeatPackComments; metadata Heatshrink_12_4; no checksum | 641092 bytes, sha256 `bdbccf44443f` | **identical** |
| `mini_cube_a-g3e0m0c1` | made by libbgcode from `mini_cube_a.gcode`: G-code Heatshrink_12_4, None; metadata None; CRC32 | 641092 bytes, sha256 `bdbccf44443f` | **identical** |
| `mini_cube_a-g3e0m1c1` | made by libbgcode from `mini_cube_a.gcode`: G-code Heatshrink_12_4, None; metadata Deflate; CRC32 | 641092 bytes, sha256 `bdbccf44443f` | **identical** |
| `mini_cube_a-g3e0m3c0` | made by libbgcode from `mini_cube_a.gcode`: G-code Heatshrink_12_4, None; metadata Heatshrink_12_4; no checksum | 641092 bytes, sha256 `bdbccf44443f` | **identical** |
| `mini_cube_a-g3e1m0c1` | made by libbgcode from `mini_cube_a.gcode`: G-code Heatshrink_12_4, MeatPack; metadata None; CRC32 | 601949 bytes, sha256 `be3e2feabb26` | **identical** |
| `mini_cube_a-g3e1m1c1` | made by libbgcode from `mini_cube_a.gcode`: G-code Heatshrink_12_4, MeatPack; metadata Deflate; CRC32 | 601949 bytes, sha256 `be3e2feabb26` | **identical** |
| `mini_cube_a-g3e1m3c0` | made by libbgcode from `mini_cube_a.gcode`: G-code Heatshrink_12_4, MeatPack; metadata Heatshrink_12_4; no checksum | 601949 bytes, sha256 `be3e2feabb26` | **identical** |
| `mini_cube_a-g3e2m0c1` | made by libbgcode from `mini_cube_a.gcode`: G-code Heatshrink_12_4, MeatPackComments; metadata None; CRC32 | 641092 bytes, sha256 `bdbccf44443f` | **identical** |
| `mini_cube_a-g3e2m1c1` | made by libbgcode from `mini_cube_a.gcode`: G-code Heatshrink_12_4, MeatPackComments; metadata Deflate; CRC32 | 641092 bytes, sha256 `bdbccf44443f` | **identical** |
| `mini_cube_a-g3e2m3c0` | made by libbgcode from `mini_cube_a.gcode`: G-code Heatshrink_12_4, MeatPackComments; metadata Heatshrink_12_4; no checksum | 641092 bytes, sha256 `bdbccf44443f` | **identical** |
| `mini_cube_ps2.8.1-g0e0m0c1` | made by libbgcode from `mini_cube_ps2.8.1.gcode`: G-code None, None; metadata None; CRC32 | 85818 bytes, sha256 `e8cb9527cc82` | **identical** |
| `mini_cube_ps2.8.1-g0e0m1c1` | made by libbgcode from `mini_cube_ps2.8.1.gcode`: G-code None, None; metadata Deflate; CRC32 | 85818 bytes, sha256 `e8cb9527cc82` | **identical** |
| `mini_cube_ps2.8.1-g0e0m3c0` | made by libbgcode from `mini_cube_ps2.8.1.gcode`: G-code None, None; metadata Heatshrink_12_4; no checksum | 85818 bytes, sha256 `e8cb9527cc82` | **identical** |
| `mini_cube_ps2.8.1-g0e1m0c1` | made by libbgcode from `mini_cube_ps2.8.1.gcode`: G-code None, MeatPack; metadata None; CRC32 | 80065 bytes, sha256 `3cf1804b7d86` | **identical** |
| `mini_cube_ps2.8.1-g0e1m1c1` | made by libbgcode from `mini_cube_ps2.8.1.gcode`: G-code None, MeatPack; metadata Deflate; CRC32 | 80065 bytes, sha256 `3cf1804b7d86` | **identical** |
| `mini_cube_ps2.8.1-g0e1m3c0` | made by libbgcode from `mini_cube_ps2.8.1.gcode`: G-code None, MeatPack; metadata Heatshrink_12_4; no checksum | 80065 bytes, sha256 `3cf1804b7d86` | **identical** |
| `mini_cube_ps2.8.1-g0e2m0c1` | made by libbgcode from `mini_cube_ps2.8.1.gcode`: G-code None, MeatPackComments; metadata None; CRC32 | 85818 bytes, sha256 `e8cb9527cc82` | **identical** |
| `mini_cube_ps2.8.1-g0e2m1c1` | made by libbgcode from `mini_cube_ps2.8.1.gcode`: G-code None, MeatPackComments; metadata Deflate; CRC32 | 85818 bytes, sha256 `e8cb9527cc82` | **identical** |
| `mini_cube_ps2.8.1-g0e2m3c0` | made by libbgcode from `mini_cube_ps2.8.1.gcode`: G-code None, MeatPackComments; metadata Heatshrink_12_4; no checksum | 85818 bytes, sha256 `e8cb9527cc82` | **identical** |
| `mini_cube_ps2.8.1-g1e0m0c1` | made by libbgcode from `mini_cube_ps2.8.1.gcode`: G-code Deflate, None; metadata None; CRC32 | 85818 bytes, sha256 `e8cb9527cc82` | **identical** |
| `mini_cube_ps2.8.1-g1e0m1c1` | made by libbgcode from `mini_cube_ps2.8.1.gcode`: G-code Deflate, None; metadata Deflate; CRC32 | 85818 bytes, sha256 `e8cb9527cc82` | **identical** |
| `mini_cube_ps2.8.1-g1e0m3c0` | made by libbgcode from `mini_cube_ps2.8.1.gcode`: G-code Deflate, None; metadata Heatshrink_12_4; no checksum | 85818 bytes, sha256 `e8cb9527cc82` | **identical** |
| `mini_cube_ps2.8.1-g1e1m0c1` | made by libbgcode from `mini_cube_ps2.8.1.gcode`: G-code Deflate, MeatPack; metadata None; CRC32 | 80065 bytes, sha256 `3cf1804b7d86` | **identical** |
| `mini_cube_ps2.8.1-g1e1m1c1` | made by libbgcode from `mini_cube_ps2.8.1.gcode`: G-code Deflate, MeatPack; metadata Deflate; CRC32 | 80065 bytes, sha256 `3cf1804b7d86` | **identical** |
| `mini_cube_ps2.8.1-g1e1m3c0` | made by libbgcode from `mini_cube_ps2.8.1.gcode`: G-code Deflate, MeatPack; metadata Heatshrink_12_4; no checksum | 80065 bytes, sha256 `3cf1804b7d86` | **identical** |
| `mini_cube_ps2.8.1-g1e2m0c1` | made by libbgcode from `mini_cube_ps2.8.1.gcode`: G-code Deflate, MeatPackComments; metadata None; CRC32 | 85818 bytes, sha256 `e8cb9527cc82` | **identical** |
| `mini_cube_ps2.8.1-g1e2m1c1` | made by libbgcode from `mini_cube_ps2.8.1.gcode`: G-code Deflate, MeatPackComments; metadata Deflate; CRC32 | 85818 bytes, sha256 `e8cb9527cc82` | **identical** |
| `mini_cube_ps2.8.1-g1e2m3c0` | made by libbgcode from `mini_cube_ps2.8.1.gcode`: G-code Deflate, MeatPackComments; metadata Heatshrink_12_4; no checksum | 85818 bytes, sha256 `e8cb9527cc82` | **identical** |
| `mini_cube_ps2.8.1-g2e0m0c1` | made by libbgcode from `mini_cube_ps2.8.1.gcode`: G-code Heatshrink_11_4, None; metadata None; CRC32 | 85818 bytes, sha256 `e8cb9527cc82` | **identical** |
| `mini_cube_ps2.8.1-g2e0m1c1` | made by libbgcode from `mini_cube_ps2.8.1.gcode`: G-code Heatshrink_11_4, None; metadata Deflate; CRC32 | 85818 bytes, sha256 `e8cb9527cc82` | **identical** |
| `mini_cube_ps2.8.1-g2e0m3c0` | made by libbgcode from `mini_cube_ps2.8.1.gcode`: G-code Heatshrink_11_4, None; metadata Heatshrink_12_4; no checksum | 85818 bytes, sha256 `e8cb9527cc82` | **identical** |
| `mini_cube_ps2.8.1-g2e1m0c1` | made by libbgcode from `mini_cube_ps2.8.1.gcode`: G-code Heatshrink_11_4, MeatPack; metadata None; CRC32 | 80065 bytes, sha256 `3cf1804b7d86` | **identical** |
| `mini_cube_ps2.8.1-g2e1m1c1` | made by libbgcode from `mini_cube_ps2.8.1.gcode`: G-code Heatshrink_11_4, MeatPack; metadata Deflate; CRC32 | 80065 bytes, sha256 `3cf1804b7d86` | **identical** |
| `mini_cube_ps2.8.1-g2e1m3c0` | made by libbgcode from `mini_cube_ps2.8.1.gcode`: G-code Heatshrink_11_4, MeatPack; metadata Heatshrink_12_4; no checksum | 80065 bytes, sha256 `3cf1804b7d86` | **identical** |
| `mini_cube_ps2.8.1-g2e2m0c1` | made by libbgcode from `mini_cube_ps2.8.1.gcode`: G-code Heatshrink_11_4, MeatPackComments; metadata None; CRC32 | 85818 bytes, sha256 `e8cb9527cc82` | **identical** |
| `mini_cube_ps2.8.1-g2e2m1c1` | made by libbgcode from `mini_cube_ps2.8.1.gcode`: G-code Heatshrink_11_4, MeatPackComments; metadata Deflate; CRC32 | 85818 bytes, sha256 `e8cb9527cc82` | **identical** |
| `mini_cube_ps2.8.1-g2e2m3c0` | made by libbgcode from `mini_cube_ps2.8.1.gcode`: G-code Heatshrink_11_4, MeatPackComments; metadata Heatshrink_12_4; no checksum | 85818 bytes, sha256 `e8cb9527cc82` | **identical** |
| `mini_cube_ps2.8.1-g3e0m0c1` | made by libbgcode from `mini_cube_ps2.8.1.gcode`: G-code Heatshrink_12_4, None; metadata None; CRC32 | 85818 bytes, sha256 `e8cb9527cc82` | **identical** |
| `mini_cube_ps2.8.1-g3e0m1c1` | made by libbgcode from `mini_cube_ps2.8.1.gcode`: G-code Heatshrink_12_4, None; metadata Deflate; CRC32 | 85818 bytes, sha256 `e8cb9527cc82` | **identical** |
| `mini_cube_ps2.8.1-g3e0m3c0` | made by libbgcode from `mini_cube_ps2.8.1.gcode`: G-code Heatshrink_12_4, None; metadata Heatshrink_12_4; no checksum | 85818 bytes, sha256 `e8cb9527cc82` | **identical** |
| `mini_cube_ps2.8.1-g3e1m0c1` | made by libbgcode from `mini_cube_ps2.8.1.gcode`: G-code Heatshrink_12_4, MeatPack; metadata None; CRC32 | 80065 bytes, sha256 `3cf1804b7d86` | **identical** |
| `mini_cube_ps2.8.1-g3e1m1c1` | made by libbgcode from `mini_cube_ps2.8.1.gcode`: G-code Heatshrink_12_4, MeatPack; metadata Deflate; CRC32 | 80065 bytes, sha256 `3cf1804b7d86` | **identical** |
| `mini_cube_ps2.8.1-g3e1m3c0` | made by libbgcode from `mini_cube_ps2.8.1.gcode`: G-code Heatshrink_12_4, MeatPack; metadata Heatshrink_12_4; no checksum | 80065 bytes, sha256 `3cf1804b7d86` | **identical** |
| `mini_cube_ps2.8.1-g3e2m0c1` | made by libbgcode from `mini_cube_ps2.8.1.gcode`: G-code Heatshrink_12_4, MeatPackComments; metadata None; CRC32 | 85818 bytes, sha256 `e8cb9527cc82` | **identical** |
| `mini_cube_ps2.8.1-g3e2m1c1` | made by libbgcode from `mini_cube_ps2.8.1.gcode`: G-code Heatshrink_12_4, MeatPackComments; metadata Deflate; CRC32 | 85818 bytes, sha256 `e8cb9527cc82` | **identical** |
| `mini_cube_ps2.8.1-g3e2m3c0` | made by libbgcode from `mini_cube_ps2.8.1.gcode`: G-code Heatshrink_12_4, MeatPackComments; metadata Heatshrink_12_4; no checksum | 85818 bytes, sha256 `e8cb9527cc82` | **identical** |
| `broken_crc` | the last checksum byte changed | error `Invalid checksum` | **identical** |
| `broken_cut` | cut one byte short | error `Read error` | **identical** |
| `broken_cut_header` | only the file header | error `Read error` | **identical** |
| `broken_version` | version 2 | 641092 bytes, sha256 `bdbccf44443f` | **identical** |
| `broken_checksum_type` | checksum type 2 | error `Invalid checksum type` | **identical** |
| `broken_block_type` | first block type 9 | error `Invalid block type` | **identical** |
| `broken_compression` | first block compression 7 | error `Invalid compression type` | **identical** |
| `broken_first_block` | first block a thumbnail | error `Invalid block type` | **identical** |

**34 of 34 cited line ranges hold the name cited** (every `` `name` `` followed by `(file.cpp:a-b)` in `crates/hub/src/bgcode/*.rs`, looked up in libbgcode's source):

| Port file | Name | libbgcode lines | Result |
|---|---|---|---|
| `binarize.rs` | `block_sizes_within_limit` | `binarize.cpp:68-72` | **identical** |
| `binarize.rs` | `EMetadataEncodingType::JSON` | `core.hpp:76-80` | **identical** |
| `binarize.rs` | `decode_metadata` | `binarize.cpp:106-139` | **identical** |
| `binarize.rs` | `decode_gcode` | `binarize.cpp:181-198` | **identical** |
| `binarize.rs` | `uncompress` | `binarize.cpp:342-547` | **identical** |
| `binarize.rs` | `BaseMetadataBlock` | `binarize.hpp:19-28` | **identical** |
| `binarize.rs` | `read_data` | `binarize.cpp:600-630` | **identical** |
| `binarize.rs` | `Slicer3MetadataBlock::json` | `binarize.cpp:961-968` | **identical** |
| `binarize.rs` | `ThumbnailBlock` | `binarize.hpp:54-63` | **identical** |
| `binarize.rs` | `read_data` | `binarize.cpp:785-817` | **identical** |
| `binarize.rs` | `GCodeBlock` | `binarize.hpp:65-74` | **identical** |
| `binarize.rs` | `read_data` | `binarize.cpp:875-914` | **identical** |
| `binarize.rs` | `EPeekSlicerMetadataResult` | `binarize.hpp:100-105` | **identical** |
| `binarize.rs` | `peek_slicer_metadata_block` | `binarize.cpp:1008-1021` | **identical** |
| `convert.rs` | `from_binary_to_ascii` | `convert.cpp:632-908` | **identical** |
| `convert.rs` | `trim` | `convert.cpp:157-169` | **identical** |
| `convert.rs` | `uncomment` | `convert.cpp:171-174` | **identical** |
| `convert.rs` | `write_metadata` | `convert.cpp:644-650` | **identical** |
| `convert.rs` | `remove_empty_lines` | `convert.cpp:774-793` | **identical** |
| `convert.rs` | `from_binary_to_ascii` | `convert.cpp:632-908` | **identical** |
| `core.rs` | `translate_result` | `core.cpp:221-259` | **identical** |
| `core.rs` | `compression_types_count` | `core_impl.hpp:173-175` | **identical** |
| `core.rs` | `crc32_sw` | `core_impl.hpp:78-97` | **identical** |
| `core.rs` | `verify_block_checksum` | `core.cpp:22-62` | **identical** |
| `core.rs` | `is_valid_binary_gcode` | `core.cpp:261-422` | **identical** |
| `core.rs` | `read_header` | `core.cpp:424-428` | **identical** |
| `core.rs` | `read_next_block_header` | `core.cpp:430-442` | **identical** |
| `core.rs` | `read_next_block_header` | `core.cpp:444-481` | **identical** |
| `core.rs` | `block_parameters_size` | `core.cpp:483-495` | **identical** |
| `core.rs` | `skip_block` | `core.cpp:503-507` | **identical** |
| `core.rs` | `block_payload_size` | `core.cpp:509-515` | **identical** |
| `core.rs` | `checksum_size` | `core.cpp:517-525` | **identical** |
| `core.rs` | `block_content_size` | `core.cpp:527-530` | **identical** |
| `meatpack.rs` | `unbinarize` | `meatpack.cpp:261-471` | **identical** |
<!-- generated: end -->

## 2. Not covered

- **Writing `.bgcode`** (`from_ascii_to_binary`, `Binarizer`, `compress`, the MeatPack encoder,
  heatshrink's encoder): not ported, no caller.
- **zlib's inflate itself** is `flate2`'s (miniz_oxide), not ported; compared only through the
  Deflate files in section 1 and the unit test `deflate_as_the_reference_checks_it`.
- **`feof`**: the reference asks it after a read that got all its bytes or after an `fseek`,
  where stdio has it cleared; not kept (comment at the top of `core.rs`). A file shorter than
  the magic: the reference compares bytes it did not read; ours takes it as not the magic.
- **I/O errors** (`ferror`, a failing write): bytes in memory, none.
- **The JSON slicer metadata block** (`prusaslicer_json_config`): ported, but in no file of
  section 1 (none of libbgcode's test files has one).
- **Files larger than memory**: the port reads the whole file; the reference streams it.
- Not tried on a real Marlin or MK3 on the agent.
