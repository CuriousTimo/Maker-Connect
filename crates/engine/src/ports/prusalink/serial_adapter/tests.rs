//! PrusaLink's `tests/test_serial_adapter.py` (`171148ce`), test by test: no real port and no
//! threads. `MagicMock`s are the fakes below; a `patch.object(module, ...)` is a [`Fake`] field.
//!
//! **Not covered:** `test_read_continually_undecodable_line` (`:352-366`): `decode_line` never
//! raises (module doc).
//!
//! Section D's proof against PrusaLink itself is `compare::identical_to_prusalink` (at the end,
//! with `driver_serial_adapter.py`); it compares when `PRUSALINK_PYTHON` is there (the Linux
//! container of `scripts/linux-test.sh`).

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

/// Section D proved by running PrusaLink: `identical_to_prusalink` sends the same cases through
/// `driver_serial_adapter.py` (PrusaLink's own `SerialAdapter` with the module names its tests
/// patch, answered from the case's world) and through ours with a [`World`] `Env`, and compares,
/// after each operation, the error, the log (ports opened, bytes written, lines read, closes,
/// DTR, sleeps, threads, signals, lines decided, `wiringpi` calls) and the state (the ports, the
/// port in use, the reset flags, the open serial, `running`, `SERIAL`).
mod compare {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, Weak};

    use maker_connect_sdk::conditions::Condition;
    use serde_json::{Value, json};

    use super::super::*;
    use crate::ports::prusalink::model::Model;
    use crate::ports::prusalink::python;

    type Log = Arc<Mutex<Vec<Value>>>;

    fn push(log: &Log, entry: Value) {
        log.lock().unwrap().push(entry);
    }

    fn latin1(bytes: &[u8]) -> String {
        bytes.iter().map(|&b| b as char).collect()
    }

    /// A port of the world: `FakeSerial` of the driver.
    struct WorldSerial {
        path: String,
        lines: Mutex<Vec<Value>>,
        write_error: Option<String>,
        open: AtomicBool,
        log: Log,
        clock: Arc<Mutex<f64>>,
        tick: f64,
        adapter: Arc<Mutex<Weak<SerialAdapter>>>,
    }

    impl SerialPort for WorldSerial {
        fn write(&self, data: &[u8]) -> Result<usize, PyErr> {
            if let Some(message) = &self.write_error {
                return Err(PyErr::Other("OSError", message.clone()));
            }
            push(&self.log, json!(["write", self.path, latin1(data)]));
            Ok(data.len())
        }

        fn readline(&self) -> Result<Vec<u8>, PyErr> {
            push(&self.log, json!(["readline", self.path]));
            *self.clock.lock().unwrap() += self.tick;
            let mut lines = self.lines.lock().unwrap();
            if lines.is_empty() {
                if let Some(adapter) = self.adapter.lock().unwrap().upgrade() {
                    adapter.set_running(false);
                }
                return Ok(vec![]);
            }
            let line = lines.remove(0);
            if let Some(class) = line.get("error").and_then(Value::as_str) {
                let class = if class == "OSError" {
                    "OSError"
                } else {
                    "SerialException"
                };
                return Err(PyErr::Other(
                    class,
                    line["message"].as_str().unwrap().to_owned(),
                ));
            }
            Ok(line
                .as_str()
                .unwrap()
                .chars()
                .map(|c| c as u32 as u8)
                .collect())
        }

        fn is_open(&self) -> bool {
            self.open.load(Ordering::SeqCst)
        }

        fn close(&self) {
            push(&self.log, json!(["close", self.path]));
            self.open.store(false, Ordering::SeqCst);
        }

        fn set_dtr(&self, value: bool) -> Result<(), PyErr> {
            push(&self.log, json!(["dtr", self.path, value]));
            Ok(())
        }
    }

    /// `Thread` of the driver: logged; a port detector runs at its start.
    struct WorldThread {
        name: &'static str,
        target: Mutex<Option<Target>>,
        log: Log,
    }

    impl PyThread for WorldThread {
        fn start(&self) -> Result<(), RuntimeError> {
            push(&self.log, json!(["start", self.name]));
            if self.name == "port_detector"
                && let Some(target) = self.target.lock().unwrap().take()
            {
                target();
            }
            Ok(())
        }

        fn join(&self) -> Result<(), RuntimeError> {
            push(&self.log, json!(["join", self.name]));
            Ok(())
        }
    }

    struct WorldPi(Log);

    impl WiringPi for WorldPi {
        fn wiring_pi_setup_gpio(&self) {
            push(&self.0, json!(["wiringpi", "setup_gpio"]));
        }
        fn pin_mode(&self, pin: i64, mode: PinMode) {
            assert_eq!(mode, PinMode::Output);
            push(&self.0, json!(["wiringpi", "pin_mode", pin, "OUTPUT"]));
        }
        fn digital_write(&self, pin: i64, value: Level) {
            let value = if value == Level::High { "HIGH" } else { "LOW" };
            push(&self.0, json!(["wiringpi", "digital_write", pin, value]));
        }
    }

    /// The case's world as the module names the driver patches.
    struct World {
        world: Value,
        log: Log,
        clock: Arc<Mutex<f64>>,
        adapter: Arc<Mutex<Weak<SerialAdapter>>>,
        opened: Mutex<Vec<Arc<WorldSerial>>>,
    }

    impl Env for World {
        fn serial(
            &self,
            port: &str,
            baudrate: i64,
            timeout: i64,
        ) -> Result<Arc<dyn SerialPort>, PyErr> {
            push(&self.log, json!(["open", port, baudrate, timeout]));
            let spec = &self.world["serials"][port];
            if let Some(message) = spec["open_error"].as_str() {
                return Err(PyErr::Other("SerialException", message.to_owned()));
            }
            let serial = Arc::new(WorldSerial {
                path: port.to_owned(),
                lines: Mutex::new(spec["lines"].as_array().cloned().unwrap_or_default()),
                write_error: spec["write_error"].as_str().map(str::to_owned),
                open: AtomicBool::new(true),
                log: self.log.clone(),
                clock: self.clock.clone(),
                tick: self.world["tick"].as_f64().unwrap_or(0.0),
                adapter: self.adapter.clone(),
            });
            self.opened.lock().unwrap().push(serial.clone());
            Ok(serial)
        }

        fn thread(&self, target: Target, name: &'static str) -> Box<dyn PyThread> {
            push(&self.log, json!(["thread", name, true]));
            Box::new(WorldThread {
                name,
                target: Mutex::new(Some(target)),
                log: self.log.clone(),
            })
        }

        fn sleep(&self, seconds: f64) {
            push(&self.log, json!(["sleep", seconds]));
        }

        fn time(&self) -> f64 {
            *self.clock.lock().unwrap()
        }

        fn glob(&self, pattern: &str) -> Vec<String> {
            self.world["globs"][pattern]
                .as_array()
                .map(|paths| {
                    paths
                        .iter()
                        .map(|p| p.as_str().unwrap().to_owned())
                        .collect()
                })
                .unwrap_or_default()
        }

        fn realpath(&self, path: &str) -> String {
            self.world["realpath"][path]
                .as_str()
                .unwrap_or(path)
                .to_owned()
        }

        fn readlink(&self, path: &str) -> Result<String, PyErr> {
            match self.world["readlink"][path].as_str() {
                Some(link) => Ok(link.to_owned()),
                None => Err(PyErr::Other(
                    "FileNotFoundError",
                    "[Errno 2] No such file or directory".to_owned(),
                )),
            }
        }

        fn resolve(&self, path: &Path) -> PathBuf {
            let text = path.to_string_lossy().into_owned();
            PathBuf::from(self.world["resolve"][&text].as_str().unwrap_or(&text))
        }

        fn get_usb_printers(&self) -> Result<Vec<PrinterDevice>, PyErr> {
            Ok(self.world["usb"]
                .as_array()
                .unwrap()
                .iter()
                .map(|pair| PrinterDevice {
                    vendor_id: String::new(),
                    model_id: String::new(),
                    serial_number: pair[1].as_str().unwrap().to_owned(),
                    path: pair[0].as_str().unwrap().to_owned(),
                })
                .collect())
        }

        fn wiringpi(&self) -> Option<Box<dyn WiringPi>> {
            if self.world["wiringpi"].as_bool().unwrap_or(false) {
                Some(Box::new(WorldPi(self.log.clone())))
            } else {
                None
            }
        }
    }

    struct Parser(Log);

    impl Decide for Parser {
        fn decide(&self, line: &str) {
            push(&self.0, json!(["decide", line]));
        }
    }

    fn error(error: &PyErr) -> Value {
        json!([error.class_name(), error.message()])
    }

    fn port_state(port: &Shared<Port>) -> Value {
        let port = port.lock().unwrap();
        json!({
            "path": port.path, "is_rpi_port": port.is_rpi_port, "checked": port.checked,
            "usable": port.usable, "selected": port.selected,
            "description": port.description, "baudrate": port.baudrate,
            "timeout": port.timeout, "sn": port.sn,
        })
    }

    /// Numbers as floats on both sides: Python's `8` and our `8.0` are the same value.
    fn floats(value: &Value) -> Value {
        match value {
            Value::Number(n) => json!(n.as_f64().unwrap()),
            Value::Array(items) => Value::Array(items.iter().map(floats).collect()),
            Value::Object(map) => {
                Value::Object(map.iter().map(|(k, v)| (k.clone(), floats(v))).collect())
            }
            other => other.clone(),
        }
    }

    fn run_case(case: &Value) -> Vec<Value> {
        let log: Log = Arc::new(Mutex::new(vec![]));
        let holder: Arc<Mutex<Weak<SerialAdapter>>> = Arc::new(Mutex::new(Weak::new()));
        let world = Arc::new(World {
            world: case["world"].clone(),
            log: log.clone(),
            clock: Arc::new(Mutex::new(1000.25)),
            adapter: holder.clone(),
            opened: Mutex::new(vec![]),
        });
        let serial_condition =
            Condition::new("Port", "Serial device does not exist", None, None, 570).unwrap();
        let model = Arc::new(Mutex::new(Model::new()));
        let mut port: Option<Shared<Port>> = None;

        let take_log = || std::mem::take(&mut *log.lock().unwrap());
        let state = |adapter: Option<&Arc<SerialAdapter>>, port: &Option<Shared<Port>>| {
            let mut result = serde_json::Map::new();
            if let Some(adapter) = adapter {
                let data = adapter.data.lock().unwrap();
                let serial = adapter.serial().map(|serial| {
                    let opened = world.opened.lock().unwrap();
                    let fake = opened
                        .iter()
                        .find(|s| std::ptr::addr_eq(Arc::as_ptr(s), Arc::as_ptr(&serial)))
                        .expect("a serial of the world");
                    json!([fake.path, fake.is_open()])
                });
                result.insert(
                    "ports".into(),
                    Value::Array(data.ports.iter().map(port_state).collect()),
                );
                result.insert(
                    "using_port".into(),
                    json!(
                        data.using_port
                            .as_ref()
                            .map(|p| p.lock().unwrap().path.clone())
                    ),
                );
                result.insert("reset_disabling".into(), json!(data.reset_disabling));
                result.insert("resets_enabled".into(), json!(data.resets_enabled));
                result.insert("serial".into(), json!(serial));
                result.insert("running".into(), json!(adapter.running()));
            }
            if let Some(port) = port {
                result.insert("port".into(), port_state(port));
            }
            result.insert("condition".into(), json!(serial_condition.state().name()));
            Value::Object(result)
        };

        let mut steps = vec![];
        let w = &case["world"];
        let made = SerialAdapter::new(
            world.clone(),
            Arc::new(Parser(log.clone())),
            &model,
            serial_condition,
            w["configured_port"].as_str().unwrap(),
            115200,
            2,
            w["reset_disabling"].as_bool().unwrap(),
        );
        let adapter = match made {
            Ok(adapter) => {
                *holder.lock().unwrap() = Arc::downgrade(&adapter);
                let l = log.clone();
                let failed: Arc<crate::ports::prusalink::blinker::Receiver<()>> =
                    Arc::new(move |_: &()| push(&l, json!(["failed"])));
                adapter.failed_signal.connect(&failed, false);
                let l = log.clone();
                let renewed: Arc<crate::ports::prusalink::blinker::Receiver<()>> =
                    Arc::new(move |_: &()| push(&l, json!(["renewed"])));
                adapter.renewed_signal.connect(&renewed, false);
                steps.push(json!([null, take_log(), state(Some(&adapter), &port)]));
                adapter
            }
            Err(e) => panic!("the adapter: {e:?}"),
        };

        for op in case["ops"].as_array().unwrap() {
            let kind = op[0].as_str().unwrap();
            let result: Result<Value, PyErr> = (|| {
                match kind {
                    "get_info" => {
                        let new = Arc::new(Mutex::new(Port {
                            path: op[1].as_str().unwrap().to_owned(),
                            baudrate: 115200,
                            timeout: 2,
                            is_rpi_port: false,
                            ..Port::default()
                        }));
                        port = Some(new.clone());
                        let port_adapter = PortAdapter::new(new);
                        *port_adapter.serial.lock().unwrap() =
                            Some(world.serial(op[1].as_str().unwrap(), 115200, 2)?);
                        SerialAdapter::get_info(world.as_ref(), &port_adapter)?;
                    }
                    "detect" => {
                        let new = Arc::new(Mutex::new(Port {
                            path: op[1].as_str().unwrap().to_owned(),
                            baudrate: 115200,
                            timeout: 2,
                            is_rpi_port: op[2].as_bool().unwrap(),
                            ..Port::default()
                        }));
                        port = Some(new.clone());
                        SerialAdapter::detect(world.as_ref(), &PortAdapter::new(new))?;
                    }
                    "is_rpi_port" => {
                        return Ok(json!(SerialAdapter::is_rpi_port(
                            world.as_ref(),
                            op[1].as_str().unwrap()
                        )));
                    }
                    "reopen" => return Ok(json!(adapter.reopen()?)),
                    "write" => {
                        let bytes: Vec<u8> = op[1]
                            .as_str()
                            .unwrap()
                            .chars()
                            .map(|c| c as u32 as u8)
                            .collect();
                        adapter.write(&bytes)?;
                    }
                    "disable_dtr_resets" => adapter.disable_dtr_resets()?,
                    "enable_dtr_resets" => adapter.enable_dtr_resets()?,
                    "resets_enabled" => {
                        adapter.data.lock().unwrap().resets_enabled = op[1].as_bool();
                    }
                    "reset_client" => adapter.reset_client()?,
                    "close" => adapter.close(),
                    "renew" => {
                        let results = Mutex::new(
                            op[2]
                                .as_array()
                                .unwrap()
                                .iter()
                                .map(|v| v.as_bool().unwrap())
                                .collect::<Vec<_>>(),
                        );
                        adapter.renew_serial_connection_with(op[1].as_bool().unwrap(), &|| {
                            push(&log, json!(["reopen"]));
                            let mut results = results.lock().unwrap();
                            if results.is_empty() {
                                adapter.set_running(false);
                                return Ok(false);
                            }
                            Ok(results.remove(0))
                        })?;
                    }
                    "read" => adapter.read_continually_with(&|starting| {
                        push(&log, json!(["renew", starting]));
                        Ok(())
                    })?,
                    "running" => adapter.set_running(op[1].as_bool().unwrap()),
                    "power_panic_observed" => adapter.power_panic_observed(),
                    "power_panic_unblock" => adapter.power_panic_unblock(),
                    "stop" => adapter.stop(),
                    other => panic!("unknown operation {other}"),
                }
                Ok(Value::Null)
            })();
            let result = match result {
                Ok(value) => value,
                Err(e) => error(&e),
            };
            steps.push(json!([result, take_log(), state(Some(&adapter), &port)]));
        }
        steps
    }

    fn world(configured_port: &str) -> Value {
        json!({
            "configured_port": configured_port, "reset_disabling": true, "tick": 0,
            "serials": {}, "globs": {}, "realpath": {}, "readlink": {}, "resolve": {},
            "usb": [], "wiringpi": false,
        })
    }

    fn with(mut base: Value, changes: Value) -> Value {
        for (key, value) in changes.as_object().unwrap() {
            base[key] = value.clone();
        }
        base
    }

    /// The cases: PrusaLink's own tests (`tests/test_serial_adapter.py`) as operations, and
    /// what each function does with the printer's answers, the ports found and the failures.
    fn cases() -> Vec<Value> {
        let mk3s = |path: &str| {
            json!({ path: { "lines": [
                "start\n", "FIRMWARE_NAME:Prusa-Firmware 3.14.1 based on Marlin\n",
                "PrusaFirmware 3.14.1\n", "302\n", "ok\n"
            ]}})
        };
        vec![
            // _get_info: the answers to "PRUSA Fir" and "M862.2 Q"
            json!({"world": with(world("auto"), json!({"serials": {"/dev/ttyACM0": {"lines": [
                "PrusaFirmware 3.14.1\n", "302\n"]}}})),
                "ops": [["get_info", "/dev/ttyACM0"]]}),
            json!({"world": with(world("auto"), json!({"serials": {"/dev/ttyACM0": {"lines": [
                "302\n", "PrusaFirmware 3.14.1-RC1\n"]}}})),
                "ops": [["get_info", "/dev/ttyACM0"]]}),
            json!({"world": with(world("auto"), json!({"serials": {"/dev/ttyACM0": {"lines": [
                "999\n", "PrusaFirmware 3.14.1\n"]}}})),
                "ops": [["get_info", "/dev/ttyACM0"]]}),
            json!({"world": with(world("auto"), json!({"serials": {"/dev/ttyACM0": {"lines": [
                "echo:busy: processing\n"]}}})),
                "ops": [["get_info", "/dev/ttyACM0"]]}),
            json!({"world": with(world("auto"), json!({"serials": {"/dev/ttyACM0": {"lines": [
                "echo:busy: paused for user\n"]}}})),
                "ops": [["get_info", "/dev/ttyACM0"]]}),
            json!({"world": with(world("auto"), json!({"serials": {"/dev/ttyACM0": {"lines": [
                "garbage\n", "\u{ff}\u{fe}\n", "ok\n"]}}})),
                "ops": [["get_info", "/dev/ttyACM0"]]}),
            json!({"world": with(world("auto"), json!({"tick": 3, "serials": {"/dev/ttyACM0":
                {"lines": ["ok\n", "ok\n", "302\n", "PrusaFirmware 3.14.1\n"]}}})),
                "ops": [["get_info", "/dev/ttyACM0"]]}),
            json!({"world": with(world("auto"), json!({"serials": {"/dev/ttyACM0": {"lines": [
                "PrusaFirmware 3.14.1\n", "", "302\n"]}}})),
                "ops": [["get_info", "/dev/ttyACM0"]]}),
            // _detect: USB waits for the boot, the RPi port does not; a port that fails
            json!({"world": with(world("auto"), json!({"serials": mk3s("/dev/ttyACM0")})),
                "ops": [["detect", "/dev/ttyACM0", false]]}),
            json!({"world": with(world("auto"), json!({"serials": mk3s("/dev/ttyAMA0")})),
                "ops": [["detect", "/dev/ttyAMA0", true]]}),
            json!({"world": with(world("auto"), json!({"serials": {"/dev/ttyUSB0":
                {"open_error": "could not open port /dev/ttyUSB0"}}})),
                "ops": [["detect", "/dev/ttyUSB0", false]]}),
            json!({"world": with(world("auto"), json!({"serials": {"/dev/ttyACM0":
                {"write_error": "Input/output error"}}})),
                "ops": [["detect", "/dev/ttyACM0", false]]}),
            // is_rpi_port: the Einsy's pins through the Pi's own UART, or not
            json!({"world": with(world("auto"), json!({
                "readlink": {"/sys/class/tty/ttyAMA0": "../../devices/platform/soc/fe201000.serial/tty/ttyAMA0"},
                "resolve": {"/sys/class/devices/platform/soc/fe201000.serial/tty/ttyAMA0":
                    "/sys/devices/platform/soc/fe201000.serial/tty/ttyAMA0"}})),
                "ops": [["is_rpi_port", "/dev/ttyAMA0"], ["is_rpi_port", "/dev/ttyACM0"],
                        ["is_rpi_port", "/dev/ttyAMA1"]]}),
            json!({"world": with(world("auto"), json!({
                "readlink": {"/sys/class/tty/ttyAMA0": "../../devices/platform/serial8250/tty/ttyAMA0"}})),
                "ops": [["is_rpi_port", "/dev/ttyAMA0"]]}),
            // _reopen: auto scans the three globs, the first usable port is used, the others
            // closed; a configured port follows its symlink; serial numbers from USB
            json!({"world": with(world("auto"), json!({
                "globs": {"/dev/ttyAMA*": [], "/dev/ttyACM*": ["/dev/ttyACM0", "/dev/ttyACM1"],
                          "/dev/ttyUSB*": ["/dev/ttyUSB0"]},
                "serials": {"/dev/ttyACM0": {"lines": ["echo:busy: processing\n"]},
                            "/dev/ttyACM1": {"lines": ["PrusaFirmware 3.14.1\n", "302\n"]},
                            "/dev/ttyUSB0": {"lines": ["PrusaFirmware 3.11.0\n", "300\n"]}},
                "usb": [["/dev/ttyACM1", "CZPX1234X567XK89012"]]})),
                "ops": [["reopen"], ["write", "G28\n"], ["close"], ["write", "G28\n"]]}),
            json!({"world": with(world("/dev/printer"), json!({
                "realpath": {"/dev/printer": "/dev/ttyACM3"},
                "serials": {"/dev/ttyACM3": {"lines": ["PrusaFirmware 3.14.1\n", "302\n"]}}})),
                "ops": [["reopen"]]}),
            json!({"world": with(world("auto"), json!({
                "globs": {"/dev/ttyACM*": ["/dev/ttyACM0"]},
                "serials": {"/dev/ttyACM0": {"open_error": "Permission denied"}}})),
                "ops": [["reopen"]]}),
            json!({"world": with(world("auto"), json!({})), "ops": [["reopen"]]}),
            // write and the DTR reset modes
            json!({"world": with(world("auto"), json!({
                "globs": {"/dev/ttyACM*": ["/dev/ttyACM0"]},
                "serials": mk3s("/dev/ttyACM0")})),
                "ops": [["reopen"], ["disable_dtr_resets"], ["resets_enabled", false],
                        ["disable_dtr_resets"], ["enable_dtr_resets"], ["resets_enabled", true],
                        ["enable_dtr_resets"], ["resets_enabled", null], ["reset_client"]]}),
            json!({"world": with(world("auto"), json!({"reset_disabling": false,
                "globs": {"/dev/ttyACM*": ["/dev/ttyACM0"]},
                "serials": mk3s("/dev/ttyACM0")})),
                "ops": [["reopen"], ["disable_dtr_resets"], ["enable_dtr_resets"]]}),
            json!({"world": with(world("auto"), json!({
                "globs": {"/dev/ttyACM*": ["/dev/ttyACM0"]},
                "serials": {"/dev/ttyACM0": {"lines": ["PrusaFirmware 3.14.1\n", "302\n"],
                                             "write_error": "Input/output error"}}})),
                "ops": [["reopen"], ["write", "M105\n"]]}),
            json!({"world": with(world("auto"), json!({})),
                "ops": [["write", "M105\n"], ["reset_client"], ["disable_dtr_resets"]]}),
            // reset_client over the Pi's pins, with and without wiringpi
            json!({"world": with(world("auto"), json!({
                "globs": {"/dev/ttyAMA*": ["/dev/ttyAMA0"]},
                "readlink": {"/sys/class/tty/ttyAMA0": "../../devices/platform/soc/3f201000.serial/tty/ttyAMA0"},
                "resolve": {"/sys/class/devices/platform/soc/3f201000.serial/tty/ttyAMA0":
                    "/sys/devices/platform/soc/3f201000.serial/tty/ttyAMA0"},
                "serials": mk3s("/dev/ttyAMA0")})),
                "ops": [["reopen"], ["reset_client"]]}),
            json!({"world": with(world("auto"), json!({"wiringpi": true,
                "globs": {"/dev/ttyAMA*": ["/dev/ttyAMA0"]},
                "readlink": {"/sys/class/tty/ttyAMA0": "../../devices/platform/soc/3f201000.serial/tty/ttyAMA0"},
                "resolve": {"/sys/class/devices/platform/soc/3f201000.serial/tty/ttyAMA0":
                    "/sys/devices/platform/soc/3f201000.serial/tty/ttyAMA0"},
                "serials": mk3s("/dev/ttyAMA0")})),
                "ops": [["reopen"], ["reset_client"]]}),
            // _renew_serial_connection: at the start, after a failure, more tries, an open port
            json!({"world": with(world("auto"), json!({})), "ops": [["renew", true, [true]]]}),
            json!({"world": with(world("auto"), json!({})),
                "ops": [["renew", false, [false, false, true]]]}),
            json!({"world": with(world("auto"), json!({})), "ops": [["renew", true, []]]}),
            json!({"world": with(world("auto"), json!({
                "globs": {"/dev/ttyACM*": ["/dev/ttyACM0"]}, "serials": mk3s("/dev/ttyACM0")})),
                "ops": [["reopen"], ["renew", false, [true]]]}),
            // _read_continually: lines decided, a failure re-opens, no serial at all
            json!({"world": with(world("auto"), json!({
                "globs": {"/dev/ttyACM*": ["/dev/ttyACM0"]},
                "serials": {"/dev/ttyACM0": {"lines": ["PrusaFirmware 3.14.1\n", "302\n"]}}})),
                "ops": [["reopen"], ["read"]]}),
            json!({"world": with(world("auto"), json!({
                "globs": {"/dev/ttyACM*": ["/dev/ttyACM0"]},
                "serials": {"/dev/ttyACM0": {"lines": ["PrusaFirmware 3.14.1\n", "302\n",
                    "ok\n", "T:20.0 /0.0 B:21.0 /0.0\n", "\u{e9}t\u{e9}\n",
                    {"error": "OSError", "message": "device reports readiness to read but returned no data"},
                    "ok\n"]}}})),
                "ops": [["reopen"], ["read"]]}),
            json!({"world": with(world("auto"), json!({})), "ops": [["read"]]}),
            // stop, power panic flags
            json!({"world": with(world("auto"), json!({
                "globs": {"/dev/ttyACM*": ["/dev/ttyACM0"]}, "serials": mk3s("/dev/ttyACM0")})),
                "ops": [["reopen"], ["power_panic_observed"], ["power_panic_unblock"], ["stop"],
                        ["write", "M105\n"]]}),
        ]
    }

    #[test]
    fn identical_to_prusalink() {
        let cases = cases();
        let Some(theirs) = python::run(
            include_str!("../driver_serial_adapter.py"),
            &json!({ "cases": cases }),
        ) else {
            return;
        };
        for (number, (case, their)) in cases.iter().zip(theirs.as_array().unwrap()).enumerate() {
            let ours = run_case(case);
            let their = their.as_array().unwrap();
            assert_eq!(their.len(), ours.len(), "case {number}");
            for (step, (t, o)) in their.iter().zip(&ours).enumerate() {
                let op = if step == 0 {
                    json!("__init__")
                } else {
                    case["ops"][step - 1].clone()
                };
                assert_eq!(floats(t), floats(o), "case {number} step {step}: {op}");
            }
        }
    }
}
