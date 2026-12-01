//! PrusaLink's `tests/test_serial_adapter.py` (`171148ce`), test by test: no real port and no
//! threads. `MagicMock`s are the fakes below; a `patch.object(module, ...)` is a [`Fake`] field.
//!
//! **Not covered:** `test_read_continually_undecodable_line` (`:352-366`): `decode_line` never
//! raises (module doc).

use std::collections::VecDeque;
use std::sync::atomic::AtomicUsize;

use maker_connect_sdk::conditions::{CondState, Condition};

use super::*;

/// An open serial port answering with lines: `open_serial(lines)` (`:34-40`).
#[derive(Default)]
struct FakeSerial {
    open: AtomicBool,
    lines: Mutex<VecDeque<Result<Vec<u8>, PyErr>>>,
    writes: Mutex<Vec<Vec<u8>>>,
    write_error: Mutex<Option<PyErr>>,
    readlines: AtomicUsize,
    closes: AtomicUsize,
    dtr: Mutex<Vec<bool>>,
    on_readline: Mutex<Option<Box<dyn Fn(usize) + Send>>>,
}

impl FakeSerial {
    fn open(lines: &[&str]) -> Arc<FakeSerial> {
        let serial = FakeSerial::default();
        serial.open.store(true, Ordering::SeqCst);
        let mut queue: VecDeque<_> = lines
            .iter()
            .map(|line| Ok(format!("{line}\n").into_bytes()))
            .collect();
        queue.push_back(Ok(vec![]));
        *serial.lines.lock().unwrap() = queue;
        Arc::new(serial)
    }

    fn closed() -> Arc<FakeSerial> {
        Arc::new(FakeSerial::default())
    }
}

impl SerialPort for FakeSerial {
    fn write(&self, data: &[u8]) -> Result<usize, PyErr> {
        if let Some(error) = self.write_error.lock().unwrap().clone() {
            return Err(error);
        }
        self.writes.lock().unwrap().push(data.to_vec());
        Ok(data.len())
    }

    fn readline(&self) -> Result<Vec<u8>, PyErr> {
        let count = self.readlines.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some(hook) = self.on_readline.lock().unwrap().as_ref() {
            hook(count);
        }
        self.lines
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Ok(b"ok\n".to_vec()))
    }

    fn is_open(&self) -> bool {
        self.open.load(Ordering::SeqCst)
    }

    fn close(&self) {
        self.closes.fetch_add(1, Ordering::SeqCst);
    }

    fn set_dtr(&self, value: bool) -> Result<(), PyErr> {
        self.dtr.lock().unwrap().push(value);
        Ok(())
    }
}

/// A thread that is a `MagicMock`: started and joined are counted; it runs its target on
/// `start` only when the `reopen` fixture says so (`:201-204`).
struct FakeThread {
    run: bool,
    target: Mutex<Option<Target>>,
    starts: Arc<AtomicUsize>,
    joins: Arc<AtomicUsize>,
}

impl PyThread for FakeThread {
    fn start(&self) -> Result<(), RuntimeError> {
        self.starts.fetch_add(1, Ordering::SeqCst);
        if self.run {
            if let Some(target) = self.target.lock().unwrap().take() {
                target();
            }
        }
        Ok(())
    }

