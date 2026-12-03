//! `brother_ql/backends/pyusb.py` (brother_ql 0dee94b): `BrotherQLBackendPyUSB`, USB through
//! pyusb (the labelle port's, `ports/labelle/pyusb.rs`, on `nusb_backend.rs`).
//!
//! brother_ql: Copyright (c) Philipp Klaus, GPL-3.0-or-later (`reference/brother_ql/LICENSE`).
//!
//! One change, by the owner's rule (2026-12-03, "als we het zeker weten en kunnen fixen, dan
//! meteen fixen"): `pyusb.py:50` calls `usb.util.get_string(dev, 256, dev.iSerialNumber)`, the
//! signature of pyusb 1.0.0b1 (`util.py:221`: `def get_string(dev, length, index, langid = None)`);
//! pyusb 1.3.1's is `def get_string(dev, index, langid = None)` (`util.py:283`), so 256 became the
//! index and the serial's index the langid. Here: `get_string(dev, dev.iSerialNumber)`.
//!
//! Not ported: a `usb.core.Device` as the device specifier (`pyusb.py:86`: only the command
//! line's string is used), and the `select` strategy (`self.strategy = 'try_twice'` is fixed,
//! `pyusb.py:72`).

use super::generic::BrotherQLBackend;
use crate::ports::labelle::pyusb::{self, Backend, Device, Endpoint, Error};
use std::rc::Rc;
use std::time::Duration;

/// brother_ql's vendor (`pyusb.py:46`).
const ID_VENDOR: u16 = 0x04f9;
/// The printer class (`find_class(7)`, `pyusb.py:46`; `bInterfaceClass=7`, `:104`).
const CLASS_PRINTER: u8 = 7;

/// The Python exception's text, `Type: message`.
pub fn py(e: Error) -> String {
    let name = match &e {
        Error::Usb(u) if u.timeout => "USBTimeoutError",
        Error::Usb(_) => "USBError",
        Error::Value(_) => "ValueError",
        Error::NotImplemented(_) => "NotImplementedError",
        Error::Index(_) => "IndexError",
        Error::NoBackend(_) => "NoBackendError",
    };
    format!("{name}: {e}")
}

