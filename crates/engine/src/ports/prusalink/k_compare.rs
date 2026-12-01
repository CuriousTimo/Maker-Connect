//! Section K (#258) proved by running PrusaLink: `identical_to_prusalink` runs the same
//! operations through `driver_k.py` (PrusaLink's own `printer_adapter/ip_updater.py`,
//! `171148ce`, with the module calls patched as `tests/test_ip_updater.py` patches them) and
//! through ours (`ip_updater.rs`, the same answers as its [`Env`]), and compares per operation
//! the result or the error, each enqueued message, the signal, the data and `LAN`'s state.
//!
//! **Not covered:** the real addresses and pyric (difference 1 and the not covered list of
//! `ip_updater.rs`); `update_ip_on` (`time()` at construction); the wait of
//! `send_ip_to_printer` on an unconfirmed instruction (`time()` against the timeout: the
//! instructions are confirmed here); `LAN`'s parents (PrusaLink's `PHY`, ours a lone condition).

use std::sync::{Arc, Mutex};

use maker_connect_sdk::conditions::Condition;
use serde_json::{Value, json};

use super::blinker::Receiver;
use super::helpers::SerialQueue;
use super::instruction::Instruction;
use super::ip_updater::{Env, IPUpdater, NetError};
use super::model::Model;
use crate::ports::prusalink::python;

struct Queue(Arc<Mutex<Vec<Value>>>);

impl SerialQueue for Queue {
    fn enqueue_one(&self, instruction: Arc<Instruction>, to_front: bool) {
        self.0.lock().unwrap().push(json!([
            "enqueue",
            instruction.message(),
            to_front,
            instruction.to_checksum
        ]));
        instruction.sent();
        instruction.confirm(false);
    }
    fn enqueue_list(&self, _: Vec<Arc<Instruction>>, _: bool) {
        panic!("ip_updater.py enqueues one at a time");
    }
}

struct Fake {
    env: Value,
    ips: Mutex<Vec<Value>>,
    ip6s: Mutex<Vec<Value>>,
}

fn answer(value: Value) -> Result<String, NetError> {
    match value {
        Value::String(ip) => Ok(ip),
        other => Err(NetError(other[1].as_str().unwrap().to_owned())),
    }
}

impl Fake {
    fn nic(&self, nic: &str) -> &Value {
        &self.env["nics"][nic]
    }
}

