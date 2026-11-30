//! Port of heatshrink 0.4.1's decoder (`heatshrink_decoder.c`, `heatshrink_decoder.h`,
//! `heatshrink_common.h`), the library libbgcode d7353765 builds against
//! (`deps/heatshrink/heatshrink.cmake`: `atomicobject/heatshrink` `v0.4.1.zip`, SHA-256
//! `2e2db236…84fe`), as its `heatshrink_dynalloc` target (`HEATSHRINK_DYNAMIC_ALLOC=1`).
//!
//! Copyright (c) 2013-2015, Scott Vokes <scott.vokes@atomicobject.com>
//! All rights reserved.
//!
//! Permission to use, copy, modify, and/or distribute this software for any
//! purpose with or without fee is hereby granted, provided that the above
//! copyright notice and this permission notice appear in all copies.
//!
//! THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
//! WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
//! MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
//! ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
//! WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN
//! ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF
//! OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
//!
//! The NULL checks are not ported: a slice is never NULL.

/// `HSD_sink_res`, `HSD_poll_res`, `HSD_finish_res` (heatshrink_decoder.h).
pub const HSDR_SINK_OK: i8 = 0;
pub const HSDR_SINK_FULL: i8 = 1;
pub const HSDR_POLL_EMPTY: i8 = 0;
pub const HSDR_POLL_MORE: i8 = 1;
pub const HSDR_POLL_ERROR_UNKNOWN: i8 = -2;
pub const HSDR_FINISH_DONE: i8 = 0;
pub const HSDR_FINISH_MORE: i8 = 1;

/// heatshrink_common.h.
const HEATSHRINK_MIN_WINDOW_BITS: u8 = 4;
const HEATSHRINK_MAX_WINDOW_BITS: u8 = 15;
const HEATSHRINK_MIN_LOOKAHEAD_BITS: u8 = 3;

/// `HSD_state`.
const HSDS_TAG_BIT: u8 = 0;
const HSDS_YIELD_LITERAL: u8 = 1;
const HSDS_BACKREF_INDEX_MSB: u8 = 2;
const HSDS_BACKREF_INDEX_LSB: u8 = 3;
const HSDS_BACKREF_COUNT_MSB: u8 = 4;
const HSDS_BACKREF_COUNT_LSB: u8 = 5;
const HSDS_YIELD_BACKREF: u8 = 6;

/// `NO_BITS`.
const NO_BITS: u16 = u16::MAX;

/// `heatshrink_decoder`, dynamically allocated: `buffers` is the input buffer, then the window.
pub struct HeatshrinkDecoder {
    input_size: u16,
    input_index: u16,
    output_count: u16,
    output_index: u16,
    head_index: u16,
    state: u8,
    current_byte: u8,
    bit_index: u8,
    window_sz2: u8,
    lookahead_sz2: u8,
    input_buffer_size: u16,
    buffers: Vec<u8>,
}

/// `output_info`.
struct OutputInfo<'a> {
    buf: &'a mut [u8],
    output_size: &'a mut usize,
}

impl HeatshrinkDecoder {
    /// `heatshrink_decoder_alloc`.
    pub fn alloc(input_buffer_size: u16, window_sz2: u8, lookahead_sz2: u8) -> Option<Self> {
        if !(HEATSHRINK_MIN_WINDOW_BITS..=HEATSHRINK_MAX_WINDOW_BITS).contains(&window_sz2)
            || input_buffer_size == 0
            || lookahead_sz2 < HEATSHRINK_MIN_LOOKAHEAD_BITS
            || lookahead_sz2 >= window_sz2
        {
            return None;
        }
        let buffers_sz = (1usize << window_sz2) + input_buffer_size as usize;
        let mut hsd = HeatshrinkDecoder {
            input_size: 0,
            input_index: 0,
            output_count: 0,
            output_index: 0,
            head_index: 0,
            state: HSDS_TAG_BIT,
            current_byte: 0,
            bit_index: 0,
            window_sz2,
            lookahead_sz2,
            input_buffer_size,
            buffers: vec![0; buffers_sz],
        };
        hsd.reset();
        Some(hsd)
    }

