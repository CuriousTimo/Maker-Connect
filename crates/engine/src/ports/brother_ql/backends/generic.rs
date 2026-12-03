//! `brother_ql/backends/generic.py` (brother_ql 0dee94b): `BrotherQLBackendGeneric`, what every
//! backend offers.
//!
//! brother_ql: Copyright (c) Philipp Klaus, GPL-3.0-or-later (`reference/brother_ql/LICENSE`).

/// `BrotherQLBackendGeneric` (`generic.py:15`): `write`, `read` and `dispose` around the
/// backend's `_write`, `_read` and `_dispose`. `logger.debug`: kept as comments.
pub trait BrotherQLBackend {
    fn _write(&mut self, data: &[u8]) -> Result<(), String>;
    fn _read(&mut self, length: usize) -> Result<Vec<u8>, String>;
    fn _dispose(&mut self) -> Result<(), String>;

    /// `write` (`generic.py:32`).
    fn write(&mut self, data: &[u8]) -> Result<(), String> {
        // logger.debug('Writing %d bytes.', len(data))
        self._write(data)
    }

    /// `read(length=32)` (`generic.py:36`): errors are logged and raised again.
    fn read(&mut self, length: usize) -> Result<Vec<u8>, String> {
        // if ret_bytes: logger.debug('Read %d bytes.', len(ret_bytes))
        self._read(length)
    }

    /// `dispose` (`generic.py:45`): `try: self._dispose() except: pass`.
    fn dispose(&mut self) {
        let _ = self._dispose();
    }
}
