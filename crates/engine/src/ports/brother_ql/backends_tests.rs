//! The backends' proof: `scripts/brother-ql-port-check.py` runs real brother_ql's
//! `helpers.send()` and `pyusb.list_available_devices()` on a fake pyusb backend (every operation
//! recorded) and `network.py` against a local TCP server, into `tests/brother_ql/backends.txt`;
//! this runs the port on the same scenes and compares the records and outcomes.

use super::backends::generic::BrotherQLBackend;
use super::backends::helpers::{Status, send};
use super::backends::network::{BrotherQLBackendNetwork, oserror};
use super::backends::pyusb::{BrotherQLBackendPyUSB, list_available_devices};
use super::reader::{Named, Response};
use crate::ports::labelle::pyusb::{
    Backend, ConfigurationDescriptor, DevId, DeviceDescriptor, EndpointDescriptor, Error, Handle,
    InterfaceDescriptor, UsbError,
};
use md5::{Digest, Md5};
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

/// (number, alternate, class, endpoints as (address, bmAttributes))
type Iface = (u8, u8, u8, Vec<(u8, u8)>);

struct FakeDev {
    bus: u32,
    addr: u32,
    vid: u16,
    pid: u16,
    cls: u8,
    serial: u8,
    flags: Vec<String>,
    replies: RefCell<VecDeque<Vec<u8>>>,
    ifaces: Vec<Iface>,
    drivers: RefCell<Vec<(u8, bool)>>,
    active: Cell<u8>,
}

struct Fake {
    devices: Vec<FakeDev>,
    log: Rc<RefCell<Vec<String>>>,
    handles: RefCell<Vec<DevId>>,
}

fn usb_error(strerror: &str, code: i32, errno: i32, timeout: bool) -> Error {
    Error::Usb(UsbError {
        strerror: strerror.into(),
        backend_error_code: Some(code),
        errno: Some(errno),
        timeout,
    })
}

fn py_bool(b: bool) -> &'static str {
    if b { "True" } else { "False" }
}

impl Fake {
    fn dev_of(&self, handle: Handle) -> &FakeDev {
        &self.devices[self.handles.borrow()[handle]]
    }

    fn rec(&self, handle: Handle, text: String) {
        let d = self.dev_of(handle);
        self.log
            .borrow_mut()
            .push(format!("{}.{} {text}", d.bus, d.addr));
    }

    /// The interfaces grouped by number, in order (`groups`).
    fn groups(&self, dev: DevId) -> Vec<Vec<&Iface>> {
        let mut out: Vec<Vec<&Iface>> = Vec::new();
        for i in &self.devices[dev].ifaces {
            match out.iter_mut().find(|g| g[0].0 == i.0) {
                Some(g) => g.push(i),
                None => out.push(vec![i]),
            }
        }
        out
    }

    fn write(
        &self,
        kind: &str,
        handle: Handle,
        ep: u8,
        data: &[u8],
        timeout: u32,
    ) -> Result<usize, Error> {
        let hex: String = data.iter().map(|b| format!("{b:02x}")).collect();
        self.rec(handle, format!("{kind}_write {ep:02x} {hex} {timeout}"));
        if self.dev_of(handle).flags.iter().any(|f| f == "failwrite") {
            return Err(usb_error("Operation timed out", -7, 110, true));
        }
        Ok(data.len())
    }

    fn read(
        &self,
        kind: &str,
        handle: Handle,
        ep: u8,
        buff: &mut [u8],
        timeout: u32,
    ) -> Result<usize, Error> {
        let r = self
            .dev_of(handle)
            .replies
            .borrow_mut()
            .pop_front()
            .unwrap_or_default();
        self.rec(
            handle,
            format!("{kind}_read {ep:02x} {} {timeout}", buff.len()),
        );
        buff[..r.len()].copy_from_slice(&r);
        Ok(r.len())
    }
}

impl Backend for Fake {
    fn enumerate_devices(&self) -> Result<Vec<DevId>, Error> {
        Ok((0..self.devices.len()).collect())
    }

    fn get_device_descriptor(&self, dev: DevId) -> Result<DeviceDescriptor, Error> {
        let d = &self.devices[dev];
        Ok(DeviceDescriptor {
            id_vendor: d.vid,
            id_product: d.pid,
            b_device_class: d.cls,
            i_serial_number: d.serial,
            b_num_configurations: 1,
            bus: d.bus,
            address: d.addr,
            ..DeviceDescriptor::default()
        })
    }