    fn join(&self) -> Result<(), RuntimeError> {
        self.joins.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

type Opener = Box<dyn Fn(&str) -> Result<Arc<dyn SerialPort>, PyErr> + Send + Sync>;

/// The patched module names.
#[derive(Default)]
struct Fake {
    run_threads: AtomicBool,
    thread_starts: Arc<AtomicUsize>,
    thread_joins: Arc<AtomicUsize>,
    serial: Mutex<Option<Opener>>,
    sleeps: Mutex<Vec<f64>>,
    times: Mutex<VecDeque<f64>>,
    globs: Mutex<VecDeque<Vec<String>>>,
    realpath: Mutex<Option<String>>,
    readlink: Mutex<Option<Result<String, PyErr>>>,
    resolve: Mutex<Option<PathBuf>>,
    usb_printers: Mutex<Vec<PrinterDevice>>,
    wiringpi: Mutex<Option<Arc<FakeWiringPi>>>,
}

impl Env for Fake {
    fn serial(&self, port: &str, _: i64, _: i64) -> Result<Arc<dyn SerialPort>, PyErr> {
        match self.serial.lock().unwrap().as_ref() {
            Some(open) => open(port),
            None => Ok(FakeSerial::open(&[])),
        }
    }

    fn thread(&self, target: Target, _: &'static str) -> Box<dyn PyThread> {
        Box::new(FakeThread {
            run: self.run_threads.load(Ordering::SeqCst),
            target: Mutex::new(Some(target)),
            starts: self.thread_starts.clone(),
            joins: self.thread_joins.clone(),
        })
    }

    fn sleep(&self, seconds: f64) {
        self.sleeps.lock().unwrap().push(seconds);
    }

    fn time(&self) -> f64 {
        self.times.lock().unwrap().pop_front().unwrap_or(0.0)
    }

    fn glob(&self, _: &str) -> Vec<String> {
        self.globs.lock().unwrap().pop_front().unwrap_or_default()
    }

    fn realpath(&self, path: &str) -> String {
        self.realpath
            .lock()
            .unwrap()
            .clone()
            .unwrap_or_else(|| path.to_owned())
    }

    fn readlink(&self, _: &str) -> Result<String, PyErr> {
        self.readlink
            .lock()
            .unwrap()
            .clone()
            .unwrap_or_else(|| Ok(String::new()))
    }

    fn resolve(&self, path: &Path) -> PathBuf {
        self.resolve
            .lock()
            .unwrap()
            .clone()
            .unwrap_or_else(|| path.to_path_buf())
    }

    fn get_usb_printers(&self) -> Result<Vec<PrinterDevice>, PyErr> {
        Ok(self.usb_printers.lock().unwrap().clone())
    }

    fn wiringpi(&self) -> Option<Box<dyn WiringPi>> {
        self.wiringpi
            .lock()
            .unwrap()
            .clone()
            .map(|pi| Box::new(pi) as Box<dyn WiringPi>)
    }
}

#[derive(Default)]
struct FakeWiringPi {
    calls: Mutex<Vec<String>>,
}

impl WiringPi for Arc<FakeWiringPi> {
    fn wiring_pi_setup_gpio(&self) {
        self.calls
            .lock()
            .unwrap()
            .push("wiringPiSetupGpio()".to_owned());
    }
    fn pin_mode(&self, pin: i64, mode: PinMode) {
        self.calls
            .lock()
            .unwrap()
            .push(format!("pinMode({pin}, {mode:?})"));
    }
    fn digital_write(&self, pin: i64, value: Level) {
        self.calls
            .lock()
            .unwrap()
            .push(format!("digitalWrite({pin}, {value:?})"));
    }
}

/// A parser that records `decide`.
#[derive(Default)]
struct Parser {
    lines: Mutex<Vec<String>>,
}

impl Decide for Parser {
    fn decide(&self, line: &str) {
        self.lines.lock().unwrap().push(line.to_owned());
    }
}

/// `SERIAL`: a condition of its own, not OK (`serial_condition.__bool__.return_value = False`).
fn serial_condition() -> Condition {
    Condition::new("Port", "Serial device does not exist", None, None, 0).unwrap()
}

struct Adapter {
    adapter: Arc<SerialAdapter>,
    env: Arc<Fake>,
    parser: Arc<Parser>,
    condition: Condition,
}

/// The `adapter` fixture (`:20-31`): the adapter without its reading thread.
fn adapter_with(env: Fake, configured_port: &str) -> Adapter {
    let env = Arc::new(env);
    let parser = Arc::new(Parser::default());
    let condition = serial_condition();
    let model = Arc::new(Mutex::new(Model::new()));
    let adapter = SerialAdapter::new(
        env.clone(),
        parser.clone(),
        &model,
        condition,
        configured_port,
        115200,
        2,
        true,
    )
    .unwrap();
    Adapter {
        adapter,
        env,
        parser,
        condition,
    }
}

fn adapter() -> Adapter {
    adapter_with(Fake::default(), "auto")
}

fn port(path: &str, is_rpi_port: bool) -> Shared<Port> {
    Arc::new(Mutex::new(Port {
        path: path.to_owned(),
        is_rpi_port,
        ..Port::default()
    }))
}

// --- helpers ---

/// None is not open (`:45-49`)
#[test]
fn test_is_open() {
    assert!(!SerialAdapter::is_open(None));
    let closed: Arc<dyn SerialPort> = FakeSerial::closed();
    assert!(!SerialAdapter::is_open(Some(&closed)));
    let open: Arc<dyn SerialPort> = FakeSerial::open(&[]);
    assert!(SerialAdapter::is_open(Some(&open)));
}

/// Only the Einsy UART is the RPi port (`:52-66`)
#[test]
fn test_is_rpi_port() {
    let env = Fake::default();
    assert!(!SerialAdapter::is_rpi_port(&env, "/dev/ttyACM0"));

    *env.readlink.lock().unwrap() = Some(Ok("../../devices/x".to_owned()));
    *env.resolve.lock().unwrap() = Some(PathBuf::from(
        "/sys/devices/platform/soc/3f201000.serial/tty/ttyAMA0",
    ));
    assert!(SerialAdapter::is_rpi_port(&env, "/dev/ttyAMA0"));

    *env.resolve.lock().unwrap() = Some(PathBuf::from("/sys/devices/usb/ttyAMA0"));
    assert!(!SerialAdapter::is_rpi_port(&env, "/dev/ttyAMA0"));

    *env.readlink.lock().unwrap() = Some(Err(PyErr::Other("OSError", String::new())));
    assert!(!SerialAdapter::is_rpi_port(&env, "/dev/ttyAMA0"));
}

/// The reading thread is started (`:69-73`)
#[test]
fn test_initial_state() {
    let a = adapter();
    assert!(a.adapter.data.lock().unwrap().using_port.is_none());
    assert!(a.adapter.running());
    assert_eq!(a.env.thread_starts.load(Ordering::SeqCst), 1);
}

// --- port info ---

/// Asks the fake printer on the port, returns the port (`:78-84`)
fn get_info(env: &Fake, lines: &[&str]) -> (Port, Arc<FakeSerial>) {
    let port_adapter = PortAdapter::new(port("/dev/ttyACM0", false));
    let serial = FakeSerial::open(lines);
    *port_adapter.serial.lock().unwrap() = Some(serial.clone());
    SerialAdapter::get_info(env, &port_adapter).unwrap();
    let port = port_adapter.port.lock().unwrap().clone();
    (port, serial)
}

/// Type and firmware make the port usable (`:87-92`)
#[test]
fn test_get_info_usable() {
    let (port, serial) = get_info(&Fake::default(), &["300", "3.14.0-1234"]);
    assert!(port.usable);
    assert_eq!(port.description, "Prusa I3MK3 - FW: 3.14.0-1234");
    assert_eq!(
        *serial.writes.lock().unwrap(),
        vec![b"PRUSA Fir\nM862.2 Q\n".to_vec()]
    );
}

/// Everything else describes the problem (`:95-110`). The test patches `BUSY_REGEX` to match
/// any line with "busy"; ours runs the real patterns, so its "busy: processing" case is the
/// real `echo:busy: processing`.
#[test]
fn test_get_info_unusable() {
    for (lines, text) in [
        (vec!["123"], "The printer is not supported"),
        (vec!["echo:busy: processing"], "The printer is busy"),
        (vec![], "A printer did not answer in time"),
        (vec!["3.14.0-1234"], "A printer did not answer in time"),
    ] {
        let (port, _) = get_info(&Fake::default(), &lines);
        assert!(!port.usable, "{lines:?}");
        assert_eq!(port.description, text, "{lines:?}");
    }
}

/// A chatty printer, which never says anything useful, is not awaited (`:113-119`)
#[test]
fn test_get_info_gives_up_after_the_deadline() {
    let env = Fake::default();
    *env.times.lock().unwrap() = VecDeque::from([0.0, 1.0, 6.0]);
    let (port, serial) = get_info(&env, &["noise", "noise", "noise"]);
    assert!(!port.usable);
    assert_eq!(port.description, "A printer did not answer in time");
    // PrusaLink's test counts 2: its `time` mock also gives up the loop one line earlier,
    // there the walrus reads the line before `time()` is asked; so do we: the second line is
    // read, then `time()` says 6.
    assert_eq!(serial.readlines.load(Ordering::SeqCst), 2);
}

/// The printer wants attention (`:122-127`)
#[test]
fn test_get_info_attention() {
    let (port, _) = get_info(&Fake::default(), &["echo:busy: paused for user"]);
    assert_eq!(port.description, "The printer wants user attention");
}

/// Serial is required (`:130-134`)
#[test]
fn test_get_info_without_serial() {
    let port_adapter = PortAdapter::new(port("/dev/x", false));
    let error = SerialAdapter::get_info(&Fake::default(), &port_adapter).unwrap_err();
    assert_eq!(error.class_name(), "SerialException");
}

// --- detection ---

/// The USB port is given time to boot (`:139-150`)
#[test]
fn test_detect_usb_port() {
    let env = Fake::default();
    let opened = FakeSerial::open(&["300", "3.14.0-1234"]);
    let given = opened.clone();
    *env.serial.lock().unwrap() = Some(Box::new(move |_| Ok(given.clone() as Arc<dyn SerialPort>)));
    let port_adapter = PortAdapter::new(port("/dev/ttyACM0", false));
    SerialAdapter::detect(&env, &port_adapter).unwrap();
    assert_eq!(*env.sleeps.lock().unwrap(), vec![8.0]);
    assert!(Arc::ptr_eq(
        &(port_adapter.serial().unwrap()),
        &(opened as Arc<dyn SerialPort>)
    ));
    assert!(port_adapter.port.lock().unwrap().checked);
}

/// The UART of the Einsy needs no boot wait (`:153-161`)
#[test]
fn test_detect_rpi_port_does_not_wait() {
    let env = Fake::default();
    let port_adapter = PortAdapter::new(port("/dev/ttyAMA0", true));
    SerialAdapter::detect(&env, &port_adapter).unwrap();
    assert!(env.sleeps.lock().unwrap().is_empty());
}

/// The failure to open is described (`:164-171`)
#[test]
fn test_detect_failure() {
    let env = Fake::default();
    *env.serial.lock().unwrap() = Some(Box::new(|_| Err(serial_exception("bad"))));
    let port_adapter = PortAdapter::new(port("/dev/ttyACM0", false));
    SerialAdapter::detect(&env, &port_adapter).unwrap();
    let port = port_adapter.port.lock().unwrap();
    assert!(port.description.contains("Failed to open"));
    assert_eq!(
        port.description,
        "Failed to open. Is a printer connected to this port? Error: bad"
    );
    assert!(port.checked);
}

/// The already open port is closed when the detection fails (`:174-182`): `_get_info` raising
/// `OSError` is the serial's `write` raising it.
#[test]
fn test_detect_closes_the_port_on_failure() {
    let env = Fake::default();
    let serial = FakeSerial::open(&[]);
    *serial.write_error.lock().unwrap() = Some(PyErr::Other("OSError", String::new()));
    let given = serial.clone();
    *env.serial.lock().unwrap() = Some(Box::new(move |_| Ok(given.clone() as Arc<dyn SerialPort>)));
    let port_adapter = PortAdapter::new(port("/dev/ttyACM0", true));
    SerialAdapter::detect(&env, &port_adapter).unwrap();
    assert_eq!(serial.closes.load(Ordering::SeqCst), 1);
}

// --- reopening ---

/// `fake_detect(usable_paths)` (`:187-192`) as the serial each port opens: a usable path's
/// printer answers its type and firmware.
fn fake_detect(env: &Fake, usable_paths: &'static [&'static str]) {
    *env.serial.lock().unwrap() = Some(Box::new(move |path| {
        let lines: &[&str] = if usable_paths.contains(&path) {
            &["300", "3.14.0-1234"]
        } else {
            &[]
        };
        Ok(FakeSerial::open(lines) as Arc<dyn SerialPort>)
    }));
}

/// The `reopen` fixture (`:195-208`): from now on threads run at once; no USB printers, no RPi
/// port.
fn reopen(configured_port: &str) -> Adapter {
    let a = adapter_with(Fake::default(), configured_port);
    a.env.run_threads.store(true, Ordering::SeqCst);
    a
}

/// Of the usable ports the first is used, others are closed (`:211-224`)
#[test]
fn test_reopen_auto_picks_the_first_usable() {
    let a = reopen("auto");
    *a.env.globs.lock().unwrap() = VecDeque::from([
        vec![],
        vec!["/dev/ttyACM0".to_owned(), "/dev/ttyACM1".to_owned()],
        vec![],
    ]);
    fake_detect(&a.env, &["/dev/ttyACM0", "/dev/ttyACM1"]);
    let adapter = &a.adapter;
    assert!(adapter.reopen().unwrap());
    let data = adapter.data.lock().unwrap();
    let using_port = data.using_port.as_ref().unwrap().lock().unwrap();
    assert_eq!(using_port.path, "/dev/ttyACM0");
    assert!(using_port.selected);
    assert_eq!(data.ports.len(), 2);
    assert!(adapter.serial().is_some());
}

/// The symlink is resolved, the USB serial number is added (`:227-238`)
#[test]
fn test_reopen_configured_port_with_serial_number() {
    let a = reopen("/dev/ttyPRINTER1");
    *a.env.realpath.lock().unwrap() = Some("/dev/ttyACM3".to_owned());
    *a.env.usb_printers.lock().unwrap() = vec![PrinterDevice {
        vendor_id: String::new(),
        model_id: String::new(),
        serial_number: "CZPX1".to_owned(),
        path: "/dev/ttyACM3".to_owned(),
    }];
    fake_detect(&a.env, &["/dev/ttyACM3"]);
    assert!(a.adapter.reopen().unwrap());
    let data = a.adapter.data.lock().unwrap();
    let using_port = data.using_port.as_ref().unwrap().lock().unwrap();
    assert_eq!(using_port.sn.as_deref(), Some("CZPX1"));
}

/// No usable port (`:241-249`)
#[test]
fn test_reopen_nothing_usable() {
    let a = reopen("/dev/ttyACM9");
    *a.env.realpath.lock().unwrap() = Some("/dev/ttyACM9".to_owned());
    fake_detect(&a.env, &[]);
    assert!(!a.adapter.reopen().unwrap());
    assert!(a.adapter.data.lock().unwrap().using_port.is_none());
}

/// Only an open serial is closed (`:252-257`)
#[test]
fn test_close() {
    let a = adapter();
    a.adapter.close();
    let serial = FakeSerial::open(&[]);
    a.adapter.set_serial(Some(serial.clone()));
    a.adapter.close();
    assert_eq!(serial.closes.load(Ordering::SeqCst), 1);
}

// --- renewing the connection ---

/// A successful start announces the working serial (`:262-270`)
#[test]
fn test_renew_on_start() {
    let a = adapter();
    let renewed = Arc::new(AtomicUsize::new(0));
    let count = renewed.clone();
    let receiver: Arc<crate::ports::prusalink::blinker::Receiver<()>> = Arc::new(move |_: &()| {
        count.fetch_add(1, Ordering::SeqCst);
    });
    a.adapter.renewed_signal.connect(&receiver, false);
    a.adapter
        .renew_serial_connection_with(true, &|| Ok(true))
        .unwrap();
    assert_eq!(renewed.load(Ordering::SeqCst), 1);
    assert_eq!(a.condition.state(), CondState::Ok);
    assert_eq!(a.adapter.data.lock().unwrap().resets_enabled, None);
}

fn count_failed(
    adapter: &SerialAdapter,
) -> (
    Arc<AtomicUsize>,
    Arc<crate::ports::prusalink::blinker::Receiver<()>>,
) {
    let failed = Arc::new(AtomicUsize::new(0));
    let count = failed.clone();
    let receiver: Arc<crate::ports::prusalink::blinker::Receiver<()>> = Arc::new(move |_: &()| {
        count.fetch_add(1, Ordering::SeqCst);
    });
    adapter.failed_signal.connect(&receiver, false);
    (failed, receiver)
}

/// The failure is announced, then the port is tried again (`:273-281`)
#[test]
fn test_renew_retries_until_it_works() {
    let a = adapter();
    let (failed, _receiver) = count_failed(&a.adapter);
    let attempts = Mutex::new(VecDeque::from([false, true]));
    a.adapter
        .renew_serial_connection_with(false, &|| Ok(attempts.lock().unwrap().pop_front().unwrap()))
        .unwrap();
    assert_eq!(
        *a.env.sleeps.lock().unwrap(),
        vec![SERIAL_REOPEN_TIMEOUT as f64]
    );
    assert_eq!(failed.load(Ordering::SeqCst), 2); // announced before each attempt
}

/// Nothing is done during a shutdown (`:284-289`)
#[test]
fn test_renew_stops_when_not_running() {
    let a = adapter();
    a.adapter.set_running(false);
    let reopened = AtomicUsize::new(0);
    a.adapter
        .renew_serial_connection_with(false, &|| {
            reopened.fetch_add(1, Ordering::SeqCst);
            Ok(true)
        })
        .unwrap();
    assert_eq!(reopened.load(Ordering::SeqCst), 0);
}

/// Reconnecting an open port is a bug (`:292-296`)
#[test]
fn test_renew_refuses_to_reconnect_open_serial() {
    let a = adapter();
    a.adapter.set_serial(Some(FakeSerial::open(&[])));
    let error = a
        .adapter
        .renew_serial_connection_with(false, &|| Ok(true))
        .unwrap_err();
    assert_eq!(error.class_name(), "RuntimeError");
}

/// The failure is announced first, the reopening waits for the panic (`:299-317`): the test's
/// mocked `wait` is the real event, unblocked from another thread.
#[test]
fn test_renew_after_power_panic() {
    let a = adapter();
    let (failed, _receiver) = count_failed(&a.adapter);
    a.adapter.power_panic_observed();
    let unblocker = a.adapter.clone();
    let thread = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        unblocker.power_panic_unblock();
    });
    a.adapter
        .renew_serial_connection_with(false, &|| Ok(true))
        .unwrap();
    thread.join().unwrap();
    assert_eq!(failed.load(Ordering::SeqCst), 2); // once for the panic, once for the retry
}

