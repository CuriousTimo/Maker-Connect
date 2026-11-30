//! Port of libbgcode `src/LibBGCode/core/core.hpp`, `core_impl.hpp` and `core.cpp` (d7353765,
//! AGPL-3.0, Prusa Research): the read side. The writing functions are not ported (no caller).
//!
//! `FILE*` is [`File`], a byte slice with a position: `fread` that comes up short is a read
//! error (`read_from_file`, core.cpp:14-20), `fseek` past the end succeeds and the next read
//! fails, as stdio does. `feof` is not kept: it is only asked right after a read that got all
//! its bytes or right after an `fseek`, where stdio has it cleared.

/// `enum class EResult` (core.hpp:17-50).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EResult {
    Success,
    ReadError,
    WriteError,
    InvalidMagicNumber,
    InvalidVersionNumber,
    InvalidChecksumType,
    InvalidBlockType,
    InvalidCompressionType,
    InvalidMetadataEncodingType,
    InvalidGCodeEncodingType,
    DataCompressionError,
    DataUncompressionError,
    MetadataEncodingError,
    MetadataDecodingError,
    GCodeEncodingError,
    GCodeDecodingError,
    BlockNotFound,
    InvalidChecksum,
    InvalidThumbnailFormat,
    InvalidThumbnailWidth,
    InvalidThumbnailHeight,
    InvalidThumbnailDataSize,
    InvalidBinaryGCodeFile,
    InvalidAsciiGCodeFile,
    InvalidSequenceOfBlocks,
    InvalidBuffer,
    AlreadyBinarized,
    MissingPrinterMetadata,
    MissingPrintMetadata,
    MissingSlicerMetadata,
    BlockTooLarge,
}

/// `translate_result` (core.cpp:221-259).
pub fn translate_result(result: EResult) -> &'static str {
    use EResult::*;
    match result {
        Success => "Success",
        ReadError => "Read error",
        WriteError => "Write error",
        InvalidMagicNumber => "Invalid magic number",
        InvalidVersionNumber => "Invalid version number",
        InvalidChecksumType => "Invalid checksum type",
        InvalidBlockType => "Invalid block type",
        InvalidCompressionType => "Invalid compression type",
        InvalidMetadataEncodingType => "Invalid metadata encoding type",
        InvalidGCodeEncodingType => "Invalid gcode encoding type",
        DataCompressionError => "Data compression error",
        DataUncompressionError => "Data uncompression error",
        MetadataEncodingError => "Metadata encoding error",
        MetadataDecodingError => "Metadata decoding error",
        GCodeEncodingError => "GCode encoding error",
        GCodeDecodingError => "GCode decoding error",
        BlockNotFound => "Block not found",
        InvalidChecksum => "Invalid checksum",
        InvalidThumbnailFormat => "Invalid thumbnail format",
        InvalidThumbnailWidth => "Invalid thumbnail width",
        InvalidThumbnailHeight => "Invalid thumbnail height",
        InvalidThumbnailDataSize => "Invalid thumbnail data size",
        InvalidBinaryGCodeFile => "Invalid binary GCode file",
        InvalidAsciiGCodeFile => "Invalid ascii GCode file",
        InvalidSequenceOfBlocks => "Invalid sequence of blocks",
        InvalidBuffer => "Invalid buffer",
        AlreadyBinarized => "Already binarized",
        MissingPrinterMetadata => "Missing printer metadata",
        MissingPrintMetadata => "Missing print metadata",
        MissingSlicerMetadata => "Missing slicer metadata",
        BlockTooLarge => "Block data size exceeds the configured maximum",
    }
}

impl std::fmt::Display for EResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(translate_result(*self))
    }
}

/// `enum class EChecksumType` (core.hpp:52-56).
pub const CHECKSUM_NONE: u16 = 0;
pub const CHECKSUM_CRC32: u16 = 1;

