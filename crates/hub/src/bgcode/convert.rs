//! Port of libbgcode `src/LibBGCode/convert/convert.cpp` (d7353765, AGPL-3.0):
//! `from_binary_to_ascii` (convert.cpp:632-908) with `trim` and `uncomment`
//! (convert.cpp:157-174). `from_ascii_to_binary` is not ported (no caller). The thumbnails'
//! base64 is Boost.Beast's `base64::encode` (Boost 1.82.0, `deps/Boost/Boost.cmake`), ported
//! below.

use super::binarize::*;
use super::core::*;

/// `trim` (convert.cpp:157-169).
pub fn trim(s: &[u8]) -> &[u8] {
    if s.is_empty() {
        return &[];
    }
    let ws = |c: u8| c == b' ' || c == b'\t';
    let mut start = 0;
    while start < s.len() - 1 && ws(s[start]) {
        start += 1;
    }
    let mut end = s.len() - 1;
    while end > 0 && ws(s[end]) {
        end -= 1;
    }
    if (start == end && ws(s[end])) || start > end {
        &[]
    } else {
        &s[start..=end]
    }
}

/// `uncomment` (convert.cpp:171-174).
pub fn uncomment(s: &[u8]) -> &[u8] {
    if s.first() == Some(&b';') {
        trim(&s[1..])
    } else {
        s
    }
}

/// Boost.Beast 1.82.0 `detail::base64::encode` (`boost/beast/core/detail/base64.ipp:102-139`),
/// alphabet `get_alphabet` (:54-64), padded with `=`.
fn base64_encode(src: &[u8]) -> Vec<u8> {
    const TAB: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::with_capacity(4 * src.len().div_ceil(3));
    let (whole, rest) = src.as_chunks::<3>();
    for i in whole {
        out.push(TAB[((i[0] & 0xfc) >> 2) as usize]);
        out.push(TAB[(((i[0] & 0x03) << 4) + ((i[1] & 0xf0) >> 4)) as usize]);
        out.push(TAB[(((i[2] & 0xc0) >> 6) + ((i[1] & 0x0f) << 2)) as usize]);
        out.push(TAB[(i[2] & 0x3f) as usize]);
    }
    match *rest {
        [a, b] => {
            out.push(TAB[((a & 0xfc) >> 2) as usize]);
            out.push(TAB[(((a & 0x03) << 4) + ((b & 0xf0) >> 4)) as usize]);
            out.push(TAB[((b & 0x0f) << 2) as usize]);
            out.push(b'=');
        }
        [a] => {
            out.push(TAB[((a & 0xfc) >> 2) as usize]);
            out.push(TAB[((a & 0x03) << 4) as usize]);
            out.extend_from_slice(b"==");
        }
        _ => {}
    }
    out
}

/// `write_metadata` (convert.cpp:644-650).
fn write_metadata(dst: &mut Vec<u8>, data: &[(Vec<u8>, Vec<u8>)]) {
    for (key, value) in data {
        dst.extend_from_slice(b"; ");
        dst.extend_from_slice(key);
        dst.extend_from_slice(b" = ");
        dst.extend_from_slice(value);
        dst.push(b'\n');
    }
}

/// `remove_empty_lines` (convert.cpp:774-793). A block whose last line has no `\n` (the
/// reference steps past the end there, `begin_it = ++end_it`) keeps that line and ends.
fn remove_empty_lines(data: &[u8]) -> Vec<u8> {
    let mut ret = Vec::new();
    for line in data.split_inclusive(|&b| b == b'\n') {
        let original_line = line.strip_suffix(b"\n").unwrap_or(line);
        if !uncomment(trim(original_line)).is_empty() {
            ret.extend_from_slice(original_line);
            ret.push(b'\n');
        }
    }
    ret
}

/// `from_binary_to_ascii` (convert.cpp:632-908), writing to `dst`. `gcode` false leaves the
/// G-code blocks out (ours, for the hub's reader of details and thumbnails: everything else
/// written as the reference writes it).
pub fn from_binary_to_ascii(src: &[u8], dst: &mut Vec<u8>, verify_checksum: bool) -> EResult {
    convert(src, dst, verify_checksum, true)
}