// --- reading ---

/// Lines are passed to the parser until stopped (`:322-334`)
#[test]
fn test_read_continually() {
    let a = adapter();
    let serial = FakeSerial::open(&[]);
    serial.lines.lock().unwrap().clear();
    let stopper = a.adapter.clone();
    *serial.on_readline.lock().unwrap() = Some(Box::new(move |count| {
        if count > 2 {
            stopper.set_running(false);
        }
    }));
    a.adapter.set_serial(Some(serial));
    a.adapter.read_continually_with(&|_| Ok(())).unwrap();
    assert_eq!(a.parser.lines.lock().unwrap()[0], "ok");
}

/// A failing read closes and renews the connection (`:337-349`)
#[test]
fn test_read_continually_reconnects() {
    let a = adapter();
    let serial = FakeSerial::open(&[]);
    *serial.lines.lock().unwrap() = VecDeque::from([Err(serial_exception("gone"))]);
    a.adapter.set_serial(Some(serial));
    let renewals = Mutex::new(vec![]);
    a.adapter
        .read_continually_with(&|starting| {
            renewals.lock().unwrap().push(starting);
            a.adapter.set_running(starting);
            Ok(())
        })
        .unwrap();
    assert_eq!(*renewals.lock().unwrap(), vec![true, false]);
}

