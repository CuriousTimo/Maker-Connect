//! Port of libbgcode `src/LibBGCode/binarize/binarize.cpp` (d7353765, AGPL-3.0): the read side
//! (`read_data` of every block, `uncompress`, `decode_metadata`, `decode_gcode`,
//! `peek_slicer_metadata_block`). Writing (`Binarizer`, `compress`, `encode_*`) is not ported
//! (no caller).
//!
//! Deflate: libbgcode calls zlib (`inflateInit`, `inflate`; binarize.cpp:352-453, zlib 1.2.11
//! pinned in `deps/ZLIB/ZLIB.cmake`). Here zlib's inflate is the hub's `flate2` (owner,
//! 2026-11-30: Deflate may stay on what the hub uses, as libbgcode uses zlib for it); the
//! loop around it is ported. Heatshrink is ported ([`super::heatshrink`]).

use super::core::*;
use super::heatshrink::*;

/// `g_max_block_data_size` (binarize.cpp:60).
const MAX_BLOCK_DATA_SIZE: usize = 16 * 1024 * 1024;

/// `block_sizes_within_limit` (binarize.cpp:68-72).
fn block_sizes_within_limit(block_header: &BlockHeader) -> bool {
    block_header.uncompressed_size as usize <= MAX_BLOCK_DATA_SIZE
        && block_header.compressed_size as usize <= MAX_BLOCK_DATA_SIZE
}

/// `metadata_encoding_types_count`, `thumbnail_formats_count`, `gcode_encoding_types_count`
/// (binarize.cpp:74-76).
const METADATA_ENCODING_TYPES_COUNT: u16 = 1 + 1;
const THUMBNAIL_FORMATS_COUNT: u16 = 1 + 2;
const GCODE_ENCODING_TYPES_COUNT: u16 = 1 + 2;

/// `EMetadataEncodingType::JSON` (core.hpp:76-80).
const JSON: u16 = 1;

/// `decode_metadata` (binarize.cpp:106-139). Any value other than `INI` (0) decodes as JSON,
/// as an `enum class` switch without `default` does for the one value (2) the check above
/// lets through: nothing. Here 2 adds nothing, as there.
fn decode_metadata(src: &[u8], dst: &mut Vec<(Vec<u8>, Vec<u8>)>, encoding_type: u16) -> bool {
    match encoding_type {
        0 => {
            let mut begin = 0;
            while begin != src.len() {
                let end = src[begin..]
                    .iter()
                    .position(|&b| b == b'\n')
                    .map_or(src.len(), |p| begin + p);
                let item = &src[begin..end];
                if let Some(pos) = item.iter().position(|&b| b == b'=') {
                    dst.push((item[..pos].to_vec(), item[pos + 1..].to_vec()));
                }
                begin = if end == src.len() { end } else { end + 1 };
            }
        }
        JSON => dst.push((Vec::new(), src.to_vec())),
        _ => {}
    }
    true
}

/// `decode_gcode` (binarize.cpp:181-198); encoding 3 (let through by the check, `>` not
/// `>=`) matches no case: nothing.
fn decode_gcode(src: &[u8], dst: &mut Vec<u8>, encoding_type: u16) -> bool {
    match encoding_type {
        0 => dst.extend_from_slice(src),
        1 | 2 => super::meatpack::unbinarize(src, dst),
        _ => {}
    }
    true
}

