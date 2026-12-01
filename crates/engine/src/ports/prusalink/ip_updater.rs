//! PrusaLink's `printer_adapter/ip_updater.py` (`reference/Prusa-Link`, `171148ce`): Contains
//! implementation of the IPUpdater class (#258, section K).
//!
//! **Differences:**
//! 1. The module-level calls PrusaLink's tests patch (`get_local_ip`, `get_local_ip6`,
//!    `socket.gethostname` and pyric's `pyw.interfaces`, `ifaddrget`, `macget`, `iswireless`,
//!    `getcard`, `link`) are an [`Env`]; [`Real`] makes them.
//! 2. `LAN` (`conditions.py`) is the printer module's own condition, given to
//!    [`IPUpdater::new`] (`conditions.rs`, difference 1).
//! 3. `updated_signal.send(self)`: a receiver gets `()`.
//!
//! **Not covered:**
//! - pyric itself (`nl80211` over netlink, Linux only) in [`Real`]: it lists no interfaces, so
//!   the mac, the SSID and the wireless flag stay `None`/`False`, as PrusaLink has them for an
//!   address no interface owns.
//! - logging (`log.warning`, `log.debug`): kept as comments.

use std::net::UdpSocket;
use std::sync::{Arc, Mutex};

use maker_connect_gcode_metadata::py::PyErr;
use maker_connect_sdk::conditions::{CondState, Condition};

use super::blinker::Signal;
use super::consts::{IP_UPDATE_INTERVAL, IP_WRITE_TIMEOUT};
use super::heap::Shared;
use super::helpers::{SerialQueue, enqueue_instruction, wait_for_instruction};
use super::link_print_stats::utf8_decode;
use super::model::Model;
use super::module_data_classes::IPUpdaterData;
use super::updatable::{ThreadedUpdatable, Update};
use super::util::time;

/// `pyric.error` and `socket.error`, by their message.
#[derive(Debug, Clone, PartialEq)]
pub struct NetError(pub String);

/// The module-level calls (difference 1).
pub trait Env: Send + Sync {
    /// `get_local_ip()` (`util.py:76-88`)
    fn get_local_ip(&self) -> Result<String, NetError>;
    /// `get_local_ip6()` (`util.py:91-102`)
    fn get_local_ip6(&self) -> Result<String, NetError>;
    /// `socket.gethostname()`
    fn gethostname(&self) -> String;
    /// `pyw.interfaces()`
    fn interfaces(&self) -> Vec<String>;
    /// `pyw.ifaddrget(Card(None, nic, None))`
    fn ifaddrget(&self, nic: &str) -> Result<Vec<String>, NetError>;
    /// `pyw.macget(card)`
    fn macget(&self, nic: &str) -> Result<String, NetError>;
    /// `pyw.iswireless(nic)`
    fn iswireless(&self, nic: &str) -> bool;
    /// `pyw.link(pyw.getcard(nic))`: the SSID's bytes, `None` when not linked
    fn link_ssid(&self, nic: &str) -> Result<Option<Vec<u8>>, NetError>;
}

/// The real calls.
pub struct Real;

impl Env for Real {
    fn get_local_ip(&self) -> Result<String, NetError> {
        // does not matter if host is reachable or not,
        // any client interface that is UP should suffice
        let sock = UdpSocket::bind("0.0.0.0:0").map_err(|e| NetError(e.to_string()))?;
        sock.connect(("8.8.8.8", 1))
            .map_err(|e| NetError(e.to_string()))?;
        let local_ip = sock.local_addr().map_err(|e| NetError(e.to_string()))?;
        Ok(local_ip.ip().to_string())
    }
    fn get_local_ip6(&self) -> Result<String, NetError> {
        let sock = UdpSocket::bind("[::]:0").map_err(|e| NetError(e.to_string()))?;
        sock.connect(("2606:4700:4700::1111", 1))
            .map_err(|e| NetError(e.to_string()))?;
        let local_ip = sock.local_addr().map_err(|e| NetError(e.to_string()))?;
        Ok(local_ip.ip().to_string())
    }
    /// Not covered on Windows (the MK3 port on Windows waits with #241): no host name there.
    #[cfg(not(unix))]
    fn gethostname(&self) -> String {
        String::new()
    }
    #[cfg(unix)]
    fn gethostname(&self) -> String {
        let mut buffer = [0u8; 256];
        // SAFETY: the buffer and its length are valid.
        let result = unsafe { libc::gethostname(buffer.as_mut_ptr().cast(), buffer.len()) };
        if result != 0 {
            return String::new();
        }
        let end = buffer.iter().position(|b| *b == 0).unwrap_or(buffer.len());
        String::from_utf8_lossy(&buffer[..end]).into_owned()
    }
    fn interfaces(&self) -> Vec<String> {
        vec![]
    }
    fn ifaddrget(&self, _: &str) -> Result<Vec<String>, NetError> {
        Err(NetError("pyric is not available".to_owned()))
    }
    fn macget(&self, _: &str) -> Result<String, NetError> {
        Err(NetError("pyric is not available".to_owned()))
    }
    fn iswireless(&self, _: &str) -> bool {
        false
    }
    fn link_ssid(&self, _: &str) -> Result<Option<Vec<u8>>, NetError> {
        Err(NetError("pyric is not available".to_owned()))
    }
}