/// The panic forces the reconnection (`:369-381`)
#[test]
fn test_read_continually_after_power_panic() {
    let a = adapter();
    a.adapter.set_serial(Some(FakeSerial::open(&[])));
    a.adapter.power_panic_observed();
    let renewals = Mutex::new(vec![]);
    a.adapter
        .read_continually_with(&|starting| {
            renewals.lock().unwrap().push(starting);
            a.adapter.set_running(starting);
            Ok(())
        })
        .unwrap();
    assert_eq!(*renewals.lock().unwrap(), vec![true, false]);
}

// --- writing ---

/// The data go to the open serial (`:386-390`)
#[test]
fn test_write() {
    let a = adapter();
    let serial = FakeSerial::open(&[]);
    a.adapter.set_serial(Some(serial.clone()));
    a.adapter.write(b"G28\n").unwrap();
    assert_eq!(*serial.writes.lock().unwrap(), vec![b"G28\n".to_vec()]);
}

/// Nothing to write to (`:393-395`)
#[test]
fn test_write_without_serial() {
    adapter().adapter.write(b"G28\n").unwrap();
}

/// The failing write closes the port and raises (`:398-404`)
#[test]
fn test_write_failure() {
    let a = adapter();
    let serial = FakeSerial::open(&[]);
    *serial.write_error.lock().unwrap() = Some(PyErr::Other("OSError", String::new()));
    a.adapter.set_serial(Some(serial.clone()));
    let error = a.adapter.write(b"G28\n").unwrap_err();
    assert_eq!(error.class_name(), "SerialException");
    assert_eq!(serial.closes.load(Ordering::SeqCst), 1);
}

