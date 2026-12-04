//! PrusaLink's `tests/test_command.py` and `tests/test_command_queue.py` (`1424f4a`), test by
//! test. A command of the tests is [`Returning`] (`test_command.py`) or [`Scripted`] (the
//! queue's `Mock(spec=Command)`); the components are the fakes of `fakes.rs`.

use std::sync::atomic::{AtomicUsize, Ordering};

use super::fakes::{Components, groups};
use super::*;
use crate::ports::prusalink::regular_expressions::D3_OUTPUT_REGEX;

/// `Returning(Command)` (`test_command.py:15-23`): returns the data it was given
struct Returning {
    base: CommandBase,
    data: Option<Map<String, Value>>,
}

impl Returning {
    fn new(
        data: Option<Value>,
        command_id: Option<i64>,
        source: Source,
    ) -> (Returning, Components) {
        let components = Components::new();
        let command = Returning {
            base: CommandBase::new(components.context(), command_id, source),
            data: data.map(|data| data.as_object().unwrap().clone()),
        };
        (command, components)
    }
}

impl CommandRun for Returning {
    fn base(&self) -> &CommandBase {
        &self.base
    }
    fn command_name(&self) -> &'static str {
        "command"
    }
    fn run(&self) -> Result<Option<Map<String, Value>>, CommandError> {
        Ok(self.data.clone())
    }
}

/// Specific failures are command failures (`test_command.py:26-29`)
#[test]
fn test_exceptions_hierarchy() {
    assert!(CommandError::NotStateToPrint(String::new()).is_command_failed());
    assert!(CommandError::FileNotFound(String::new()).is_command_failed());
}

/// The source is Connect by default, the components are not set (`:32-37`)
#[test]
fn test_defaults() {
    let (command, _) = Returning::new(None, None, Source::Connect);
    assert_eq!(command.base.source, Source::Connect);
    assert_eq!(command.base.command_id, None);
    assert!(!command.base.quit_evt.is_set());
}

/// The source is always in the result (`:40-43`)
#[test]
fn test_run_command_default_data() {
    let (command, _) = Returning::new(None, Some(7), Source::Wui);
    assert_eq!(
        Value::Object(command.run_command().unwrap()),
        json!({"source": "WUI"})
    );
}

/// The command can add to or override the default data (`:46-49`)
#[test]
fn test_run_command_merges_data() {
    let (command, _) = Returning::new(
        Some(json!({"a": 1, "source": "MARLIN"})),
        None,
        Source::Connect,
    );
    assert_eq!(
        Value::Object(command.run_command().unwrap()),
        json!({"source": "MARLIN", "a": 1})
    );
}

/// Stopping sets the quit event (`:52-56`)
#[test]
fn test_stop() {
    let (command, _) = Returning::new(None, None, Source::Connect);
    command.stop();
    assert!(command.base.quit_evt.is_set());
}

/// Instruction is enqueued to the front and returned when confirmed (`:59-69`)
#[test]
fn test_do_instruction_confirmed() {
    let (command, components) = Returning::new(None, None, Source::Connect);
    let instruction = command.base.do_instruction("G28").unwrap();
    assert!(instruction.is_confirmed());
    assert_eq!(
        *components.queue.sent.lock().unwrap(),
        vec![("G28".to_owned(), true)]
    );
}

/// An unconfirmed instruction means the command was interrupted (`:72-81`): the wait ends on
/// the quit event.
#[test]
fn test_do_instruction_interrupted() {
    let (command, components) = Returning::new(None, None, Source::Connect);
    components.queue.answer(vec![], false);
    command.base.quit_evt.set();
    let Err(error) = command.base.do_instruction("G28") else {
        panic!("confirmed");
    };
    assert_eq!(
        error,
        CommandError::Failed("Command interrupted".to_owned())
    );
}

