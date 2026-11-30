//! Port of libbgcode `src/LibBGCode/binarize/meatpack.cpp` (d7353765, AGPL-3.0): `unbinarize`
//! (meatpack.cpp:260-471) and the constants it uses (meatpack.cpp:11-27). The encoder
//! (`MPBinarizer`) is not ported (no caller).

const COMMAND_ENABLE_PACKING: u8 = 251;
const COMMAND_DISABLE_PACKING: u8 = 250;
const COMMAND_RESET_ALL: u8 = 249;
const COMMAND_ENABLE_NO_SPACES: u8 = 247;
const COMMAND_DISABLE_NO_SPACES: u8 = 246;
const COMMAND_SIGNAL_BYTE: u8 = 0xFF;

const SECOND_NOT_PACKED: u8 = 0b1111_0000;
const FIRST_NOT_PACKED: u8 = 0b0000_1111;
const NEXT_PACKED_FIRST: u8 = 0b0000_0001;
const NEXT_PACKED_SECOND: u8 = 0b0000_0010;

/// `max_chars_per_iteration`.
const MAX_CHARS_PER_ITERATION: usize = 4;

/// The state `unbinarize`'s lambdas share.
#[derive(Default)]
struct State {
    unbinarizing: bool,
    nospace_enabled: bool,
    char_buf: u8,
    full_char_queue: usize,
    char_out_buf: [u8; MAX_CHARS_PER_ITERATION],
    char_out_count: usize,
}

impl State {
    fn handle_command(&mut self, c: u8) {
        match c {
            COMMAND_ENABLE_PACKING => self.unbinarizing = true,
            COMMAND_DISABLE_PACKING => self.unbinarizing = false,
            COMMAND_ENABLE_NO_SPACES => self.nospace_enabled = true,
            COMMAND_DISABLE_NO_SPACES => self.nospace_enabled = false,
            COMMAND_RESET_ALL => self.unbinarizing = false,
            _ => {}
        }
    }

    fn handle_output_char(&mut self, c: u8) {
        if self.char_out_count >= self.char_out_buf.len() {
            // char_out_buf is sized for the worst case; getting here means that invariant broke
            std::process::abort();
        }
        self.char_out_buf[self.char_out_count] = c;
        self.char_out_count += 1;
    }

    fn get_char(&self, c: u8) -> u8 {
        match c {
            0b0000 => b'0',
            0b0001 => b'1',
            0b0010 => b'2',
            0b0011 => b'3',
            0b0100 => b'4',
            0b0101 => b'5',
            0b0110 => b'6',
            0b0111 => b'7',
            0b1000 => b'8',
            0b1001 => b'9',
            0b1010 => b'.',
            0b1011 => {
                if self.nospace_enabled {
                    b'E'
                } else {
                    b' '
                }
            }
            0b1100 => b'\n',
            0b1101 => b'G',
            0b1110 => b'X',
            _ => 0,
        }
    }

    fn unpack_chars(&self, pk: u8, chars_out: &mut [u8; 2]) -> u8 {
        let mut out = 0;
        if pk & FIRST_NOT_PACKED == FIRST_NOT_PACKED {
            out |= NEXT_PACKED_FIRST;
        } else {
            chars_out[0] = self.get_char(pk & 0xF);
        }
        if pk & SECOND_NOT_PACKED == SECOND_NOT_PACKED {
            out |= NEXT_PACKED_SECOND;
        } else {
            chars_out[1] = self.get_char((pk >> 4) & 0xF);
        }
        out
    }

    fn handle_rx_char(&mut self, c: u8) {
        if self.unbinarizing {
            if self.full_char_queue > 0 {
                self.handle_output_char(c);
                if self.char_buf > 0 {
                    self.handle_output_char(self.char_buf);
                    self.char_buf = 0;
                }
                self.full_char_queue -= 1;
            } else {
                let mut buf = [0u8; 2];
                let res = self.unpack_chars(c, &mut buf);
                if res & NEXT_PACKED_FIRST != 0 {
                    self.full_char_queue += 1;
                    if res & NEXT_PACKED_SECOND != 0 {
                        self.full_char_queue += 1;
                    } else {
                        self.char_buf = buf[1];
                    }
                } else {
                    self.handle_output_char(buf[0]);
                    if buf[0] != b'\n' {
                        if res & NEXT_PACKED_SECOND != 0 {
                            self.full_char_queue += 1;
                        } else {
                            self.handle_output_char(buf[1]);
                        }
                    }
                }
            }
        } else {
            self.handle_output_char(c);
        }
    }

    fn get_result_char(&mut self, chars_out: &mut [u8; MAX_CHARS_PER_ITERATION]) -> usize {
        let res = self.char_out_count;
        chars_out[..res].copy_from_slice(&self.char_out_buf[..res]);
        self.char_out_count = 0;
        res
    }
}

/// `is_gline_parameter`.
fn is_gline_parameter(c: u8) -> bool {
    const PARAMETERS: &[u8] = b"XYZEFIJRSGPWHCA";
    PARAMETERS.contains(&c)
}

/// `unbinarize` (meatpack.cpp:261-471).
pub fn unbinarize(src: &[u8], dst: &mut Vec<u8>) {
    let mut s = State::default();
    let mut cmd_active = false;
    let mut cmd_count = 0usize;
    let mut unbin_buffer: Vec<u8> = Vec::with_capacity(2 * src.len());
    let mut add_space = false;
    for &c_bin in src {
        if c_bin == COMMAND_SIGNAL_BYTE {
            if cmd_count > 0 {
                cmd_active = true;
                cmd_count = 0;
            } else {
                cmd_count += 1;
            }
        } else if cmd_active {
            s.handle_command(c_bin);
            cmd_active = false;
        } else {
            if cmd_count > 0 {
                s.handle_rx_char(COMMAND_SIGNAL_BYTE);
                cmd_count = 0;
            }
            s.handle_rx_char(c_bin);
        }

        let mut c_unbin = [0u8; MAX_CHARS_PER_ITERATION];
        let char_count = s.get_result_char(&mut c_unbin);
        for &c in &c_unbin[..char_count] {
            // GCodeReader::parse_line_internal() is unable to parse a G line where the data are
            // not separated by spaces so we add them where needed
            let mut new_line = false;
            if c == b'G' && unbin_buffer.last().is_none_or(|&l| l == b'\n') {
                add_space = true;
                new_line = true;
            } else if c == b'\n' || c == b' ' {
                add_space = false;
            }
            if !new_line && add_space && is_gline_parameter(c) {
                unbin_buffer.push(b' ');
            }
            if c != b'\n' || unbin_buffer.last() != Some(&b'\n') {
                unbin_buffer.push(c);
            }
        }
    }
    dst.extend_from_slice(&unbin_buffer);
}