/// [`from_binary_to_ascii`] without the G-code blocks.
pub fn metadata_to_ascii(src: &[u8], dst: &mut Vec<u8>) -> EResult {
    convert(src, dst, true, false)
}

macro_rules! check {
    ($e:expr) => {{
        let res = $e;
        if res != EResult::Success {
            return res;
        }
    }};
}

fn convert(src: &[u8], dst: &mut Vec<u8>, verify_checksum: bool, gcode: bool) -> EResult {
    let checksum_buffer_size = if verify_checksum { 65535 } else { 0 };
    let src_file = &mut File::new(src);
    check!(is_valid_binary_gcode(src_file, true, 0));
    let file_size = src_file.size();
    src_file.rewind();

    // read file header
    let mut file_header = FileHeader::default();
    check!(read_header(src_file, &mut file_header, None));

    // convert file metadata block, if present
    let mut block_header = BlockHeader::default();
    check!(read_next_block_header(
        src_file,
        &file_header,
        &mut block_header,
        checksum_buffer_size
    ));
    if block_header.r#type != FILE_METADATA && block_header.r#type != PRINTER_METADATA {
        return EResult::InvalidSequenceOfBlocks;
    }
    if block_header.r#type == FILE_METADATA {
        let mut file_metadata_block = MetadataBlock::default();
        check!(file_metadata_block.read_data(src_file, &file_header, &block_header));
        let find = |key: &[u8]| {
            file_metadata_block
                .raw_data
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.as_slice())
        };
        let mut producer_str = find(b"Producer").unwrap_or(b"Unknown").to_vec();
        if let Some(produced_on) = find(b"Produced on") {
            producer_str.extend_from_slice(b" on ");
            producer_str.extend_from_slice(produced_on);
        }
        if let Some(prepared) = find(b"Prepared by") {
            producer_str.extend_from_slice(b"\n; prepared by ");
            producer_str.extend_from_slice(prepared);
        }
        dst.extend_from_slice(b"; generated by ");
        dst.extend_from_slice(&producer_str);
        dst.extend_from_slice(b"\n\n\n");
        check!(read_next_block_header(
            src_file,
            &file_header,
            &mut block_header,
            checksum_buffer_size
        ));
        if block_header.r#type != PRINTER_METADATA {
            return EResult::InvalidSequenceOfBlocks;
        }
    }

    // convert printer metadata block
    let mut printer_metadata_block = MetadataBlock::default();
    check!(printer_metadata_block.read_data(src_file, &file_header, &block_header));
    write_metadata(dst, &printer_metadata_block.raw_data);

    // convert thumbnail blocks, if present
    let mut restore_position = src_file.tell();
    check!(read_next_block_header(
        src_file,
        &file_header,
        &mut block_header,
        checksum_buffer_size
    ));
    while block_header.r#type == THUMBNAIL {
        let mut thumbnail_block = ThumbnailBlock::default();
        check!(thumbnail_block.read_data(src_file, &file_header, &block_header));
        const MAX_ROW_LENGTH: usize = 78;
        let encoded = base64_encode(&thumbnail_block.data);
        let format: &[u8] = match thumbnail_block.params.format {
            1 => b"thumbnail_JPG",
            2 => b"thumbnail_QOI",
            _ => b"thumbnail",
        };
        dst.extend_from_slice(b"\n;\n; ");
        dst.extend_from_slice(format);
        dst.extend_from_slice(
            format!(
                " begin {}x{} {}\n",
                thumbnail_block.params.width,
                thumbnail_block.params.height,
                encoded.len()
            )
            .as_bytes(),
        );
        for row in encoded.chunks(MAX_ROW_LENGTH) {
            dst.extend_from_slice(b"; ");
            dst.extend_from_slice(row);
            dst.push(b'\n');
        }
        dst.extend_from_slice(b"; ");
        dst.extend_from_slice(format);
        dst.extend_from_slice(b" end\n;\n");
        restore_position = src_file.tell();
        check!(read_next_block_header(
            src_file,
            &file_header,
            &mut block_header,
            checksum_buffer_size
        ));
    }

    // convert gcode blocks
    dst.push(b'\n');
    check!(skip_block(src_file, &file_header, &block_header));
    if gcode {
        check!(read_next_block_header_of_type(
            src_file,
            &file_header,
            &mut block_header,
            GCODE,
            checksum_buffer_size
        ));
        while block_header.r#type == GCODE {
            let mut block = GCodeBlock::default();
            check!(block.read_data(src_file, &file_header, &block_header));
            let out_str = remove_empty_lines(&block.raw_data);
            dst.extend_from_slice(&out_str);
            if src_file.tell() == file_size {
                break;
            }
            check!(read_next_block_header(
                src_file,
                &file_header,
                &mut block_header,
                checksum_buffer_size
            ));
        }
    }

    // convert print metadata block
    src_file.seek(restore_position);
    check!(read_next_block_header(
        src_file,
        &file_header,
        &mut block_header,
        checksum_buffer_size
    ));
    if block_header.r#type != PRINT_METADATA {
        return EResult::InvalidSequenceOfBlocks;
    }
    let mut print_metadata_block = MetadataBlock::default();
    check!(print_metadata_block.read_data(src_file, &file_header, &block_header));
    dst.push(b'\n');
    write_metadata(dst, &print_metadata_block.raw_data);

    // convert slicer metadata blocks
    let mut slicer_legacy_metadata_block: Option<MetadataBlock> = None;
    let mut slicer_metadata_block: Option<MetadataBlock> = None;
    for i in 0..2 {
        check!(read_next_block_header(
            src_file,
            &file_header,
            &mut block_header,
            checksum_buffer_size
        ));
        if block_header.r#type != SLICER_METADATA && i == 0 {
            return EResult::InvalidSequenceOfBlocks;
        }
        match peek_slicer_metadata_block(src_file, &block_header) {
            EPeekSlicerMetadataResult::ReadError => return EResult::ReadError,
            EPeekSlicerMetadataResult::Slicer3MetadataFound => {
                let mut block = MetadataBlock::default();
                let res = block.read_data(src_file, &file_header, &block_header);
                slicer_metadata_block = Some(block);
                check!(res);
            }
            EPeekSlicerMetadataResult::SlicerMetadataFound => {
                let mut block = MetadataBlock::default();
                let res = block.read_data(src_file, &file_header, &block_header);
                slicer_legacy_metadata_block = Some(block);
                check!(res);
            }
            EPeekSlicerMetadataResult::OtherBlockFound => {}
        }
    }
    if let Some(block) = &slicer_metadata_block {
        dst.extend_from_slice(b"\n; prusaslicer_json_config = begin\n");
        dst.extend_from_slice(b"; ");
        dst.extend_from_slice(block.json());
        dst.push(b'\n');
        dst.extend_from_slice(b"; prusaslicer_json_config = end\n");
    }
    if let Some(block) = &slicer_legacy_metadata_block {
        dst.extend_from_slice(b"\n; prusaslicer_config = begin\n");
        write_metadata(dst, &block.raw_data);
        dst.extend_from_slice(b"; prusaslicer_config = end\n\n");
    }
    EResult::Success
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trim_and_uncomment_as_convert_cpp() {
        assert_eq!(trim(b""), b"");
        assert_eq!(trim(b" "), b"");
        assert_eq!(trim(b"\t \t"), b"");
        assert_eq!(trim(b" a b\t"), b"a b");
        assert_eq!(uncomment(b";  x "), b"x");
        assert_eq!(uncomment(b";"), b"");
        assert_eq!(uncomment(b" ;x"), b" ;x");
    }

    #[test]
    fn base64_as_boost_beast() {
        assert_eq!(base64_encode(b""), b"");
        assert_eq!(base64_encode(b"f"), b"Zg==");
        assert_eq!(base64_encode(b"fo"), b"Zm8=");
        assert_eq!(base64_encode(b"foo"), b"Zm9v");
        assert_eq!(base64_encode(&[0xff, 0xfe, 0xfd, 0xfc]), b"//79/A==");
    }

    #[test]
    fn empty_and_comment_only_lines_go() {
        assert_eq!(
            remove_empty_lines(b"G1\n\n ; \n;x\n  \nM2"),
            b"G1\n;x\nM2\n"
        );
    }
}