/// Matchable instruction is enqueued to the front with the regexp (`:84-95`)
#[test]
fn test_do_matchable() {
    let (command, components) = Returning::new(None, None, Source::Connect);
    components
        .queue
        .answer(vec![groups(&[("data", Some("01"))])], true);
    let instruction = command.base.do_matchable("M105", &D3_OUTPUT_REGEX).unwrap();
    assert_eq!(instruction.r#match(0).unwrap().named("data"), Some("01"));
    assert_eq!(
        *components.queue.sent.lock().unwrap(),
        vec![("M105".to_owned(), true)]
    );
}

// --- test_command_queue.py ---

/// The queue's `Mock(spec=Command)`: its result or error, its calls.
struct Scripted {
    base: CommandBase,
    result: Result<Option<Map<String, Value>>, CommandError>,
    runs: AtomicUsize,
    stops: AtomicUsize,
    on_run: Option<Box<dyn Fn() + Send + Sync>>,
    on_stop: Option<Box<dyn Fn() + Send + Sync>>,
}

impl Scripted {
    fn new(result: Result<Option<Value>, CommandError>) -> Scripted {
        Scripted {
            base: CommandBase::new(Components::new().context(), None, Source::Connect),
            result: result.map(|data| data.map(|data| data.as_object().unwrap().clone())),
            runs: AtomicUsize::new(0),
            stops: AtomicUsize::new(0),
            on_run: None,
            on_stop: None,
        }
    }
}

impl CommandRun for Scripted {
    fn base(&self) -> &CommandBase {
        &self.base
    }
    fn command_name(&self) -> &'static str {
        "command"
    }
    fn run(&self) -> Result<Option<Map<String, Value>>, CommandError> {
        unreachable!("run_command is the Mock's")
    }
    /// `run_command` of the Mock: its result as it is, no default data
    fn run_command(&self) -> Result<Map<String, Value>, CommandError> {
        self.runs.fetch_add(1, Ordering::SeqCst);
        if let Some(on_run) = &self.on_run {
            on_run();
        }
        self.result.clone().map(Option::unwrap_or_default)
    }
    fn stop(&self) {
        self.stops.fetch_add(1, Ordering::SeqCst);
        if let Some(on_stop) = &self.on_stop {
            on_stop();
        }
    }
}

struct NoPasser;

impl ActivityObserver for NoPasser {
    fn activity_observed(&self) {}
}

/// The `queue` fixture (`test_command_queue.py:20-29`): a started queue
fn queue() -> Arc<CommandQueue> {
    let queue = CommandQueue::new(Arc::new(NoPasser));
    queue.start().unwrap();
    queue
}

fn stop(queue: &CommandQueue) {
    queue.stop();
    queue.runner_thread.join(Some(2.0)).unwrap();
}

/// The adapter starts as unprocessed (`:40-46`)
#[test]
fn test_adapter() {
    let command: Arc<dyn CommandRun> = Arc::new(Scripted::new(Ok(None)));
    let adapter = CommandAdapter::new(command.clone());
    assert!(Arc::ptr_eq(&adapter.command, &command));
    assert!(!adapter.processed.is_set());
    assert!(adapter.exception.lock().unwrap().is_none());
    assert!(adapter.data.lock().unwrap().is_empty());
}

/// The result of the command is passed to the caller (`:49-51`)
#[test]
fn test_do_command_returns_result() {
    let queue = queue();
    let result = queue
        .do_command(Arc::new(Scripted::new(Ok(Some(json!({"a": 1}))))))
        .unwrap();
    assert_eq!(Value::Object(result), json!({"a": 1}));
    stop(&queue);
}

/// The exception of the command is passed to the caller (`:54-57`)
#[test]
fn test_do_command_raises() {
    let queue = queue();
    let error = queue
        .do_command(Arc::new(Scripted::new(Err(CommandError::Failed(
            "nope".to_owned(),
        )))))
        .unwrap_err();
    assert_eq!(error, CommandError::Failed("nope".to_owned()));
    stop(&queue);
}

/// The queue is processed sequentially (`:60-72`)
#[test]
fn test_commands_run_in_order() {
    let queue = queue();
    let order = Arc::new(Mutex::new(vec![]));
    let adapters: Vec<Arc<CommandAdapter>> = (0..5)
        .map(|number| {
            let into = order.clone();
            let mut command = Scripted::new(Ok(Some(json!({"n": number}))));
            command.on_run = Some(Box::new(move || into.lock().unwrap().push(number)));
            queue.enqueue_command(Arc::new(command))
        })
        .collect();
    for adapter in &adapters {
        assert!(adapter.processed.wait(Some(2.0)));
    }
    assert_eq!(*order.lock().unwrap(), vec![0, 1, 2, 3, 4]);
    stop(&queue);
}