    /// `heatshrink_decoder_reset`.
    pub fn reset(&mut self) {
        self.buffers.fill(0);
        self.state = HSDS_TAG_BIT;
        self.input_size = 0;
        self.input_index = 0;
        self.bit_index = 0x00;
        self.current_byte = 0x00;
        self.output_count = 0;
        self.output_index = 0;
        self.head_index = 0;
    }

    /// `heatshrink_decoder_sink`.
    pub fn sink(&mut self, in_buf: &[u8], input_size: &mut usize) -> i8 {
        let rem = (self.input_buffer_size - self.input_size) as usize;
        if rem == 0 {
            *input_size = 0;
            return HSDR_SINK_FULL;
        }
        let size = rem.min(in_buf.len());
        let at = self.input_size as usize;
        self.buffers[at..at + size].copy_from_slice(&in_buf[..size]);
        self.input_size += size as u16;
        *input_size = size;
        HSDR_SINK_OK
    }

    /// `heatshrink_decoder_poll`.
    pub fn poll(&mut self, out_buf: &mut [u8], output_size: &mut usize) -> i8 {
        *output_size = 0;
        let out_buf_size = out_buf.len();
        let mut oi = OutputInfo {
            buf: out_buf,
            output_size,
        };
        loop {
            let in_state = self.state;
            self.state = match in_state {
                HSDS_TAG_BIT => self.st_tag_bit(),
                HSDS_YIELD_LITERAL => self.st_yield_literal(&mut oi),
                HSDS_BACKREF_INDEX_MSB => self.st_backref_index_msb(),
                HSDS_BACKREF_INDEX_LSB => self.st_backref_index_lsb(),
                HSDS_BACKREF_COUNT_MSB => self.st_backref_count_msb(),
                HSDS_BACKREF_COUNT_LSB => self.st_backref_count_lsb(),
                HSDS_YIELD_BACKREF => self.st_yield_backref(&mut oi),
                _ => return HSDR_POLL_ERROR_UNKNOWN,
            };
            if self.state == in_state {
                if *oi.output_size == out_buf_size {
                    return HSDR_POLL_MORE;
                }
                return HSDR_POLL_EMPTY;
            }
        }
    }

    fn st_tag_bit(&mut self) -> u8 {
        let bits = self.get_bits(1);
        if bits == NO_BITS {
            HSDS_TAG_BIT
        } else if bits != 0 {
            HSDS_YIELD_LITERAL
        } else if self.window_sz2 > 8 {
            HSDS_BACKREF_INDEX_MSB
        } else {
            self.output_index = 0;
            HSDS_BACKREF_INDEX_LSB
        }
    }

    fn st_yield_literal(&mut self, oi: &mut OutputInfo) -> u8 {
        if *oi.output_size < oi.buf.len() {
            let byte = self.get_bits(8);
            if byte == NO_BITS {
                return HSDS_YIELD_LITERAL;
            }
            let window = self.input_buffer_size as usize;
            let mask: u16 = ((1u32 << self.window_sz2) - 1) as u16;
            let c = (byte & 0xFF) as u8;
            self.buffers[window + (self.head_index & mask) as usize] = c;
            self.head_index = self.head_index.wrapping_add(1);
            push_byte(oi, c);
            HSDS_TAG_BIT
        } else {
            HSDS_YIELD_LITERAL
        }
    }

    fn st_backref_index_msb(&mut self) -> u8 {
        let bit_ct = self.window_sz2;
        let bits = self.get_bits(bit_ct - 8);
        if bits == NO_BITS {
            return HSDS_BACKREF_INDEX_MSB;
        }
        self.output_index = bits << 8;
        HSDS_BACKREF_INDEX_LSB
    }