/// `enum class EBlockType` (core.hpp:58-66).
pub const FILE_METADATA: u16 = 0;
pub const GCODE: u16 = 1;
pub const SLICER_METADATA: u16 = 2;
pub const PRINTER_METADATA: u16 = 3;
pub const PRINT_METADATA: u16 = 4;
pub const THUMBNAIL: u16 = 5;

/// `enum class ECompressionType` (core.hpp:68-74).
pub const COMPRESSION_NONE: u16 = 0;
pub const DEFLATE: u16 = 1;
pub const HEATSHRINK_11_4: u16 = 2;
pub const HEATSHRINK_12_4: u16 = 3;

/// `MAGIC` (core_impl.hpp:17).
const MAGIC: [u8; 4] = *b"GCDE";
/// `MAGICi32` (core_impl.hpp:171).
const MAGIC_I32: u32 = u32::from_le_bytes(MAGIC);

/// `checksum_types_count`, `block_types_count`, `compression_types_count` (core_impl.hpp:173-175).
const fn checksum_types_count() -> u16 {
    CHECKSUM_CRC32 + 1
}
const fn block_types_count() -> u16 {
    THUMBNAIL + 1
}
const fn compression_types_count() -> u16 {
    HEATSHRINK_12_4 + 1
}

/// `MAX_CHECKSUM_SIZE` (core_impl.hpp:15).
const MAX_CHECKSUM_SIZE: usize = 4;

/// A `FILE*` opened `"rb"` on bytes in memory.
pub struct File<'a> {
    data: &'a [u8],
    pos: u64,
}