/// Resets are toggled by magic comments, only when needed (`:407-423`)
#[test]
fn test_dtr_resets() {
    type Method = fn(&SerialAdapter) -> Result<(), PyErr>;
    let cases: [(Method, &[u8], bool); 2] = [
        (SerialAdapter::disable_dtr_resets, b"\n;C32u2_RMD\n", false),
        (SerialAdapter::enable_dtr_resets, b"\n;C32u2_RME\n", true),
    ];
    for (method, message, known) in cases {
        let a = adapter();
        let serial = FakeSerial::open(&[]);
        a.adapter.set_serial(Some(serial.clone()));
        method(&a.adapter).unwrap();
        assert_eq!(*serial.writes.lock().unwrap(), vec![message.to_vec()]);
        serial.writes.lock().unwrap().clear();
        a.adapter.data.lock().unwrap().resets_enabled = Some(known);
        method(&a.adapter).unwrap();
        assert!(serial.writes.lock().unwrap().is_empty());
        {
            let mut data = a.adapter.data.lock().unwrap();
            data.resets_enabled = None;
            data.reset_disabling = false;
        }
        method(&a.adapter).unwrap();
        assert!(serial.writes.lock().unwrap().is_empty());
    }
}

// --- resets ---

/// Nothing to reset (`:428-430`)
#[test]
fn test_reset_without_serial() {
    adapter().adapter.reset_client().unwrap();
}

