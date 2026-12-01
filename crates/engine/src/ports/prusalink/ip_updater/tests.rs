//! PrusaLink's `tests/test_ip_updater.py` (`171148ce`), test by test. The patched module calls
//! are a [`Fake`] [`Env`]; the queue records each message and confirms it.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::ports::prusalink::blinker::Receiver;
use crate::ports::prusalink::instruction::Instruction;

#[derive(Default)]
struct Queue {
    sent: Mutex<Vec<String>>,
}

impl SerialQueue for Queue {
    fn enqueue_one(&self, instruction: Arc<Instruction>, _: bool) {
        self.sent.lock().unwrap().push(instruction.message());
        // what the real queue does before the printer's answer arrives
        instruction.sent();
        instruction.confirm(true);
    }
    fn enqueue_list(&self, list: Vec<Arc<Instruction>>, to_front: bool) {
        for instruction in list {
            self.enqueue_one(instruction, to_front);
        }
    }
}

/// One interface `wlan0`, as `fake_pyw` (`:111-124`), and the addresses.
#[derive(Default)]
struct Fake {
    ip: Mutex<Option<Result<String, NetError>>>,
    ip6: Mutex<Option<Result<String, NetError>>>,
    wireless: bool,
    ips: Vec<String>,
    link: Option<Option<String>>,
    ifaddr_fails: bool,
    link_fails: bool,
    interfaces: bool,
    mac: HashMap<String, String>,
}

impl Env for Fake {
    fn get_local_ip(&self) -> Result<String, NetError> {
        self.ip
            .lock()
            .unwrap()
            .clone()
            .unwrap_or(Err(NetError("no".to_owned())))
    }
    fn get_local_ip6(&self) -> Result<String, NetError> {
        self.ip6
            .lock()
            .unwrap()
            .clone()
            .unwrap_or(Err(NetError("no".to_owned())))
    }
    fn gethostname(&self) -> String {
        "pi".to_owned()
    }
    fn interfaces(&self) -> Vec<String> {
        if self.interfaces {
            vec!["wlan0".to_owned()]
        } else {
            vec![]
        }
    }
    fn ifaddrget(&self, _: &str) -> Result<Vec<String>, NetError> {
        if self.ifaddr_fails {
            return Err(NetError("x".to_owned()));
        }
        Ok(if self.ips.is_empty() {
            vec!["10.0.0.5".to_owned()]
        } else {
            self.ips.clone()
        })
    }
    fn macget(&self, nic: &str) -> Result<String, NetError> {
        self.mac
            .get(nic)
            .cloned()
            .map(Ok)
            .unwrap_or_else(|| Ok("aa:bb".to_owned()))
    }
    fn iswireless(&self, _: &str) -> bool {
        self.wireless
    }
    fn link_ssid(&self, _: &str) -> Result<Option<Vec<u8>>, NetError> {
        if self.link_fails {
            return Err(NetError("x".to_owned()));
        }
        Ok(self
            .link
            .clone()
            .unwrap_or(Some("ssid".to_owned()))
            .map(String::into_bytes))
    }
}

struct Fixture {
    updater: IPUpdater,
    queue: Arc<Queue>,
    lan: Condition,
}

/// The `updater` fixture (`:16-19`)
fn updater(env: Fake) -> Fixture {
    let queue = Arc::new(Queue::default());
    let lan = Condition::new("Lan", "no ip", None, None, 0).unwrap();
    let model = Arc::new(Mutex::new(Model::new()));
    Fixture {
        updater: IPUpdater::new(&model, queue.clone(), lan, Arc::new(env)),
        queue,
        lan,
    }
}

fn ok(ip: &str) -> Mutex<Option<Result<String, NetError>>> {
    Mutex::new(Some(Ok(ip.to_owned())))
}

/// Nothing is known at the start (`:30-34`)
#[test]
fn test_initial_data() {
    let f = updater(Fake::default());
    assert_eq!(f.updater.data().local_ip, None);
    assert!(!f.updater.data().is_wireless);
    assert!(*f.updater.first_update.lock().unwrap());
}