impl<'a> File<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        File { data, pos: 0 }
    }
    /// `ftell`.
    pub fn tell(&self) -> u64 {
        self.pos
    }
    /// `fseek(SEEK_SET)`: past the end too.
    pub fn seek(&mut self, pos: u64) {
        self.pos = pos;
    }
    /// `rewind`.
    pub fn rewind(&mut self) {
        self.pos = 0;
    }
    /// `fseek(0, SEEK_END)` then `ftell`.
    pub fn size(&self) -> u64 {
        self.data.len() as u64
    }
    /// `read_from_file`: `fread`, true only when it got all `n` bytes.
    pub fn read(&mut self, n: usize) -> Option<&'a [u8]> {
        let start = (self.pos as usize).min(self.data.len());
        let end = start.saturating_add(n).min(self.data.len());
        self.pos = self.pos.max(start as u64) + (end - start) as u64;
        (end - start == n).then(|| &self.data[start..end])
    }
    pub fn read_u16(&mut self) -> Option<u16> {
        self.read(2).map(|b| u16::from_le_bytes([b[0], b[1]]))
    }
    pub fn read_u32(&mut self) -> Option<u32> {
        self.read(4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
}

/// `crc32_sw` (core_impl.hpp:78-97).
fn crc32_sw(data: &[u8], crc: u32) -> u32 {
    const UI32_MAX: u32 = 0xFFFF_FFFF;
    const CRC_MAGIC: u32 = 0xEDB8_8320;
    let mut value = crc ^ UI32_MAX;
    for &byte in data {
        value ^= byte as u32;
        for _ in 0..8 {
            if value & 1 != 0 {
                value = (value >> 1) ^ CRC_MAGIC;
            } else {
                value >>= 1;
            }
        }
    }
    value ^ UI32_MAX
}

/// `class Checksum` (core_impl.hpp:105-136; core.cpp:64-96, core_impl.hpp:148-169).
pub struct Checksum {
    m_type: u16,
    m_size: usize,
    m_checksum: [u8; MAX_CHECKSUM_SIZE],
}

impl Checksum {
    pub fn new(checksum_type: u16) -> Self {
        Checksum {
            m_type: checksum_type,
            m_size: checksum_size(checksum_type),
            m_checksum: [0; MAX_CHECKSUM_SIZE],
        }
    }
    pub fn append(&mut self, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        if self.m_type == CHECKSUM_CRC32 {
            let old_crc = u32::from_le_bytes(self.m_checksum);
            let new_crc = crc32_sw(data, old_crc);
            self.m_checksum = new_crc.to_le_bytes();
        }
    }
    pub fn matches(&self, other: &Checksum) -> bool {
        self.m_checksum == other.m_checksum
    }
    pub fn read(&mut self, file: &mut File) -> EResult {
        if self.m_type != CHECKSUM_NONE {
            match file.read(self.m_size) {
                Some(b) => self.m_checksum[..self.m_size].copy_from_slice(b),
                None => return EResult::ReadError,
            }
        }
        EResult::Success
    }
}

/// `update_checksum(Checksum&, const BlockHeader&)` (core_impl.hpp:139-146).
fn update_checksum(checksum: &mut Checksum, block_header: &BlockHeader) {
    checksum.append(&block_header.r#type.to_le_bytes());
    checksum.append(&block_header.compression.to_le_bytes());
    checksum.append(&block_header.uncompressed_size.to_le_bytes());
    if block_header.compression != COMPRESSION_NONE {
        checksum.append(&block_header.compressed_size.to_le_bytes());
    }
}

/// `struct FileHeader` (core.hpp:84-95; core.cpp:98-143).
#[derive(Default)]
pub struct FileHeader {
    pub magic: u32,
    pub version: u32,
    pub checksum_type: u16,
}

impl FileHeader {
    pub fn read(&mut self, file: &mut File, max_version: Option<u32>) -> EResult {
        let Some(magic) = file.read_u32() else {
            return EResult::ReadError;
        };
        self.magic = magic;
        if self.magic != MAGIC_I32 {
            return EResult::InvalidMagicNumber;
        }
        let Some(version) = file.read_u32() else {
            return EResult::ReadError;
        };
        self.version = version;
        if max_version.is_some_and(|max| self.version > max) {
            return EResult::InvalidVersionNumber;
        }
        let Some(checksum_type) = file.read_u16() else {
            return EResult::ReadError;
        };
        self.checksum_type = checksum_type;
        if self.checksum_type >= checksum_types_count() {
            return EResult::InvalidChecksumType;
        }
        EResult::Success
    }
}

/// `struct BlockHeader` (core.hpp:97-121; core.cpp:145-199). One is used again for block after
/// block, as in `from_binary_to_ascii`: `compressed_size` keeps its last value over a block
/// without compression.
#[derive(Default, Clone)]
pub struct BlockHeader {
    pub r#type: u16,
    pub compression: u16,
    pub uncompressed_size: u32,
    pub compressed_size: u32,
    m_position: u64,
}

impl BlockHeader {
    pub fn get_position(&self) -> u64 {
        self.m_position
    }
    pub fn read(&mut self, file: &mut File) -> EResult {
        self.m_position = file.tell();
        let Some(t) = file.read_u16() else {
            return EResult::ReadError;
        };
        self.r#type = t;
        if self.r#type >= block_types_count() {
            return EResult::InvalidBlockType;
        }
        let Some(c) = file.read_u16() else {
            return EResult::ReadError;
        };
        self.compression = c;
        if self.compression >= compression_types_count() {
            return EResult::InvalidCompressionType;
        }
        let Some(u) = file.read_u32() else {
            return EResult::ReadError;
        };
        self.uncompressed_size = u;
        if self.compression != COMPRESSION_NONE {
            let Some(c) = file.read_u32() else {
                return EResult::ReadError;
            };
            self.compressed_size = c;
        }
        EResult::Success
    }
    pub fn get_size(&self) -> u64 {
        2 + 2
            + 4
            + if self.compression == COMPRESSION_NONE {
                0
            } else {
                4
            }
    }
}

/// `struct ThumbnailParams` (core.hpp:123-131; core.cpp:211-219).
#[derive(Default)]
pub struct ThumbnailParams {
    pub format: u16,
    pub width: u16,
    pub height: u16,
}

impl ThumbnailParams {
    pub fn read(&mut self, file: &mut File) -> EResult {
        for field in [&mut self.format, &mut self.width, &mut self.height] {
            match file.read_u16() {
                Some(v) => *field = v,
                None => return EResult::ReadError,
            }
        }
        EResult::Success
    }
}

/// `verify_block_checksum` (core.cpp:22-62). `buffer_size` stands for the buffer: 0 is none.
pub fn verify_block_checksum(
    file: &mut File,
    file_header: &FileHeader,
    block_header: &BlockHeader,
    buffer_size: usize,
) -> EResult {
    if buffer_size == 0 {
        return EResult::InvalidBuffer;
    }
    if file_header.checksum_type == CHECKSUM_NONE {
        return EResult::Success;
    }
    file.seek(block_header.get_position() + block_header.get_size());
    let mut curr_cs = Checksum::new(file_header.checksum_type);
    update_checksum(&mut curr_cs, block_header);
    let mut remaining_payload_size = block_payload_size(block_header);
    while remaining_payload_size > 0 {
        let size_to_read = remaining_payload_size.min(buffer_size);
        let Some(buffer) = file.read(size_to_read) else {
            return EResult::ReadError;
        };
        curr_cs.append(buffer);
        remaining_payload_size -= size_to_read;
    }
    let mut read_cs = Checksum::new(file_header.checksum_type);
    let res = read_cs.read(file);
    if res != EResult::Success {
        return res;
    }
    if !curr_cs.matches(&read_cs) {
        return EResult::InvalidChecksum;
    }
    EResult::Success
}

/// `is_valid_binary_gcode` (core.cpp:261-422).
pub fn is_valid_binary_gcode(
    file: &mut File,
    check_contents: bool,
    cs_buffer_size: usize,
) -> EResult {
    let curr_pos = file.tell();
    file.rewind();
    // A file shorter than the magic: the reference compares bytes it did not read (`magic`
    // is not initialised); taken here as not the magic.
    if file.read(4) != Some(&MAGIC[..]) {
        file.seek(curr_pos);
        return EResult::InvalidMagicNumber;
    }
    if check_contents {
        let file_size = file.size();
        file.rewind();
        let restore = |file: &mut File, res: EResult| {
            file.seek(curr_pos);
            res
        };
        let mut file_header = FileHeader::default();
        let res = read_header(file, &mut file_header, None);
        if res != EResult::Success {
            return restore(file, res);
        }
        let mut block_header = BlockHeader::default();
        let res = read_next_block_header(file, &file_header, &mut block_header, cs_buffer_size);
        if res != EResult::Success {
            return restore(file, res);
        }
        if block_header.r#type != FILE_METADATA && block_header.r#type != PRINTER_METADATA {
            return restore(file, EResult::InvalidBlockType);
        }
        if block_header.r#type == FILE_METADATA {
            let res = skip_block(file, &file_header, &block_header);
            if res != EResult::Success {
                return restore(file, res);
            }
            let res = read_next_block_header(file, &file_header, &mut block_header, cs_buffer_size);
            if res != EResult::Success {
                return restore(file, res);
            }
        }
        if block_header.r#type != PRINTER_METADATA {
            return restore(file, EResult::InvalidBlockType);
        }
        let res = skip_block(file, &file_header, &block_header);
        if res != EResult::Success {
            return restore(file, res);
        }
        let res = read_next_block_header(file, &file_header, &mut block_header, cs_buffer_size);
        if res != EResult::Success {
            return restore(file, res);
        }
        while block_header.r#type == THUMBNAIL {
            let res = skip_block(file, &file_header, &block_header);
            if res != EResult::Success {
                return restore(file, res);
            }
            let res = read_next_block_header(file, &file_header, &mut block_header, cs_buffer_size);
            if res != EResult::Success {
                return restore(file, res);
            }
        }
        if block_header.r#type != PRINT_METADATA {
            return restore(file, EResult::InvalidBlockType);
        }
        for i in 0..2 {
            let res = skip_block(file, &file_header, &block_header);
            if res != EResult::Success {
                return restore(file, res);
            }
            let res = read_next_block_header(file, &file_header, &mut block_header, cs_buffer_size);
            if res != EResult::Success {
                return restore(file, res);
            }
            if block_header.r#type != SLICER_METADATA && i == 0 {
                return restore(file, EResult::InvalidBlockType);
            }
        }
        // `do { ... } while (!feof(&file));`: never at end of file here (see the top).
        loop {
            let res = skip_block(file, &file_header, &block_header);
            if res != EResult::Success {
                return restore(file, res);
            }
            if file.tell() == file_size {
                break;
            }
            let res = read_next_block_header(file, &file_header, &mut block_header, cs_buffer_size);
            if res != EResult::Success {
                return restore(file, res);
            }
            if block_header.r#type != GCODE {
                return restore(file, EResult::InvalidBlockType);
            }
        }
    }
    file.seek(curr_pos);
    EResult::Success
}