    fn get_configuration_descriptor(
        &self,
        dev: DevId,
        config: usize,
    ) -> Result<ConfigurationDescriptor, Error> {
        if config != 0 {
            return Err(Error::Index(String::new()));
        }
        Ok(ConfigurationDescriptor {
            b_configuration_value: 1,
            b_num_interfaces: self.groups(dev).len() as u8,
        })
    }

    fn get_interface_descriptor(
        &self,
        dev: DevId,
        intf: usize,
        alt: usize,
        _config: usize,
    ) -> Result<InterfaceDescriptor, Error> {
        let g = self.groups(dev);
        let i = g
            .get(intf)
            .and_then(|g| g.get(alt))
            .ok_or(Error::Index(String::new()))?;
        Ok(InterfaceDescriptor {
            b_interface_number: i.0,
            b_alternate_setting: i.1,
            b_interface_class: i.2,
            b_num_endpoints: i.3.len() as u8,
        })
    }

    fn get_endpoint_descriptor(
        &self,
        dev: DevId,
        ep: usize,
        intf: usize,
        alt: usize,
        _config: usize,
    ) -> Result<EndpointDescriptor, Error> {
        let (address, kind) = self.groups(dev)[intf][alt].3[ep];
        Ok(EndpointDescriptor {
            b_endpoint_address: address,
            bm_attributes: kind,
        })
    }

    fn open_device(&self, dev: DevId) -> Result<Handle, Error> {
        self.handles.borrow_mut().push(dev);
        let h = self.handles.borrow().len() - 1;
        self.rec(h, "open_device".into());
        Ok(h)
    }

    fn close_device(&self, handle: Handle) {
        self.rec(handle, "close_device".into());
    }

    fn set_configuration(&self, handle: Handle, config_value: u8) -> Result<(), Error> {
        self.rec(handle, format!("set_configuration {config_value}"));
        self.dev_of(handle).active.set(config_value);
        Ok(())
    }

    fn get_configuration(&self, handle: Handle) -> Result<u8, Error> {
        let v = self.dev_of(handle).active.get();
        self.rec(handle, format!("get_configuration -> {v}"));
        Ok(v)
    }

    fn claim_interface(&self, handle: Handle, intf: u8) -> Result<(), Error> {
        self.rec(handle, format!("claim_interface {intf}"));
        Ok(())
    }

    fn release_interface(&self, handle: Handle, intf: u8) -> Result<(), Error> {
        self.rec(handle, format!("release_interface {intf}"));
        Ok(())
    }

    fn is_kernel_driver_active(&self, handle: Handle, intf: u8) -> Result<bool, Error> {
        if self.dev_of(handle).flags.iter().any(|f| f == "nokernelapi") {
            self.rec(
                handle,
                format!("is_kernel_driver_active {intf} -> NotImplementedError"),
            );
            return Err(Error::NotImplemented(String::new()));
        }
        let v = self
            .dev_of(handle)
            .drivers
            .borrow()
            .iter()
            .find(|d| d.0 == intf)
            .unwrap()
            .1;
        self.rec(
            handle,
            format!("is_kernel_driver_active {intf} -> {}", py_bool(v)),
        );
        Ok(v)
    }

    fn detach_kernel_driver(&self, handle: Handle, intf: u8) -> Result<(), Error> {
        self.rec(handle, format!("detach_kernel_driver {intf}"));
        for d in self
            .dev_of(handle)
            .drivers
            .borrow_mut()
            .iter_mut()
            .filter(|d| d.0 == intf)
        {
            d.1 = false;
        }
        Ok(())
    }

    fn attach_kernel_driver(&self, handle: Handle, intf: u8) -> Result<(), Error> {
        self.rec(handle, format!("attach_kernel_driver {intf}"));
        for d in self
            .dev_of(handle)
            .drivers
            .borrow_mut()
            .iter_mut()
            .filter(|d| d.0 == intf)
        {
            d.1 = true;
        }
        Ok(())
    }

    fn bulk_write(
        &self,
        handle: Handle,
        ep: u8,
        _intf: u8,
        data: &[u8],
        timeout: u32,
    ) -> Result<usize, Error> {
        self.write("bulk", handle, ep, data, timeout)
    }