/// The changed address goes to the printer (`:45-52`)
#[test]
fn test_update_ip_sends_new_address() {
    let f = updater(Fake {
        ip: ok("10.0.0.5"),
        ..Fake::default()
    });
    let sent = Mutex::new(vec![]);
    let send = |ip: Option<&str>| {
        sent.lock().unwrap().push(ip.map(str::to_owned));
        Ok(())
    };
    f.updater.update_ip_with(&send).unwrap();
    f.updater.update_ip_with(&send).unwrap(); // no change, nothing is sent
    assert_eq!(*sent.lock().unwrap(), vec![Some("10.0.0.5".to_owned())]);
    assert_eq!(f.updater.data().local_ip.as_deref(), Some("10.0.0.5"));
}

/// Failing lookup resets the address (`:55-64`)
#[test]
fn test_update_ip_lost_connection() {
    let f = updater(Fake::default());
    f.updater.data().local_ip = Some("10.0.0.5".to_owned());
    f.updater.data().mac = Some("aa".to_owned());
    let sent = Mutex::new(vec![]);
    f.updater
        .update_ip_with(&|ip| {
            sent.lock().unwrap().push(ip.map(str::to_owned));
            Ok(())
        })
        .unwrap();
    assert_eq!(f.updater.data().local_ip, None);
    assert_eq!(f.updater.data().mac, None);
    assert_eq!(*sent.lock().unwrap(), vec![None]);
}

/// Link local addresses are ignored (`:67-75`)
#[test]
fn test_update_ip6() {
    for (found, expected) in [("2001:db8::1", Some("2001:db8::1")), ("fe80::1", None)] {
        let f = updater(Fake {
            ip6: ok(found),
            ..Fake::default()
        });
        f.updater.update_ip6();
        assert_eq!(f.updater.data().local_ip6.as_deref(), expected);
    }
}

/// Missing IPv6 is fine (`:78-83`)
#[test]
fn test_update_ip6_failure() {
    let f = updater(Fake::default());
    f.updater.data().local_ip6 = Some("2001:db8::1".to_owned());
    f.updater.update_ip6();
    assert_eq!(f.updater.data().local_ip6, None);
}

/// A new address updates the extras and sends the signal (`:86-99`)
#[test]
fn test_update_signals_changes() {
    let f = updater(Fake {
        ip: ok("10.0.0.5"),
        interfaces: true,
        ..Fake::default()
    });
    let received = Arc::new(AtomicUsize::new(0));
    let count = received.clone();
    let receiver: Arc<Receiver<()>> = Arc::new(move |_| {
        count.fetch_add(1, Ordering::SeqCst);
    });
    f.updater.updated_signal.connect(&receiver, false);
    f.updater.update_ip_info().unwrap();
    f.updater.update_ip_info().unwrap();
    assert_eq!(received.load(Ordering::SeqCst), 1);
    assert_eq!(f.lan.state(), CondState::Ok);
    assert!(!*f.updater.first_update.lock().unwrap());
    assert_eq!(f.updater.data().mac.as_deref(), Some("aa:bb"));
}

/// The LAN condition is broken without the address (`:102-108`)
#[test]
fn test_update_without_network() {
    let f = updater(Fake::default());
    f.updater.update_ip_info().unwrap();
    assert_eq!(f.lan.state(), CondState::Nok);
}

// --- additional info ---

/// No address, nothing to find (`:127-130`)
#[test]
fn test_additional_info_without_ip() {
    let f = updater(Fake {
        interfaces: true,
        ..Fake::default()
    });
    f.updater.update_additional_info(None).unwrap();
    assert_eq!(f.updater.data().mac, None);
}

/// SSID, mac and the wireless flag are found (`:133-139`)
#[test]
fn test_additional_info_wireless() {
    let f = updater(Fake {
        interfaces: true,
        wireless: true,
        ..Fake::default()
    });
    f.updater.update_additional_info(Some("10.0.0.5")).unwrap();
    let data = f.updater.data();
    assert_eq!(
        (
            data.ssid.as_deref(),
            data.mac.as_deref(),
            data.is_wireless,
            data.hostname.as_deref()
        ),
        (Some("ssid"), Some("aa:bb"), true, Some("pi"))
    );
}