/// `uncompress` (binarize.cpp:342-547).
fn uncompress(
    src: &[u8],
    dst: &mut Vec<u8>,
    compression_type: u16,
    uncompressed_size: usize,
) -> bool {
    if uncompressed_size > MAX_BLOCK_DATA_SIZE {
        return false;
    }
    match compression_type {
        DEFLATE => {
            dst.clear();
            if src.is_empty() && uncompressed_size == 0 {
                return true;
            }
            // zlib's `inflate` to `Z_STREAM_END`, bytes after the stream left as the reference
            // leaves them; more output than the limit fails (the `g_max_block_data_size`
            // checks), and so does any size but the declared one.
            let mut strm = flate2::Decompress::new(true);
            dst.reserve(uncompressed_size);
            loop {
                if dst.len() > MAX_BLOCK_DATA_SIZE {
                    return false;
                }
                let room = (MAX_BLOCK_DATA_SIZE + 1 - dst.len()).min(64 * 1024);
                dst.reserve(room);
                let in_before = strm.total_in();
                let out_before = strm.total_out();
                let consumed = in_before as usize;
                match strm.decompress_vec(&src[consumed..], dst, flate2::FlushDecompress::Finish) {
                    Ok(flate2::Status::StreamEnd) => break,
                    Ok(_) => {
                        if strm.total_in() == in_before && strm.total_out() == out_before {
                            return false;
                        }
                    }
                    Err(_) => return false,
                }
            }
            if dst.len() > MAX_BLOCK_DATA_SIZE {
                return false;
            }
            dst.len() == uncompressed_size
        }
        HEATSHRINK_11_4 | HEATSHRINK_12_4 => {
            if uncompressed_size == 0 {
                if !src.is_empty() {
                    return false;
                }
                dst.clear();
                return true;
            }
            let window_sz = if compression_type == HEATSHRINK_11_4 {
                11
            } else {
                12
            };
            let lookahead_sz = 4;
            let input_buffer_size = 2048;
            let Some(mut decoder) =
                HeatshrinkDecoder::alloc(input_buffer_size, window_sz, lookahead_sz)
            else {
                return false;
            };
            dst.resize(uncompressed_size, 0);
            let mut sunk = 0usize;
            let mut polled = 0usize;
            let compressed_size = src.len();
            while sunk < compressed_size {
                let sunk_before = sunk;
                let polled_before = polled;
                let mut count = 0;
                if decoder.sink(&src[sunk..], &mut count) < 0 {
                    return false;
                }
                sunk += count;
                loop {
                    let poll_res = decoder.poll(&mut dst[polled..uncompressed_size], &mut count);
                    if poll_res < 0 {
                        return false;
                    }
                    polled += count;
                    if !(polled < uncompressed_size && poll_res == HSDR_POLL_MORE) {
                        break;
                    }
                }
                if sunk == sunk_before && polled == polled_before {
                    return false;
                }
            }
            if polled != uncompressed_size {
                return false;
            }
            decoder.finish() == HSDR_FINISH_DONE
        }
        _ => true,
    }
}

/// `read_from_file` of a block's data: none read when its size is 0.
fn read_data_bytes(file: &mut File, data_size: usize) -> Option<Vec<u8>> {
    if data_size == 0 {
        return Some(Vec::new());
    }
    file.read(data_size).map(<[u8]>::to_vec)
}

/// The checksum after a block's payload, read and not checked (every `read_data`).
fn read_checksum(file: &mut File, file_header: &FileHeader) -> EResult {
    if file_header.checksum_type != CHECKSUM_NONE {
        let mut cs = Checksum::new(file_header.checksum_type);
        return cs.read(file);
    }
    EResult::Success
}

/// `BaseMetadataBlock` (binarize.hpp:19-28) and its `read_data` (binarize.cpp:600-630). File,
/// print, printer, slicer and slicer3 metadata blocks all read as it, then their checksum
/// (binarize.cpp:649-667, 686-704, 723-741, 933-951, 988-1006).
#[derive(Default)]
pub struct MetadataBlock {
    pub encoding_type: u16,
    pub raw_data: Vec<(Vec<u8>, Vec<u8>)>,
}

impl MetadataBlock {
    pub fn read_data(
        &mut self,
        file: &mut File,
        file_header: &FileHeader,
        block_header: &BlockHeader,
    ) -> EResult {
        let compression_type = block_header.compression;
        if !block_sizes_within_limit(block_header) {
            return EResult::BlockTooLarge;
        }
        let Some(encoding_type) = file.read_u16() else {
            return EResult::ReadError;
        };
        self.encoding_type = encoding_type;
        if self.encoding_type > METADATA_ENCODING_TYPES_COUNT {
            return EResult::InvalidMetadataEncodingType;
        }
        let data_size = if compression_type == COMPRESSION_NONE {
            block_header.uncompressed_size
        } else {
            block_header.compressed_size
        } as usize;
        let Some(data) = read_data_bytes(file, data_size) else {
            return EResult::ReadError;
        };
        let mut uncompressed_data = Vec::new();
        if compression_type != COMPRESSION_NONE
            && !uncompress(
                &data,
                &mut uncompressed_data,
                compression_type,
                block_header.uncompressed_size as usize,
            )
        {
            return EResult::DataUncompressionError;
        }
        let decoded = if compression_type == COMPRESSION_NONE {
            &data
        } else {
            &uncompressed_data
        };
        if !decode_metadata(decoded, &mut self.raw_data, self.encoding_type) {
            return EResult::MetadataDecodingError;
        }
        read_checksum(file, file_header)
    }

    /// `Slicer3MetadataBlock::json` (binarize.cpp:961-968).
    pub fn json(&self) -> &[u8] {
        self.raw_data.first().map_or(&[], |(_, v)| v.as_slice())
    }
}

/// `ThumbnailBlock` (binarize.hpp:54-63) and its `read_data` (binarize.cpp:785-817).
#[derive(Default)]
pub struct ThumbnailBlock {
    pub params: ThumbnailParams,
    pub data: Vec<u8>,
}