    fn st_backref_index_lsb(&mut self) -> u8 {
        let bit_ct = self.window_sz2;
        let bits = self.get_bits(bit_ct.min(8));
        if bits == NO_BITS {
            return HSDS_BACKREF_INDEX_LSB;
        }
        self.output_index |= bits;
        self.output_index = self.output_index.wrapping_add(1);
        let br_bit_ct = self.lookahead_sz2;
        self.output_count = 0;
        if br_bit_ct > 8 {
            HSDS_BACKREF_COUNT_MSB
        } else {
            HSDS_BACKREF_COUNT_LSB
        }
    }

    fn st_backref_count_msb(&mut self) -> u8 {
        let br_bit_ct = self.lookahead_sz2;
        let bits = self.get_bits(br_bit_ct - 8);
        if bits == NO_BITS {
            return HSDS_BACKREF_COUNT_MSB;
        }
        self.output_count = bits << 8;
        HSDS_BACKREF_COUNT_LSB
    }

    fn st_backref_count_lsb(&mut self) -> u8 {
        let br_bit_ct = self.lookahead_sz2;
        let bits = self.get_bits(br_bit_ct.min(8));
        if bits == NO_BITS {
            return HSDS_BACKREF_COUNT_LSB;
        }
        self.output_count |= bits;
        self.output_count = self.output_count.wrapping_add(1);
        HSDS_YIELD_BACKREF
    }

    fn st_yield_backref(&mut self, oi: &mut OutputInfo) -> u8 {
        let mut count = oi.buf.len() - *oi.output_size;
        if count > 0 {
            if (self.output_count as usize) < count {
                count = self.output_count as usize;
            }
            let window = self.input_buffer_size as usize;
            let mask: u16 = ((1u32 << self.window_sz2) - 1) as u16;
            let neg_offset = self.output_index;
            for _ in 0..count {
                let c = self.buffers
                    [window + (self.head_index.wrapping_sub(neg_offset) & mask) as usize];
                push_byte(oi, c);
                self.buffers[window + (self.head_index & mask) as usize] = c;
                self.head_index = self.head_index.wrapping_add(1);
            }
            self.output_count -= count as u16;
            if self.output_count == 0 {
                return HSDS_TAG_BIT;
            }
        }
        HSDS_YIELD_BACKREF
    }

    /// `get_bits`.
    fn get_bits(&mut self, count: u8) -> u16 {
        let mut accumulator: u16 = 0;
        if count > 15 {
            return NO_BITS;
        }
        if self.input_size == 0 && (self.bit_index as u32) < (1u32 << (count - 1)) {
            return NO_BITS;
        }
        for _ in 0..count {
            if self.bit_index == 0x00 {
                if self.input_size == 0 {
                    return NO_BITS;
                }
                self.current_byte = self.buffers[self.input_index as usize];
                self.input_index += 1;
                if self.input_index == self.input_size {
                    self.input_index = 0;
                    self.input_size = 0;
                }
                self.bit_index = 0x80;
            }
            accumulator <<= 1;
            if self.current_byte & self.bit_index != 0 {
                accumulator |= 0x01;
            }
            self.bit_index >>= 1;
        }
        accumulator
    }

    /// `heatshrink_decoder_finish`.
    pub fn finish(&self) -> i8 {
        match self.state {
            HSDS_TAG_BIT
            | HSDS_BACKREF_INDEX_LSB
            | HSDS_BACKREF_INDEX_MSB
            | HSDS_BACKREF_COUNT_LSB
            | HSDS_BACKREF_COUNT_MSB
            | HSDS_YIELD_LITERAL => {
                if self.input_size == 0 {
                    HSDR_FINISH_DONE
                } else {
                    HSDR_FINISH_MORE
                }
            }
            _ => HSDR_FINISH_MORE,
        }
    }
}

/// `push_byte`.
fn push_byte(oi: &mut OutputInfo, byte: u8) {
    oi.buf[*oi.output_size] = byte;
    *oi.output_size += 1;
}