/// `thread_name = "ip_updater"` (`:30`)
pub const THREAD_NAME: &str = "ip_updater";

/// `IPUpdater(ThreadedUpdatable)` (`:25-195`): Keeps track of what ip does the machine currently
/// use when accessing the internet
pub struct IPUpdater {
    pub updatable: ThreadedUpdatable,
    pub serial_queue: Arc<dyn SerialQueue + Send + Sync>,
    pub updated_signal: Signal<()>,
    pub data: Shared<IPUpdaterData>,
    pub first_update: Mutex<bool>,
    lan: Condition,
    env: Arc<dyn Env>,
}

impl IPUpdater {
    /// `__init__(model, serial_queue)` (`:33-50`)
    pub fn new(
        model: &Shared<Model>,
        serial_queue: Arc<dyn SerialQueue + Send + Sync>,
        lan: Condition,
        env: Arc<dyn Env>,
    ) -> IPUpdater {
        let data = Arc::new(Mutex::new(IPUpdaterData {
            local_ip: None,
            local_ip6: None,
            is_wireless: false,
            update_ip_on: time(),
            ssid: None,
            mac: None,
            hostname: None,
            username: None,
            digest: None,
        }));
        model.lock().unwrap().ip_updater = Some(data.clone());
        IPUpdater {
            updatable: ThreadedUpdatable::new(THREAD_NAME),
            serial_queue,
            updated_signal: Signal::new(),
            data,
            first_update: Mutex::new(true),
            lan,
            env,
        }
    }