impl ThumbnailBlock {
    pub fn read_data(
        &mut self,
        file: &mut File,
        file_header: &FileHeader,
        block_header: &BlockHeader,
    ) -> EResult {
        let res = self.params.read(file);
        if res != EResult::Success {
            return res;
        }
        if self.params.format >= THUMBNAIL_FORMATS_COUNT {
            return EResult::InvalidThumbnailFormat;
        }
        if self.params.width == 0 {
            return EResult::InvalidThumbnailWidth;
        }
        if self.params.height == 0 {
            return EResult::InvalidThumbnailHeight;
        }
        if block_header.uncompressed_size == 0 {
            return EResult::InvalidThumbnailDataSize;
        }
        if !block_sizes_within_limit(block_header) {
            return EResult::BlockTooLarge;
        }
        match file.read(block_header.uncompressed_size as usize) {
            Some(d) => self.data = d.to_vec(),
            None => return EResult::ReadError,
        }
        read_checksum(file, file_header)
    }
}

/// `GCodeBlock` (binarize.hpp:65-74) and its `read_data` (binarize.cpp:875-914).
#[derive(Default)]
pub struct GCodeBlock {
    pub encoding_type: u16,
    pub raw_data: Vec<u8>,
}

impl GCodeBlock {
    pub fn read_data(
        &mut self,
        file: &mut File,
        file_header: &FileHeader,
        block_header: &BlockHeader,
    ) -> EResult {
        let compression_type = block_header.compression;
        if !block_sizes_within_limit(block_header) {
            return EResult::BlockTooLarge;
        }
        let Some(encoding_type) = file.read_u16() else {
            return EResult::ReadError;
        };
        self.encoding_type = encoding_type;
        if self.encoding_type > GCODE_ENCODING_TYPES_COUNT {
            return EResult::InvalidGCodeEncodingType;
        }
        let data_size = if compression_type == COMPRESSION_NONE {
            block_header.uncompressed_size
        } else {
            block_header.compressed_size
        } as usize;
        let Some(data) = read_data_bytes(file, data_size) else {
            return EResult::ReadError;
        };
        let mut uncompressed_data = Vec::new();
        if compression_type != COMPRESSION_NONE
            && !uncompress(
                &data,
                &mut uncompressed_data,
                compression_type,
                block_header.uncompressed_size as usize,
            )
        {
            return EResult::DataUncompressionError;
        }
        let decoded = if compression_type == COMPRESSION_NONE {
            &data
        } else {
            &uncompressed_data
        };
        if !decode_gcode(decoded, &mut self.raw_data, self.encoding_type) {
            return EResult::GCodeDecodingError;
        }
        read_checksum(file, file_header)
    }
}

/// `EPeekSlicerMetadataResult` (binarize.hpp:100-105).
#[derive(PartialEq, Eq)]
pub enum EPeekSlicerMetadataResult {
    Slicer3MetadataFound,
    SlicerMetadataFound,
    OtherBlockFound,
    ReadError,
}

/// `peek_slicer_metadata_block` (binarize.cpp:1008-1021).
pub fn peek_slicer_metadata_block(
    file: &mut File,
    block_header: &BlockHeader,
) -> EPeekSlicerMetadataResult {
    if block_header.r#type != SLICER_METADATA {
        return EPeekSlicerMetadataResult::OtherBlockFound;
    }
    let pos = file.tell();
    let Some(encoding_type) = file.read_u16() else {
        return EPeekSlicerMetadataResult::ReadError;
    };
    file.seek(pos);
    if encoding_type == JSON {
        EPeekSlicerMetadataResult::Slicer3MetadataFound
    } else {
        EPeekSlicerMetadataResult::SlicerMetadataFound
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deflate through flate2 as zlib's inflate: a stream of the declared size, one of another
    /// size, and one with bytes after its end (left, binarize.cpp:399-405).
    #[test]
    fn deflate_as_the_reference_checks_it() {
        use std::io::Write;
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        z.write_all(b"key=value\n").unwrap();
        let mut stream = z.finish().unwrap();
        let mut out = Vec::new();
        assert!(uncompress(&stream, &mut out, DEFLATE, 10));
        assert_eq!(out, b"key=value\n");
        assert!(!uncompress(&stream, &mut out, DEFLATE, 9));
        stream.extend([1, 2, 3]);
        assert!(uncompress(&stream, &mut out, DEFLATE, 10));
        assert!(!uncompress(&[], &mut out, DEFLATE, 1));
        assert!(uncompress(&[], &mut out, DEFLATE, 0));
    }

    /// INI lines: one without `=` skipped, the last without `\n` kept (binarize.cpp:113-126).
    #[test]
    fn ini_metadata_as_the_reference_splits_it() {
        let mut dst = Vec::new();
        decode_metadata(b"a=1\nnoequals\nb==2", &mut dst, 0);
        assert_eq!(
            dst,
            vec![
                (b"a".to_vec(), b"1".to_vec()),
                (b"b".to_vec(), b"=2".to_vec())
            ]
        );
    }
}