/// DTR is pulsed (`:433-440`)
#[test]
fn test_reset_over_usb() {
    let a = adapter();
    let serial = FakeSerial::open(&[]);
    a.adapter.set_serial(Some(serial.clone()));
    a.adapter.data.lock().unwrap().using_port = Some(port("/dev/ttyACM0", false));
    a.adapter.reset_client().unwrap();
    assert_eq!(*serial.dtr.lock().unwrap(), vec![false, true]);
    assert_eq!(
        *a.env.sleeps.lock().unwrap(),
        vec![PRINTER_BOOT_WAIT as f64]
    );
}

/// The Einsy port is reset by the GPIO pin (`:443-449`)
#[test]
fn test_reset_over_pins() {
    let env = Fake::default();
    let wiringpi = Arc::new(FakeWiringPi::default());
    *env.wiringpi.lock().unwrap() = Some(wiringpi.clone());
    let a = adapter_with(env, "auto");
    let serial = FakeSerial::open(&[]);
    a.adapter.set_serial(Some(serial.clone()));
    a.adapter.data.lock().unwrap().using_port = Some(port("/dev/ttyAMA0", true));
    a.adapter.reset_client().unwrap();
    assert!(!wiringpi.calls.lock().unwrap().is_empty());
    assert!(serial.dtr.lock().unwrap().is_empty());
}