/// `find_class(7)(device)` (`pyusb.py:30-43`).
fn find_class(device: &Device, class: u8) -> Result<bool, Error> {
    if device.desc.b_device_class == class {
        return Ok(true);
    }
    for i in 0..device.desc.b_num_configurations as usize {
        let cfg = device.configuration(i)?;
        if device
            .find_interface(&cfg, |d| d.b_interface_class == class)?
            .is_some()
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// `list_available_devices()` (`pyusb.py:21-55`): each printer's identifier and device.
pub fn list_available_devices(
    backend: &Rc<dyn Backend>,
) -> Result<Vec<(String, Rc<Device>)>, Error> {
    // only Brother printers: `usb.core.find(find_all=1, custom_match=find_class(7), idVendor=0x04f9)`
    let printers = pyusb::find(backend, |d| {
        Ok(d.desc.id_vendor == ID_VENDOR && find_class(d, CLASS_PRINTER)?)
    })?;
    Ok(printers
        .into_iter()
        .map(|dev| {
            let (v, p) = (dev.desc.id_vendor, dev.desc.id_product);
            let identifier = match pyusb::get_string(&dev, dev.desc.i_serial_number, None) {
                // '{}'.format(None) is 'None'
                Ok(serial) => format!(
                    "usb://0x{v:04x}:0x{p:04x}/{}",
                    serial.as_deref().unwrap_or("None")
                ),
                Err(_) => format!("usb://0x{v:04x}:0x{p:04x}"),
            };
            (identifier, dev)
        })
        .collect())
}

/// `int(s, 16)`: an optional `0x`, then hex digits.
fn int16(s: &str) -> Result<u64, Error> {
    let t = s.trim();
    let t = t
        .strip_prefix("0x")
        .or_else(|| t.strip_prefix("0X"))
        .unwrap_or(t);
    u64::from_str_radix(t, 16)
        .map_err(|_| Error::Value(format!("invalid literal for int() with base 16: '{s}'")))
}

/// `BrotherQLBackendPyUSB` (`pyusb.py:57`).
pub struct BrotherQLBackendPyUSB {
    dev: Rc<Device>,
    /// `self.read_timeout = 10.` (`pyusb.py:69`), ms.
    read_timeout: u64,
    /// `self.write_timeout = 15000.` (`pyusb.py:70`), ms.
    write_timeout: u32,
    was_kernel_driver_active: bool,
    write_dev: Endpoint,
    read_dev: Endpoint,
}

impl BrotherQLBackendPyUSB {
    /// `__init__(device_specifier)` with a string (`pyusb.py:62-117`).
    /// Errors as the Python exception's `Type: message`.
    pub fn new(device_specifier: &str, backend: &Rc<dyn Backend>) -> Result<Self, String> {
        let spec = device_specifier
            .strip_prefix("usb://")
            .unwrap_or(device_specifier);
        let (vendor_product, _serial) = spec.split_once('/').unwrap_or((spec, ""));
        let (vendor, product) = vendor_product
            .split_once(':')
            .unwrap_or((vendor_product, ""));
        let (vendor, product) = (int16(vendor).map_err(py)?, int16(product).map_err(py)?);
        let list = list_available_devices(backend).map_err(py)?;
        // `printer`: the loop variable, alive until `__init__` ends.
        let mut printer = None;
        let mut dev = None;
        for (_, p) in &list {
            printer = Some(p.clone());
            // `... or (serial and printer.iSerialNumber == serial)`: an int against a str,
            // never true.
            if p.desc.id_vendor as u64 == vendor && p.desc.id_product as u64 == product {
                dev = Some(p.clone());
                break;
            }
        }
        // The list is freed when the loop ends: CPython's `list_dealloc` from the last item.
        for item in list.into_iter().rev() {
            drop(item);
        }
        let dev = dev.ok_or_else(|| "ValueError: Device not found".to_owned())?;
        drop(printer);

        // try: assert is_kernel_driver_active(0); detach_kernel_driver(0)
        // except (NotImplementedError, AssertionError): False
        let was_kernel_driver_active = match dev.is_kernel_driver_active(0) {
            Ok(true) => match dev.detach_kernel_driver(0) {
                Ok(()) => true,
                Err(Error::NotImplemented(_)) => false,
                Err(e) => return Err(py(e)),
            },
            Ok(false) | Err(Error::NotImplemented(_)) => false,
            Err(e) => return Err(py(e)),
        };

        dev.set_configuration().map_err(py)?;

        // `assert x is not None`: `str(AssertionError())` is empty.
        let assertion = || "AssertionError: ".to_owned();
        let cfg = dev.get_active_configuration().map_err(py)?;
        let intf = dev
            .find_interface(&cfg, |d| d.b_interface_class == CLASS_PRINTER)
            .map_err(py)?
            .ok_or_else(assertion)?;
        let ep_in = dev
            .find_endpoint(&intf, |e| pyusb::endpoint_is_in(e.b_endpoint_address))
            .map_err(py)?
            .ok_or_else(assertion)?;
        let ep_out = dev
            .find_endpoint(&intf, |e| pyusb::endpoint_is_out(e.b_endpoint_address))
            .map_err(py)?
            .ok_or_else(assertion)?;

        Ok(BrotherQLBackendPyUSB {
            write_dev: Endpoint {
                device: dev.clone(),
                desc: ep_out,
            },
            read_dev: Endpoint {
                device: dev.clone(),
                desc: ep_in,
            },
            dev,
            read_timeout: 10,
            write_timeout: 15000,
            was_kernel_driver_active,
        })
    }

    /// `_raw_read` (`pyusb.py:119`).
    fn raw_read(&self, length: usize) -> Result<Vec<u8>, Error> {
        self.read_dev.read(length)
    }
}

impl BrotherQLBackend for BrotherQLBackendPyUSB {
    /// `_write` (`pyusb.py:148`).
    fn _write(&mut self, data: &[u8]) -> Result<(), String> {
        self.dev
            .write(
                self.write_dev.desc.b_endpoint_address,
                data,
                Some(self.write_timeout),
            )
            .map(|_| ())
            .map_err(py)
    }

    /// `_read(length=32)`, strategy `try_twice` (`pyusb.py:123-130`).
    fn _read(&mut self, length: usize) -> Result<Vec<u8>, String> {
        let data = self.raw_read(length).map_err(py)?;
        if !data.is_empty() {
            return Ok(data);
        }
        std::thread::sleep(Duration::from_millis(self.read_timeout));
        self.raw_read(length).map_err(py)
    }

    /// `_dispose` (`pyusb.py:151-156`).
    fn _dispose(&mut self) -> Result<(), String> {
        self.dev.dispose();
        if self.was_kernel_driver_active {
            self.dev.attach_kernel_driver(0).map_err(py)?;
        }
        Ok(())
        // del self.dev: when `self` is dropped.
    }
}