    fn bulk_read(
        &self,
        handle: Handle,
        ep: u8,
        _intf: u8,
        buff: &mut [u8],
        timeout: u32,
    ) -> Result<usize, Error> {
        self.read("bulk", handle, ep, buff, timeout)
    }

    fn intr_write(
        &self,
        handle: Handle,
        ep: u8,
        _intf: u8,
        data: &[u8],
        timeout: u32,
    ) -> Result<usize, Error> {
        self.write("intr", handle, ep, data, timeout)
    }

    fn intr_read(
        &self,
        handle: Handle,
        ep: u8,
        _intf: u8,
        buff: &mut [u8],
        timeout: u32,
    ) -> Result<usize, Error> {
        self.read("intr", handle, ep, buff, timeout)
    }

    fn ctrl_transfer(
        &self,
        handle: Handle,
        bm: u8,
        req: u8,
        value: u16,
        index: u16,
        buff: &mut [u8],
        timeout: u32,
    ) -> Result<usize, Error> {
        self.rec(
            handle,
            format!(
                "ctrl_transfer {bm:02x} {req:02x} {value:04x} {index:04x} {} {timeout}",
                buff.len()
            ),
        );
        if bm & 0x80 != 0 && req == 6 && value >> 8 == 3 {
            let i = value & 0xff;
            let data: Vec<u8> = if i == 0 {
                if self.dev_of(handle).flags.iter().any(|f| f == "nolangid") {
                    return Err(usb_error("Pipe error", -9, 32, false));
                }
                vec![4, 3, 0x09, 0x04]
            } else {
                let text: Vec<u8> = format!("SN{i}")
                    .encode_utf16()
                    .flat_map(u16::to_le_bytes)
                    .collect();
                [vec![2 + text.len() as u8, 3], text].concat()
            };
            buff[..data.len()].copy_from_slice(&data);
            return Ok(data.len());
        }
        Err(usb_error("Pipe error", -9, 32, false))
    }
}

fn hex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn fake(scene: &Value, log: Rc<RefCell<Vec<String>>>) -> Fake {
    let devices = scene["devices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            let n = |k: &str| d[k].as_u64().unwrap();
            let ifaces: Vec<Iface> = d["ifaces"]
                .as_array()
                .unwrap()
                .iter()
                .map(|i| {
                    let eps = i[4]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|e| (e[0].as_u64().unwrap() as u8, e[1].as_u64().unwrap() as u8))
                        .collect();
                    (
                        i[0].as_u64().unwrap() as u8,
                        i[1].as_u64().unwrap() as u8,
                        i[2].as_u64().unwrap() as u8,
                        eps,
                    )
                })
                .collect();
            let drivers = d["ifaces"]
                .as_array()
                .unwrap()
                .iter()
                .map(|i| (i[0].as_u64().unwrap() as u8, i[3].as_bool().unwrap()))
                .collect();
            FakeDev {
                bus: n("bus") as u32,
                addr: n("addr") as u32,
                vid: n("vid") as u16,
                pid: n("pid") as u16,
                cls: n("cls") as u8,
                serial: n("serial") as u8,
                flags: d["flags"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|f| f.as_str().unwrap().to_owned())
                    .collect(),
                replies: RefCell::new(
                    d["replies"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|r| hex(r.as_str().unwrap()))
                        .collect(),
                ),
                ifaces,
                drivers: RefCell::new(drivers),
                active: Cell::new(1),
            }
        })
        .collect();
    Fake {
        devices,
        log,
        handles: RefCell::new(Vec::new()),
    }
}

/// `repr(sorted(printer_state.items()))`, as the response test writes it.
fn state(r: &Response) -> String {
    let s = |v: &str| {
        if v.contains('\'') {
            format!("\"{v}\"")
        } else {
            format!("'{v}'")
        }
    };
    let named = |n: &Named| match n {
        Named::Name(v) => s(v),
        Named::Unknown(b) => b.to_string(),
    };
    format!(
        "[('errors', [{}]), ('media_length', {}), ('media_type', {}), ('media_width', {}), ('phase_type', {}), ('status_type', {})]",
        r.errors.iter().map(|e| s(e)).collect::<Vec<_>>().join(", "),
        r.media_length,
        named(&r.media_type),
        r.media_width,
        named(&r.phase_type),
        named(&r.status_type),
    )
}