impl Env for Fake {
    fn get_local_ip(&self) -> Result<String, NetError> {
        answer(self.ips.lock().unwrap().remove(0))
    }
    fn get_local_ip6(&self) -> Result<String, NetError> {
        answer(self.ip6s.lock().unwrap().remove(0))
    }
    fn gethostname(&self) -> String {
        self.env["hostname"].as_str().unwrap().to_owned()
    }
    fn interfaces(&self) -> Vec<String> {
        // a JSON object keeps its order (serde_json's preserve_order)
        self.env["nics"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect()
    }
    fn ifaddrget(&self, nic: &str) -> Result<Vec<String>, NetError> {
        match &self.nic(nic)["ips"] {
            Value::Array(ips) => Ok(ips.iter().map(|i| i.as_str().unwrap().to_owned()).collect()),
            _ => Err(NetError("x".to_owned())),
        }
    }
    fn macget(&self, nic: &str) -> Result<String, NetError> {
        match self.nic(nic)["mac"].as_str().unwrap() {
            "error" => Err(NetError("x".to_owned())),
            mac => Ok(mac.to_owned()),
        }
    }
    fn iswireless(&self, nic: &str) -> bool {
        self.nic(nic)["wireless"].as_bool().unwrap()
    }
    fn link_ssid(&self, nic: &str) -> Result<Option<Vec<u8>>, NetError> {
        match &self.nic(nic)["link"] {
            Value::Null => Ok(None),
            Value::String(s) if s == "error" => Err(NetError("x".to_owned())),
            Value::String(hex) => Ok(Some(
                (0..hex.len())
                    .step_by(2)
                    .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
                    .collect(),
            )),
            other => panic!("{other}"),
        }
    }
}

fn run(case: &Value) -> Value {
    let log = Arc::new(Mutex::new(Vec::<Value>::new()));
    let env = &case["env"];
    let fake = Fake {
        env: env.clone(),
        ips: Mutex::new(env["ip"].as_array().unwrap().clone()),
        ip6s: Mutex::new(env["ip6"].as_array().unwrap().clone()),
    };
    let lan = Condition::new("Lan", "Eth|WLAN has no IP address", None, None, 1000).unwrap();
    let model = Arc::new(Mutex::new(Model::new()));
    let updater = IPUpdater::new(&model, Arc::new(Queue(log.clone())), lan, Arc::new(fake));
    let updated: Arc<Receiver<()>> = {
        let log = log.clone();
        Arc::new(move |_: &()| log.lock().unwrap().push(json!(["updated"])))
    };
    updater.updated_signal.connect(&updated, false);
    let mut steps = vec![];
    for op in case["ops"].as_array().unwrap() {
        let result = match op[0].as_str().unwrap() {
            "update" => updater.update_ip_info(),
            "send" => updater.send_ip_to_printer(
                op[1].as_str(),
                op[2].as_bool().unwrap(),
                op[3].as_f64().unwrap(),
            ),
            "proper_stop" => updater.proper_stop(),
            "additional" => updater.update_additional_info(op[1].as_str()),
            other => panic!("{other}"),
        };
        let result = result.map_or_else(|e| json!([e.class_name(), e.message()]), |()| Value::Null);
        let mut data = updater.data.lock().unwrap().dict(false);
        data.remove("update_ip_on");
        let entries = std::mem::take(&mut *log.lock().unwrap());
        steps.push(json!([
            result,
            entries,
            data,
            lan.state().name(),
            *updater.first_update.lock().unwrap()
        ]));
    }
    Value::Array(steps)
}

fn hex(text: &[u8]) -> Value {
    json!(text.iter().map(|b| format!("{b:02x}")).collect::<String>())
}

fn cases() -> Vec<Value> {
    let mut cases = vec![];
    let wlan = |ips: Value, wireless: bool, link: Value| json!({"ips": ips, "mac": "aa:bb", "wireless": wireless, "link": link});
    let mut add = |ip: Value, ip6: Value, nics: Value, ops: Value| {
        cases.push(json!({"step": 0.0, "confirm": true,
            "env": {"ip": ip, "ip6": ip6, "hostname": "prusa-mk3", "nics": nics},
            "ops": ops}));
    };
    let err = json!(["error", "no route"]);
    let one = json!({"wlan0": wlan(json!(["10.0.0.5"]), true, hex(b"home"))});
    // the address found, the same again, lost, back; IPv6 kept, link-local, lost
    add(
        json!(["10.0.0.5", "10.0.0.5", err, "10.0.0.6"]),
        json!(["2001:db8::1", "2001:db8::1", "fe80::1", err]),
        one.clone(),
        json!([["update"], ["update"], ["update"], ["update"]]),
    );
    // only the IPv6 changes: the signal and the additional info, no message
    add(
        json!(["10.0.0.5", "10.0.0.5"]),
        json!([err, "2001:db8::2"]),
        one.clone(),
        json!([["update"], ["update"]]),
    );
    // no network at all
    add(
        json!([err, err]),
        json!([err, err]),
        json!({}),
        json!([["update"], ["update"]]),
    );
    // the interfaces: wired, wireless unlinked, link failing, ifaddr failing, mac failing, the
    // address on a second interface, an SSID that is not UTF-8, an empty SSID
    for nics in [
        json!({"eth0": wlan(json!(["10.0.0.5"]), false, json!(null))}),
        json!({"wlan0": wlan(json!(["10.0.0.5"]), true, json!(null))}),
        json!({"wlan0": wlan(json!(["10.0.0.5"]), true, json!("error"))}),
        json!({"lo": wlan(json!("error"), false, json!(null)),
               "wlan0": wlan(json!(["10.0.0.5"]), true, hex(b"net"))}),
        json!({"wlan0": {"ips": ["10.0.0.5"], "mac": "error", "wireless": true,
                         "link": hex(b"net")}}),
        json!({"eth0": wlan(json!(["10.0.0.9"]), false, json!(null)),
               "wlan0": wlan(json!(["10.0.0.5", "10.0.0.7"]), true, hex("caf\u{e9}".as_bytes()))}),
        json!({"wlan0": wlan(json!(["10.0.0.5"]), true, hex(b"\xff\xfe"))}),
        json!({"wlan0": wlan(json!(["10.0.0.5"]), true, hex(b""))}),
        json!({"eth0": wlan(json!(["10.0.0.5"]), false, json!(null)),
               "wlan0": wlan(json!(["10.0.0.5"]), true, hex(b"both"))}),
    ] {
        add(
            json!(["10.0.0.5"]),
            json!([err]),
            nics.clone(),
            json!([["update"], ["additional", null], ["additional", "10.0.0.9"]]),
        );
    }
    // send_ip_to_printer: given, known, reset, unknown; proper_stop
    add(
        json!(["10.0.0.5"]),
        json!([err]),
        one.clone(),
        json!([
            ["send", null, false, 0.0],
            ["send", "1.2.3.4", false, 0.0],
            ["update"],
            ["send", null, false, 0.0],
            ["send", "1.2.3.4", true, 0.0],
            ["send", null, false, 5.0],
            ["proper_stop"]
        ]),
    );
    cases
}

#[test]
fn identical_to_prusalink() {
    let cases = cases();
    let Some(theirs) = python::run(include_str!("driver_k.py"), &json!({ "cases": cases })) else {
        return;
    };
    for (number, (case, their)) in cases.iter().zip(theirs.as_array().unwrap()).enumerate() {
        assert_eq!(their, &run(case), "case {number}: {case}");
    }
}
