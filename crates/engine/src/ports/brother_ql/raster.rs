//! `brother_ql/raster.py` (brother_ql 0dee94b): `BrotherQLRaster`, the raster instructions, and
//! `brother_ql/exceptions.py`.
//!
//! brother_ql: Copyright (c) Philipp Klaus, GPL-3.0-or-later (`reference/brother_ql/LICENSE`).
//!
//! Not ported: `logger.warning` / `logger.debug` (Python logging, nothing the printer sees; kept
//! as comments) and `packbits.encode` (`raster.py:245`, the `packbits` package is not in
//! `reference/`): with compression on, `add_raster_data` returns an error instead.

use super::models::{self, Model};
use crate::ports::labelle::pillow::Image;

/// `exceptions.py:2-12`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrotherQLError {
    UnsupportedCmd(String),
    UnknownModel,
    RasterError(String),
    /// Ours: what Python would raise outside brother_ql's own exceptions (an `AttributeError`,
    /// or the unported `packbits`).
    Other(String),
}

/// `class BrotherQLRaster` (`raster.py:30`).
pub struct BrotherQLRaster {
    pub model: String,
    pub model_obj: Model,
    pub data: Vec<u8>,
    // `_mtype`, `_mwidth`, `_mlength` are not set in `__init__`: None stands for "never set".
    mtype: Option<u8>,
    mwidth: Option<u8>,
    mlength: Option<u8>,
    pquality: bool,
    pub page_number: u32,
    pub cut_at_end: bool,
    pub dpi_600: bool,
    pub two_color_printing: bool,
    compression: bool,
    pub exception_on_warning: bool,
    pub num_invalidate_bytes: usize,
}

impl BrotherQLRaster {
    /// `__init__(self, model='QL-500')` (`raster.py:47-66`).
    pub fn new(model: &str) -> Result<Self, BrotherQLError> {
        let model_obj =
            models::get_model_by_identifier(model).map_err(|_| BrotherQLError::UnknownModel)?;
        Ok(BrotherQLRaster {
            model: model.to_owned(),
            num_invalidate_bytes: model_obj.num_invalidate_bytes,
            model_obj,
            data: Vec::new(),
            mtype: None,
            mwidth: None,
            mlength: None,
            pquality: true,
            page_number: 0,
            cut_at_end: true,
            dpi_600: false,
            two_color_printing: false,
            compression: false,
            exception_on_warning: false,
        })
    }

    /// `_warn` with `kind=BrotherQLUnsupportedCmd` (`_unsupported`, `raster.py:68-90`).
    fn unsupported(&self, problem: &str) -> Result<(), BrotherQLError> {
        if self.exception_on_warning {
            return Err(BrotherQLError::UnsupportedCmd(problem.to_owned()));
        }
        // logger.warning(problem)
        Ok(())
    }

    /// `two_color_support` (`raster.py:93`).
    pub fn two_color_support(&self) -> bool {
        self.model_obj.two_color
    }

    /// `raster.py:96`.
    pub fn add_initialize(&mut self) {
        self.page_number = 0;
        self.data.extend_from_slice(b"\x1B\x40"); // ESC @
    }

    /// `raster.py:100`.
    pub fn add_status_information(&mut self) {
        self.data.extend_from_slice(b"\x1B\x69\x53"); // ESC i S
    }

    /// `raster.py:104`.
    pub fn add_switch_mode(&mut self) -> Result<(), BrotherQLError> {
        if !self.model_obj.mode_setting {
            return self.unsupported("Trying to switch the operating mode on a printer that doesn't support the command.");
        }
        self.data.extend_from_slice(b"\x1B\x69\x61\x01"); // ESC i a
        Ok(())
    }

    /// `raster.py:115`.
    pub fn add_invalidate(&mut self) {
        self.data
            .extend(std::iter::repeat_n(0u8, self.num_invalidate_bytes));
    }

    /// The setters of `raster.py:131-145`: `bytes([value & 0xFF])`, `bool(value)`.
    pub fn set_mtype(&mut self, value: i64) {
        self.mtype = Some((value & 0xFF) as u8);
    }
    pub fn set_mwidth(&mut self, value: i64) {
        self.mwidth = Some((value & 0xFF) as u8);
    }
    pub fn set_mlength(&mut self, value: i64) {
        self.mlength = Some((value & 0xFF) as u8);
    }
    pub fn set_pquality(&mut self, value: bool) {
        self.pquality = value;
    }

    /// `raster.py:147-159`.
    pub fn add_media_and_quality(&mut self, rnumber: u32) -> Result<(), BrotherQLError> {
        self.data.extend_from_slice(b"\x1B\x69\x7A"); // ESC i z
        // Python reads `self._mtype` before it can be set: an AttributeError, after ESC i z.
        let attr = |v: Option<u8>, name: &str| {
            v.ok_or_else(|| {
                BrotherQLError::Other(format!(
                    "'BrotherQLRaster' object has no attribute '{name}'"
                ))
            })
        };
        let mtype = attr(self.mtype, "_mtype")?;
        let mwidth = attr(self.mwidth, "_mwidth")?;
        let mlength = attr(self.mlength, "_mlength")?;
        let mut valid_flags: u8 = 0x80;
        // `is not None` is always true once set (the setters store bytes).
        valid_flags |= 1 << 1;
        valid_flags |= 1 << 2;
        valid_flags |= 1 << 3;
        valid_flags |= (self.pquality as u8) << 6;
        self.data.push(valid_flags);
        self.data.extend_from_slice(&[mtype, mwidth, mlength]);
        self.data.extend_from_slice(&rnumber.to_le_bytes()); // struct.pack('<L', rnumber)
        self.data.push(if self.page_number == 0 { 0 } else { 1 });
        self.data.push(0x00);
        Ok(())
    }