/// `read_header` (core.cpp:424-428).
pub fn read_header(file: &mut File, header: &mut FileHeader, max_version: Option<u32>) -> EResult {
    file.rewind();
    header.read(file, max_version)
}

/// `read_next_block_header` (core.cpp:430-442).
pub fn read_next_block_header(
    file: &mut File,
    file_header: &FileHeader,
    block_header: &mut BlockHeader,
    cs_buffer_size: usize,
) -> EResult {
    let mut res = block_header.read(file);
    if res == EResult::Success && cs_buffer_size > 0 {
        res = verify_block_checksum(file, file_header, block_header, cs_buffer_size);
        file.seek(block_header.get_position() + block_header.get_size());
    }
    res
}

/// `read_next_block_header` with a block type (core.cpp:444-481).
pub fn read_next_block_header_of_type(
    file: &mut File,
    file_header: &FileHeader,
    block_header: &mut BlockHeader,
    r#type: u16,
    cs_buffer_size: usize,
) -> EResult {
    loop {
        let res = read_next_block_header(file, file_header, block_header, 0);
        if res != EResult::Success {
            return res;
        }
        // `else if (feof(&file))`: never after a read that got all its bytes (see the top).
        if block_header.r#type == r#type {
            if cs_buffer_size > 0 {
                let res = verify_block_checksum(file, file_header, block_header, cs_buffer_size);
                file.seek(block_header.get_position() + block_header.get_size());
                return res;
            }
            return EResult::Success;
        }
        let res = skip_block(file, file_header, block_header);
        if res != EResult::Success {
            return res;
        }
    }
}