/// Without the library nothing is done (`:452-455`)
#[test]
fn test_reset_pi_without_wiringpi() {
    adapter().adapter.reset_pi();
}

/// The pin is pulled low (`:458-468`)
#[test]
fn test_reset_pi() {
    let env = Fake::default();
    let wiringpi = Arc::new(FakeWiringPi::default());
    *env.wiringpi.lock().unwrap() = Some(wiringpi.clone());
    let a = adapter_with(env, "auto");
    a.adapter.reset_pi();
    let calls = wiringpi.calls.lock().unwrap();
    assert_eq!(
        calls
            .iter()
            .filter(|c| c.starts_with("pinMode"))
            .collect::<Vec<_>>(),
        vec![&format!("pinMode({RESET_PIN}, Output)")]
    );
    assert_eq!(
        calls.last().unwrap(),
        &format!("digitalWrite({RESET_PIN}, Low)")
    );
}

// --- stop ---

/// The component stops and the port closes (`:473-480`)
#[test]
fn test_stop() {
    let a = adapter();
    let serial = FakeSerial::open(&[]);
    a.adapter.set_serial(Some(serial.clone()));
    a.adapter.stop();
    assert!(!a.adapter.running());
    assert_eq!(serial.closes.load(Ordering::SeqCst), 1);
    a.adapter.wait_stopped().unwrap();
    assert_eq!(a.env.thread_joins.load(Ordering::SeqCst), 1);
}

/// The flag blocks and unblocks the reconnection (`:483-488`)
#[test]
fn test_power_panic_flags() {
    let a = adapter();
    a.adapter.power_panic_observed();
    assert!(!a.adapter.power_panic_unblocked());
    a.adapter.power_panic_unblock();
    assert!(a.adapter.power_panic_unblocked());
}