    fn data(&self) -> std::sync::MutexGuard<'_, IPUpdaterData> {
        self.data.lock().unwrap()
    }

    /// `get_mac(card)` (`:52-61`): Pyric returns an error, but in that case, there probably is
    /// no mac to be gotten, so None is the most fitting value to send
    pub fn get_mac(&self, nic: &str) -> Option<String> {
        self.env.macget(nic).ok()
    }

    /// `update_additional_info(ip)` (`:63-100`): Updates the mac address and info about the
    /// network being wireless
    pub fn update_additional_info(&self, ip: Option<&str>) -> Result<(), PyErr> {
        let Some(ip) = ip else {
            return Ok(());
        };
        let nics = self.env.interfaces();

        let mut is_wireless = false;
        let mut mac = None;
        let mut ssid = None;
        for nic in nics {
            // A hack to work around a block for non-wireless cards
            let Ok(ips) = self.env.ifaddrget(&nic) else {
                continue;
            };
            if !ips.iter().any(|known| known == ip) {
                continue;
            }
            mac = self.get_mac(&nic);
            is_wireless = self.env.iswireless(&nic);
            if !is_wireless {
                continue;
            }
            let card_info = match self.env.link_ssid(&nic) {
                Err(_) => continue,
                Ok(None) => continue,
                Ok(Some(card_info)) => card_info,
            };
            // ssid_bytes.decode(): an SSID that is not UTF-8 raises
            ssid = Some(utf8_decode(&card_info)?);
        }

        let hostname = self.env.gethostname();
        let mut data = self.data();
        data.ssid = ssid;
        data.is_wireless = is_wireless;
        data.mac = mac;
        data.hostname = Some(hostname);
        Ok(())
    }

    /// `update()` (`:102-116`): Gets the current local ip. Calls update_ip(), if it changed, or
    /// if it was over X seconds since the last update
    pub fn update_ip_info(&self) -> Result<(), PyErr> {
        let (old_ip, old_ip6) = {
            let data = self.data();
            (data.local_ip.clone(), data.local_ip6.clone())
        };
        self.update_ip()?;
        self.update_ip6();
        let local_ip = self.data().local_ip.clone();
        // LAN.state = CondState(self.data.local_ip is not None)
        let state = if local_ip.is_some() {
            CondState::Ok
        } else {
            CondState::Nok
        };
        self.lan
            .set_state(state)
            .map_err(|e| PyErr::ValueError(e.to_string()))?;

        let local_ip6 = self.data().local_ip6.clone();
        if old_ip != local_ip || old_ip6 != local_ip6 {
            self.update_additional_info(local_ip.as_deref())?;
            self.updated_signal.send(&());
        }
        *self.first_update.lock().unwrap() = false;
        Ok(())
    }

    /// `update_ip()` (`:118-141`): Only updates the IPv4
    ///
    /// On ip change, sends the new one to the printer, so it can be displayed in the printer
    /// support menu.
    ///
    /// Generates a signal on ip change
    pub fn update_ip(&self) -> Result<(), PyErr> {
        self.update_ip_with(&|ip| self.send_ip_to_printer(ip, false, IP_WRITE_TIMEOUT as f64))
    }

    /// [`Self::update_ip`] with its `send_ip_to_printer`: PrusaLink's tests patch it.
    pub fn update_ip_with(
        &self,
        send_ip_to_printer: &dyn Fn(Option<&str>) -> Result<(), PyErr>,
    ) -> Result<(), PyErr> {
        let new_ip = match self.env.get_local_ip() {
            Ok(ip) => Some(ip),
            Err(_) => {
                // log.warning("Failed getting the local IP, are we connected to LAN?")
                self.data().mac = None;
                None
            }
        };

        let changed = self.data().local_ip != new_ip;
        if changed {
            // log.debug("Our IP has changed, or we reconnected. The new one is %s", new_ip)
            self.data().local_ip = new_ip.clone();
            send_ip_to_printer(new_ip.as_deref())?;
        }
        Ok(())
    }

    /// `update_ip6()` (`:143-159`): Looks on what IPv6 we have and updates it if necessary
    pub fn update_ip6(&self) {
        let mut new_ip6 = match self.env.get_local_ip6() {
            Ok(ip) => Some(ip),
            Err(_) => {
                // if self.data.local_ip6 is not None or self.first_update:
                //     log.debug("Failed getting the local IPv6")
                None
            }
        };
        if new_ip6.as_deref().is_some_and(|ip| ip.starts_with("fe80")) {
            new_ip6 = None;
        }
        let mut data = self.data();
        if data.local_ip6 != new_ip6 {
            // log.debug("Our IPv6 has changed, or we reconnected. The new one is %s", new_ip6)
            data.local_ip6 = new_ip6;
        }
    }

    /// `send_ip_to_printer(ip_address=None, reset=False, timeout=IP_WRITE_TIMEOUT)`
    /// (`:161-188`): Uses the M552 gcode, to set the ip for displaying in the printer support
    /// menu
    pub fn send_ip_to_printer(
        &self,
        ip_address: Option<&str>,
        reset: bool,
        timeout: f64,
    ) -> Result<(), PyErr> {
        let known = self.data().local_ip.clone();
        let ip_address = ip_address.map(str::to_owned).or(known);

        let message = match ip_address {
            Some(ip_address) if !reset => format!("M552 P{ip_address}"),
            _ => "M552 P0.0.0.0".to_owned(),
        };
        let instruction = enqueue_instruction(self.serial_queue.as_ref(), &message, false, false)?;

        if timeout > 0.0 {
            let timeout_at = time() + timeout;
            wait_for_instruction(
                instruction.as_ref(),
                &|| self.should_wait(timeout_at),
                None,
                None,
            );
        }
        Ok(())
    }

    /// `lambda: not self.quit_evt.is_set() and time() < timeout_at` (`:186-188`)
    pub fn should_wait(&self, timeout_at: f64) -> bool {
        !self.updatable.quit_evt.is_set() && time() < timeout_at
    }

    /// `proper_stop()` (`:190-195`): Stops the ip updater and resets the IP shown in the support
    /// menu
    pub fn proper_stop(&self) -> Result<(), PyErr> {
        self.send_ip_to_printer(None, true, IP_WRITE_TIMEOUT as f64)?;
        self.updatable.stop();
        Ok(())
    }
}

impl Update for IPUpdater {
    /// `update_interval = IP_UPDATE_INTERVAL` (`:31`)
    fn update_interval(&self) -> f64 {
        IP_UPDATE_INTERVAL as f64
    }

    fn update(&self) -> Result<(), PyErr> {
        self.update_ip_info()
    }
}

#[cfg(test)]
mod tests;