/// Wired interface has no SSID (`:142-147`)
#[test]
fn test_additional_info_wired() {
    let f = updater(Fake {
        interfaces: true,
        ..Fake::default()
    });
    f.updater.update_additional_info(Some("10.0.0.5")).unwrap();
    let data = f.updater.data();
    assert_eq!(
        (data.ssid.as_deref(), data.mac.as_deref(), data.is_wireless),
        (None, Some("aa:bb"), false)
    );
}

/// The interface has to own the address (`:150-154`)
#[test]
fn test_additional_info_other_interface() {
    let f = updater(Fake {
        interfaces: true,
        wireless: true,
        ips: vec!["192.168.0.1".to_owned()],
        ..Fake::default()
    });
    f.updater.update_additional_info(Some("10.0.0.5")).unwrap();
    assert_eq!(f.updater.data().mac, None);
}

/// Wireless interface which is not connected (`:157-162`)
#[test]
fn test_additional_info_not_linked() {
    let f = updater(Fake {
        interfaces: true,
        wireless: true,
        link: Some(None),
        ..Fake::default()
    });
    f.updater.update_additional_info(Some("10.0.0.5")).unwrap();
    assert_eq!(f.updater.data().ssid, None);
    assert!(f.updater.data().is_wireless);
}

/// Errors from pyric skip the interface (`:165-180`)
#[test]
fn test_additional_info_pyric_errors() {
    let f = updater(Fake {
        interfaces: true,
        wireless: true,
        ifaddr_fails: true,
        ..Fake::default()
    });
    f.updater.update_additional_info(Some("10.0.0.5")).unwrap();
    assert_eq!(f.updater.data().mac, None);
    let f = updater(Fake {
        interfaces: true,
        wireless: true,
        link_fails: true,
        ..Fake::default()
    });
    f.updater.update_additional_info(Some("10.0.0.5")).unwrap();
    assert_eq!(f.updater.data().ssid, None);
}

// --- sending to the printer ---

/// The M552 instruction is made from the address (`:183-192`)
#[test]
fn test_send_ip_to_printer() {
    for (address, reset, gcode) in [
        (Some("10.0.0.5"), false, "M552 P10.0.0.5"),
        (None, false, "M552 P0.0.0.0"),
        (Some("10.0.0.5"), true, "M552 P0.0.0.0"),
    ] {
        let f = updater(Fake::default());
        f.updater.send_ip_to_printer(address, reset, 5.0).unwrap();
        assert_eq!(*f.queue.sent.lock().unwrap(), vec![gcode]);
    }
}

/// Without an argument the current address is used (`:195-201`)
#[test]
fn test_send_ip_uses_the_known_address() {
    let f = updater(Fake::default());
    f.updater.data().local_ip = Some("10.0.0.9".to_owned());
    f.updater.send_ip_to_printer(None, false, 5.0).unwrap();
    assert_eq!(*f.queue.sent.lock().unwrap(), vec!["M552 P10.0.0.9"]);
}

/// The waiting stops when the component stops (`:212-220`)
#[test]
fn test_wait_condition_ends_with_quit() {
    let f = updater(Fake::default());
    let timeout_at = time() + 5.0;
    assert!(f.updater.should_wait(timeout_at));
    f.updater.updatable.quit_evt.set();
    assert!(!f.updater.should_wait(timeout_at));
}

/// The support menu IP is reset on the way out (`:223-228`)
#[test]
fn test_proper_stop_clears_the_ip() {
    let f = updater(Fake::default());
    f.updater.data().local_ip = Some("10.0.0.5".to_owned());
    f.updater.proper_stop().unwrap();
    assert_eq!(*f.queue.sent.lock().unwrap(), vec!["M552 P0.0.0.0"]);
    assert!(f.updater.updatable.quit_evt.is_set());
}