fn status_text(st: &Status) -> String {
    format!(
        "{} {} {} {} {}",
        st.outcome,
        py_bool(st.instructions_sent),
        py_bool(st.did_print),
        py_bool(st.ready_for_next_job),
        st.printer_state.as_ref().map_or("None".to_owned(), state)
    )
}

fn outcome(r: Result<Status, String>) -> String {
    match r {
        Ok(st) => status_text(&st),
        Err(e) => format!("error {e}"),
    }
}

fn run_usb(scene: &Value) -> String {
    let log = Rc::new(RefCell::new(Vec::new()));
    let backend: Rc<dyn Backend> = Rc::new(fake(scene, log.clone()));
    let got = if scene["op"] == "list" {
        match list_available_devices(&backend) {
            Ok(list) => list
                .iter()
                .map(|(id, _)| id.clone())
                .collect::<Vec<_>>()
                .join(" "),
            Err(e) => format!("error {e}"),
        }
    } else {
        outcome(send(
            &hex(scene["data"].as_str().unwrap()),
            scene["spec"].as_str(),
            scene["backend"].as_str(),
            scene["blocking"].as_bool().unwrap(),
            |name, id| match name {
                "pyusb" => Ok(Box::new(BrotherQLBackendPyUSB::new(id.unwrap(), &backend)?)
                    as Box<dyn BrotherQLBackend>),
                other => Err(format!("NotImplementedError: {other}")),
            },
        ))
    };
    drop(backend);
    let log = log.borrow().join(";");
    format!("{log}|{got}")
}

fn run_net(scene: &Value) -> String {
    use std::io::Read;
    use std::net::{TcpListener, TcpStream};
    let spec = scene["spec"].as_str().unwrap();
    let size = scene["size"].as_u64().unwrap() as usize;
    let payload: Vec<u8> = if size == 1 {
        b"x".to_vec()
    } else if size == 3_000_000 {
        (0..size).map(|i| ((i * 7) % 256) as u8).collect()
    } else {
        hex("1b401b401b40")
    };
    let mut port = 0;
    let mut server = None;
    match scene["listen"].as_bool() {
        Some(true) => {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            port = l.local_addr().unwrap().port();
            server = Some(std::thread::spawn(move || {
                let (mut c, _): (TcpStream, _) = l.accept().unwrap();
                let mut buf = Vec::new();
                c.read_to_end(&mut buf).unwrap();
                buf
            }));
        }
        Some(false) => {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            port = l.local_addr().unwrap().port();
        }
        None => {}
    }
    let spec = spec.replace("{port}", &port.to_string());
    let mut got =
        outcome(send(
            &payload,
            Some(&spec),
            scene["backend"].as_str(),
            true,
            |name, id| match name {
                "network" => Ok(Box::new(BrotherQLBackendNetwork::new(id.unwrap())?)
                    as Box<dyn BrotherQLBackend>),
                other => Err(format!("NotImplementedError: {other}")),
            },
        ));
    if let Some(t) = server {
        let buf = t.join().unwrap();
        got += &format!(" received {} {:x}", buf.len(), Md5::digest(&buf));
    }
    got
}

/// ECONNREFUSED of this OS.
fn refused_errno() -> i32 {
    if cfg!(windows) {
        10061
    } else if cfg!(target_os = "linux") {
        111
    } else {
        61
    }
}

#[test]
fn backends_identical_to_brother_ql() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/brother_ql/backends.txt");
    let expected = std::fs::read_to_string(path).unwrap();
    let mut diff = Vec::new();
    for line in expected.lines() {
        let (json, want) = line.split_once("}|").unwrap();
        let scene: Value = serde_json::from_str(&format!("{json}}}")).unwrap();
        // Recorded on macOS: a refused connection's errno and text are the OS's own, in Python
        // as here (Linux 111, Windows 10061 with its own words), so this OS's stand in for them.
        let want = match want.split_once("ConnectionRefusedError: ") {
            Some((head, _)) => format!(
                "{head}{}",
                oserror(std::io::Error::from_raw_os_error(refused_errno()))
            ),
            None => want.to_owned(),
        };
        let want = want.as_str();
        let got = if scene["op"] == "net" {
            run_net(&scene)
        } else {
            run_usb(&scene)
        };
        if got != want {
            diff.push(format!("{}:\n want {want}\n got  {got}", scene["name"]));
        }
    }
    assert!(
        diff.is_empty(),
        "{} of {} differ: {:#?}",
        diff.len(),
        expected.lines().count(),
        diff
    );
}