/// In a stopped queue the command fails instead of blocking forever (`:75-80`)
#[test]
fn test_do_command_not_running() {
    let queue = CommandQueue::new(Arc::new(NoPasser));
    let error = queue
        .do_command(Arc::new(Scripted::new(Ok(None))))
        .unwrap_err();
    assert!(error.is_command_failed());
}

/// Waiting commands are stopped and dropped (`:83-95`)
#[test]
fn test_clear_queue_stops_commands() {
    let queue = CommandQueue::new(Arc::new(NoPasser));
    let waiting: Vec<Arc<Scripted>> = (0..2).map(|_| Arc::new(Scripted::new(Ok(None)))).collect();
    for command in &waiting {
        queue.enqueue_command(command.clone());
    }
    let current = Arc::new(Scripted::new(Ok(None)));
    queue.set_current_command_adapter(Some(Arc::new(CommandAdapter::new(current.clone()))));
    queue.clear_queue();
    assert_eq!(queue.qsize(), 0);
    assert_eq!(current.stops.load(Ordering::SeqCst), 1);
    for command in &waiting {
        assert_eq!(command.stops.load(Ordering::SeqCst), 1);
    }
}

/// Stopping the queue stops the running command (`:98-106`)
#[test]
fn test_stop_stops_current() {
    let queue = CommandQueue::new(Arc::new(NoPasser));
    queue.set_running(true);
    let current = Arc::new(Scripted::new(Ok(None)));
    queue.set_current_command_adapter(Some(Arc::new(CommandAdapter::new(current.clone()))));
    queue.stop();
    assert!(!queue.running());
    assert_eq!(current.stops.load(Ordering::SeqCst), 1);
}

/// Force drops the waiting commands and runs the supplied one (`:109-129`)
#[test]
fn test_force_command() {
    let queue = queue();
    let blocker = Arc::new(Event::new());
    let mut slow = Scripted::new(Ok(Some(json!({}))));
    let wait_on = blocker.clone();
    let started = Arc::new(Event::new());
    let set_started = started.clone();
    slow.on_run = Some(Box::new(move || {
        set_started.set();
        // `blocker.wait(2)` in the reference; ours 30 s (owner 2026-12-04, "2a"): on a busy CI
        // runner 2 s ran out before force_command came, and the dropped command then ran.
        wait_on.wait(Some(30.0));
    }));
    let set_on = blocker.clone();
    slow.on_stop = Some(Box::new(move || set_on.set()));
    let dropped = Arc::new(Scripted::new(Ok(Some(json!({"dropped": true})))));

    let running = queue.enqueue_command(Arc::new(slow));
    queue.enqueue_command(dropped.clone());
    // wait for the slow one to be running (ours: on a slow runner being picked up is not enough)
    assert!(started.wait(Some(5.0)));
    assert!(
        queue
            .current_command_adapter()
            .is_some_and(|current| Arc::ptr_eq(&current, &running))
    );
    let forced = queue
        .force_command(Arc::new(Scripted::new(Ok(Some(json!({"forced": true}))))))
        .unwrap();
    assert_eq!(Value::Object(forced), json!({"forced": true}));
    // Ours (owner 2026-12-04, "a"): `clear_queue` stops the current command before it empties the
    // queue (`command_queue.py:124-130`), so the freed queue thread may take `dropped` and run it
    // first; CI hit that. Either it was dropped (stopped, not run) or the thread had it (run, not
    // stopped).
    let (stops, runs) = (
        dropped.stops.load(Ordering::SeqCst),
        dropped.runs.load(Ordering::SeqCst),
    );
    assert!(
        (stops, runs) == (1, 0) || (stops, runs) == (0, 1),
        "{stops} stops, {runs} runs"
    );
    stop(&queue);
}