/// `block_parameters_size` (core.cpp:483-495).
pub fn block_parameters_size(r#type: u16) -> usize {
    match r#type {
        FILE_METADATA | GCODE | SLICER_METADATA | PRINTER_METADATA | PRINT_METADATA => 2,
        THUMBNAIL => 6,
        _ => 0,
    }
}

/// `skip_block` (core.cpp:503-507): `ferror` is never set on bytes in memory.
pub fn skip_block(
    file: &mut File,
    file_header: &FileHeader,
    block_header: &BlockHeader,
) -> EResult {
    file.seek(
        block_header.get_position()
            + block_header.get_size()
            + block_content_size(file_header, block_header) as u64,
    );
    EResult::Success
}

/// `block_payload_size` (core.cpp:509-515).
pub fn block_payload_size(block_header: &BlockHeader) -> usize {
    block_parameters_size(block_header.r#type)
        + if block_header.compression == COMPRESSION_NONE {
            block_header.uncompressed_size
        } else {
            block_header.compressed_size
        } as usize
}

/// `checksum_size` (core.cpp:517-525).
pub fn checksum_size(r#type: u16) -> usize {
    match r#type {
        CHECKSUM_CRC32 => 4,
        _ => 0,
    }
}

/// `block_content_size` (core.cpp:527-530).
pub fn block_content_size(file_header: &FileHeader, block_header: &BlockHeader) -> usize {
    block_payload_size(block_header) + checksum_size(file_header.checksum_type)
}