    /// `raster.py:162`.
    pub fn add_autocut(&mut self, autocut: bool) -> Result<(), BrotherQLError> {
        if !self.model_obj.cutting {
            return self
                .unsupported("Trying to call add_autocut with a printer that doesn't support it");
        }
        self.data.extend_from_slice(b"\x1B\x69\x4D"); // ESC i M
        self.data.push((autocut as u8) << 6);
        Ok(())
    }

    /// `raster.py:169`.
    pub fn add_cut_every(&mut self, n: i64) -> Result<(), BrotherQLError> {
        if !self.model_obj.cutting {
            return self.unsupported(
                "Trying to call add_cut_every with a printer that doesn't support it",
            );
        }
        self.data.extend_from_slice(b"\x1B\x69\x41"); // ESC i A
        self.data.push((n & 0xFF) as u8);
        Ok(())
    }

    /// `raster.py:176`.
    pub fn add_expanded_mode(&mut self) -> Result<(), BrotherQLError> {
        if !self.model_obj.expanded_mode {
            return self.unsupported("Trying to set expanded mode (dpi/cutting at end) on a printer that doesn't support it");
        }
        if self.two_color_printing && !self.two_color_support() {
            return self.unsupported("Trying to set two_color_printing in expanded mode on a printer that doesn't support it.");
        }
        self.data.extend_from_slice(b"\x1B\x69\x4B"); // ESC i K
        let mut flags: u8 = 0x00;
        flags |= (self.cut_at_end as u8) << 3;
        flags |= (self.dpi_600 as u8) << 6;
        flags |= self.two_color_printing as u8;
        self.data.push(flags);
        Ok(())
    }

    /// `add_margins(self, dots=0x23)` (`raster.py:190`).
    pub fn add_margins(&mut self, dots: u16) {
        self.data.extend_from_slice(b"\x1B\x69\x64"); // ESC i d
        self.data.extend_from_slice(&dots.to_le_bytes()); // struct.pack('<H', dots)
    }

    /// `raster.py:194`.
    pub fn add_compression(&mut self, compression: bool) -> Result<(), BrotherQLError> {
        if !self.model_obj.compression {
            return self
                .unsupported("Trying to set compression on a printer that doesn't support it");
        }
        self.compression = compression;
        self.data.push(0x4D); // M
        self.data.push((compression as u8) << 1);
        Ok(())
    }

    /// `raster.py:210`.
    pub fn get_pixel_width(&self) -> usize {
        self.model_obj.number_bytes_per_row * 8
    }

    /// `raster.py:213-258`.
    pub fn add_raster_data(
        &mut self,
        image: &Image,
        second_image: Option<&Image>,
    ) -> Result<(), BrotherQLError> {
        // logger.debug("raster_image_size: {0}x{1}".format(*image.size))
        if image.width != self.get_pixel_width() {
            return Err(BrotherQLError::RasterError(format!(
                "Wrong pixel width: {}, expected {}",
                image.width,
                self.get_pixel_width()
            )));
        }
        let mut images = vec![image];
        if let Some(second) = second_image {
            if (image.width, image.height) != (second.width, second.height) {
                return Err(BrotherQLError::RasterError(format!(
                    "First and second image don't have the same dimensions: ({}, {}) vs ({}, {}).",
                    image.width, image.height, second.width, second.height
                )));
            }
            images.push(second);
        }
        let mut frames = Vec::new();
        for image in &images {
            let image = image.flip_left_right();
            let image = image.convert_one().map_err(BrotherQLError::Other)?;
            frames.push(image.tobytes_one().map_err(BrotherQLError::Other)?);
        }
        let frame_len = frames[0].len();
        let row_len = images[0].width / 8;
        let mut start = 0;
        let mut file_str = Vec::new();
        while start + row_len <= frame_len {
            for (i, frame) in frames.iter().enumerate() {
                let row = &frame[start..start + row_len];
                if self.compression {
                    return Err(BrotherQLError::Other(
                        "packbits.encode: not ported".to_owned(),
                    ));
                }
                let translen = row.len(); // number of bytes to be transmitted
                if self.model.starts_with("PT") {
                    file_str.push(0x47);
                    file_str.extend_from_slice(&[(translen % 256) as u8, (translen / 256) as u8]);
                } else {
                    if second_image.is_some() {
                        file_str.extend_from_slice(if i == 0 { b"\x77\x01" } else { b"\x77\x02" });
                    } else {
                        file_str.extend_from_slice(b"\x67\x00");
                    }
                    // bytes([translen]): Python raises a ValueError past 255.
                    let byte = u8::try_from(translen).map_err(|_| {
                        BrotherQLError::Other("bytes must be in range(0, 256)".to_owned())
                    })?;
                    file_str.push(byte);
                }
                file_str.extend_from_slice(row);
            }
            start += row_len;
        }
        self.data.extend_from_slice(&file_str);
        Ok(())
    }

    /// `add_print(self, last_page=True)` (`raster.py:260`).
    pub fn add_print(&mut self, last_page: bool) {
        if last_page {
            self.data.push(0x1A); // 0x1A = ^Z = SUB; here: EOF = End of File
        } else {
            self.data.push(0x0C); // 0x0C = FF  = Form Feed
        }
    }
}
