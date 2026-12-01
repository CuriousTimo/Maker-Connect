//! PrusaLink's `printer_adapter/state_manager.py` (`reference/Prusa-Link`, `171148ce`): Contains
//! implementation of the the StateManager and StateChange classes (#247, section E).
//!
//! **Differences:**
//! 1. `metaclass=MCSingleton` (`:93`): one state manager per printer module, made through the
//!    module's [`MCSingleton`](super::mc_singleton::MCSingleton) (section A), not per process.
//! 2. `SERIAL` and `HW` (`conditions.py`, imported at `:13`) are the printer module's own
//!    conditions ([`Conditions`](super::conditions::Conditions), its difference 1), given to
//!    [`StateManager::new`].
//! 3. A signal's sender is the state manager its owner already holds; a receiver gets the
//!    keyword arguments: `pre_state_change_signal` the `command_id`, `state_changed_signal` a
//!    [`StateChanged`], `post_state_change_signal` and `pause_signal` `()`.
//! 4. `@state_influencer(change)` (`:59-90`) is [`StateManager::influenced`], which each decorated
//!    method calls with its own body.
//! 5. A `Dict[State, Union[Source, None]]` is a list of pairs in the dict's order.
//! 6. The module-level names PrusaLink's tests patch (`Timer`, `Thread`, `monotonic`,
//!    `ERROR_REASON_TIMEOUT`) are the calls of an [`Env`]; [`Real`] makes them.
//! 7. The parser's handlers are registered through [`Parser`] (`ThreadedSerialParser`'s
//!    `add_decoupled_handler` and `remove_handler`). A handler holds the state manager weakly; the
//!    bound methods and lambdas of the source hold it strongly. While the state manager lives,
//!    the same happens.
//! 8. The model is the printer module's [`Shared`] [`Model`] (`job.rs`, difference 4).
//! 9. An exception in a handler (`int()` of a fan speed, `None + PRINT_END_TIMEOUT`) is the
//!    `Err` it returns; the parser's thread logs it, as PrusaLink's `decide` does.
//!
//! **Not covered:** logging (`log.debug`, `log.warning`): kept as comments.

use std::sync::{Arc, LazyLock, Mutex, Weak};
use std::time::Instant;

use fancy_regex::Regex;
use maker_connect_gcode_metadata::py::PyErr;
use maker_connect_sdk::conditions::{CondState, Condition, Handler as CondHandler};
use maker_connect_sdk::consts::{Source, State};

use super::blinker::Signal;
use super::consts::{
    ATTENTION_CLEAR_INTERVAL, ERROR_REASON_TIMEOUT, PRINT_END_TIMEOUT, STATE_HISTORY_SIZE,
};
use super::heap::Shared;
use super::instruction::Match;
use super::model::Model;
use super::module_data_classes::StateManagerData;
use super::regular_expressions::{
    ATTENTION_REASON_REGEX, ATTENTION_REGEX, BUSY_REGEX, CANCEL_REGEX, ERROR_REASON_REGEX,
    ERROR_REGEX, FAN_ERROR_REGEX, FAN_REGEX, PAUSED_REGEX, RESUMED_REGEX, TM_ERROR_CLEARED,
};
use super::serial_parser::{Fired, Handler, ThreadedSerialParser};
use crate::ports::python::py_threading::{Event, RLock, Thread, Timer};

/// `Dict[State, Union[Source, None]]` (difference 5)
pub type StateSources = Vec<(State, Option<Source>)>;

/// `state in states`
fn contains(states: &StateSources, state: State) -> bool {
    states.iter().any(|(known, _)| *known == state)
}

/// `states[state]`
fn source_of(states: &StateSources, state: State) -> Option<Source> {
    states
        .iter()
        .find(|(known, _)| *known == state)
        .and_then(|(_, source)| *source)
}

/// `StateChange` (`:30-56`): Represents a set of state changes that can happen. Used for
/// assigning info to observed state changes
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StateChange {
    pub reason: Option<String>,
    pub to_states: StateSources,
    pub from_states: StateSources,
    pub command_id: Option<i64>,
    pub default_source: Option<Source>,
    pub ready: bool,
}

impl StateChange {
    /// `__init__(command_id=None, to_states=None, from_states=None, default_source=None,
    /// reason=None, ready=False)` (`:37-56`)
    pub fn new(
        command_id: Option<i64>,
        to_states: Option<StateSources>,
        from_states: Option<StateSources>,
        default_source: Option<Source>,
        reason: Option<String>,
        ready: bool,
    ) -> StateChange {
        StateChange {
            reason,
            to_states: to_states.unwrap_or_default(),
            from_states: from_states.unwrap_or_default(),
            command_id,
            default_source,
            ready,
        }
    }

    /// `StateChange(to_states=to_states, reason=reason)`
    pub fn to(to_states: StateSources, reason: Option<&str>) -> StateChange {
        StateChange::new(
            None,
            Some(to_states),
            None,
            None,
            reason.map(str::to_owned),
            false,
        )
    }

    /// `StateChange(from_states=from_states, reason=reason)`
    pub fn from(from_states: StateSources, reason: Option<&str>) -> StateChange {
        StateChange::new(
            None,
            None,
            Some(from_states),
            None,
            reason.map(str::to_owned),
            false,
        )
    }
}

/// The keyword arguments of `state_changed_signal` (`:394-401`).
#[derive(Debug, Clone, PartialEq)]
pub struct StateChanged {
    pub from_state: State,
    pub to_state: State,
    pub command_id: Option<i64>,
    pub source: Option<Source>,
    pub reason: Option<String>,
    pub ready: bool,
}

/// What the state manager uses of `ThreadedSerialParser`.
pub trait Parser: Send + Sync {
    /// `add_decoupled_handler(regexp, handler)`
    fn add_decoupled_handler(&self, regexp: &Regex, handler: &Handler) -> Result<(), PyErr>;
    /// `remove_handler(regexp, handler)`
    fn remove_handler(&self, regexp: &Regex, handler: &Handler) -> Result<(), PyErr>;
}

impl Parser for ThreadedSerialParser {
    fn add_decoupled_handler(&self, regexp: &Regex, handler: &Handler) -> Result<(), PyErr> {
        ThreadedSerialParser::add_decoupled_handler(self, regexp, handler, 0.0)
    }

    fn remove_handler(&self, regexp: &Regex, handler: &Handler) -> Result<(), PyErr> {
        self.parser.remove_handler(regexp, handler)
    }
}

/// A `threading.Timer`.
pub trait PyTimer: Send + Sync {
    /// `start()`
    fn start(&self);
    /// `cancel()`
    fn cancel(&self);
    /// `is_alive()`
    fn is_alive(&self) -> bool;
}

/// The module-level names of `state_manager.py` (difference 6).
pub trait Env: Send + Sync + 'static {
    /// `monotonic()`
    fn monotonic(&self) -> f64;
    /// `Timer(interval=..., function=...)`, `daemon = True` (`:213-217`)
    fn timer(&self, interval: f64, function: Box<dyn FnOnce() + Send>) -> Box<dyn PyTimer>;
    /// `Thread(target=..., daemon=True).start()` (`:485-487`)
    fn start_thread(&self, target: Box<dyn FnOnce() + Send>);
    /// `ERROR_REASON_TIMEOUT` (`const.py`)
    fn error_reason_timeout(&self) -> f64 {
        ERROR_REASON_TIMEOUT as f64
    }
}

/// The real calls.
pub struct Real;

impl PyTimer for Timer {
    fn start(&self) {
        let _ = Timer::start(self);
    }
    fn cancel(&self) {
        Timer::cancel(self)
    }
    fn is_alive(&self) -> bool {
        Timer::is_alive(self)
    }
}

/// `time.monotonic()`: seconds from a fixed point.
static MONOTONIC_START: LazyLock<Instant> = LazyLock::new(Instant::now);

impl Env for Real {
    fn monotonic(&self) -> f64 {
        MONOTONIC_START.elapsed().as_secs_f64()
    }

    fn timer(&self, interval: f64, function: Box<dyn FnOnce() + Send>) -> Box<dyn PyTimer> {
        Box::new(Timer::new(interval, function, true))
    }

    fn start_thread(&self, target: Box<dyn FnOnce() + Send>) {
        let thread = Thread::new(true);
        let _ = thread.start(target);
    }
}

/// The attributes of `StateManager.__init__` (`:140-187`) other than the data.
struct Flags {
    expected_state_change: Option<StateChange>,
    fan_error_name: Option<String>,
    resuming_from_fan_error: bool,
    unsure_whether_printing: bool,
    believe_not_printing: bool,
    tm_ignore_pause: bool,
    attention_clearing_timer: Arc<dyn PyTimer>,
    print_ended_at: Option<f64>,
    in_power_panic: bool,
}

/// `StateManager` (`:93-829`): Keeps track of the printer states by observing the serial and by
/// listening to other PrusaLink components
pub struct StateManager {
    env: Arc<dyn Env>,
    pub serial_parser: Arc<dyn Parser>,
    pub model: Shared<Model>,
    pub pre_state_change_signal: Signal<Option<i64>>, // kwargs: command_id: int
    pub post_state_change_signal: Signal<()>,
    pub state_changed_signal: Signal<StateChanged>,
    pub pause_signal: Signal<()>,
    pub data: Shared<StateManagerData>,
    // Prevent multiple threads changing the state at once
    pub state_lock: RLock,
    flags: Mutex<Flags>,
    pub error_reason_event: Arc<Event>,
    serial: Condition,
    hw: Condition,
    me: Weak<StateManager>,
    fan_error_resolver: Handler,
}

/// The data's `state_history`, `deque(maxlen=STATE_HISTORY_SIZE)`: `append`.
fn append_history(data: &mut StateManagerData, state: State) {
    data.state_history.push_back(state);
    while data.state_history.len() > STATE_HISTORY_SIZE as usize {
        data.state_history.pop_front();
    }
}

impl StateManager {
    /// `__init__(serial_parser, model)` (`:102-209`)
    pub fn new(
        env: Arc<dyn Env>,
        serial_parser: Arc<dyn Parser>,
        model: Shared<Model>,
        serial: Condition,
        hw: Condition,
    ) -> Result<Arc<StateManager>, PyErr> {
        let data = Arc::new(Mutex::new(StateManagerData {
            // The ACTUAL states considered when reporting
            base_state: State::Busy,
            printing_state: None,
            override_state: None,
            // Reported state history
            state_history: Default::default(),
            last_state: State::Busy,
            current_state: State::Busy,
            awaiting_error_reason: false,
        }));
        model.lock().unwrap().state_manager = Some(data.clone());

        let manager = Arc::new_cyclic(|me: &Weak<StateManager>| {
            let resolver_me = me.clone();
            let fan_error_resolver: Handler = Arc::new(move |fired: &Fired| {
                if let Some(manager) = resolver_me.upgrade() {
                    let _ = manager.fan_error_resolver(fired);
                }
            });
            StateManager {
                env: env.clone(),
                serial_parser,
                model,
                pre_state_change_signal: Signal::new(),
                post_state_change_signal: Signal::new(),
                state_changed_signal: Signal::new(),
                pause_signal: Signal::new(),
                data,
                state_lock: RLock::new(),
                flags: Mutex::new(Flags {
                    // Another anti-ideal thing is, that with this observational
                    // approach to state detection we cannot correlate actions with
                    // reactions nicely. My first approach is to have an action,
                    // that's supposed to change the state and to which state that shall be
                    // if we observe such a transition, we'll say the action
                    // caused the state change
                    expected_state_change: None,
                    // The fan error doesn't fit into this mechanism
                    // When this value isn't none, a fan error has been observed
                    // but not yet reported, the value shall be the name of the fan which
                    // caused the error
                    // New: clear once the error is known resolved
                    fan_error_name: None,
                    // A thing to detect a false positive attention
                    resuming_from_fan_error: false,
                    // At startup, we must avoid going to the IDLE state, until
                    // we are sure about not printing
                    unsure_whether_printing: true,
                    // Workaround for a bug, where on a start of a SD print from the LCD,
                    // the printer announces it will be printing a file, then says it's not
                    // printing anything and then announces printing the same file again
                    // This makes us ask the user to remove the print while printing
                    // Stopping on the first layer potentially damaging the build plate
                    believe_not_printing: false,
                    // Another special case - need to ignore a pause when we're
                    // in temperature model triggered error
                    tm_ignore_pause: false,
                    // There are attention states that end in a BUSY state,
                    // so the attention does not get cleared.
                    // Let's clear it on a timer instead
                    attention_clearing_timer: Arc::from(Self::new_attention_timer_for(&env, me)),
                    // We need to stay in the STOPPED and FINISHED states for a while
                    // for Connect to take and save the last print photo
                    print_ended_at: None,
                    // Flag to keep track of power panic.
                    // If the printer re-sets because of power panic, we don't want to
                    // send an M603, the flag has to be re-set manually
                    in_power_panic: false,
                }),
                // Errors are a fun bunch, sometimes, the explanation of what has
                // happened comes before and sometimes after the stop() or kill()
                // call. Let's start a timer when an unexplained kill() or stop() comes
                // and if an explanation comes, let's send that as reason, otherwise
                // do the error state without a reason.
                error_reason_event: Arc::new(Event::new()),
                serial,
                hw,
                me: me.clone(),
                fan_error_resolver,
            }
        });

        type Call = fn(&StateManager, &Fired) -> Result<(), PyErr>;
        let regex_handlers: [(&Regex, Call); 10] = [
            (&BUSY_REGEX, |m, _| m.busy()),
            (&ATTENTION_REGEX, |m, _| m.attention()),
            (&PAUSED_REGEX, |m, _| m.filter_pause_events()),
            (&RESUMED_REGEX, |m, _| m.resumed()),
            (&CANCEL_REGEX, |m, _| m.stopped_or_not_printing()),
            (&ERROR_REGEX, |m, _| {
                m.error_handler();
                Ok(())
            }),
            (&ERROR_REASON_REGEX, |m, fired| {
                m.error_reason_handler(fired)
            }),
            (&ATTENTION_REASON_REGEX, |m, fired| {
                m.attention_reason_handler(fired)
            }),
            (&FAN_ERROR_REGEX, |m, fired| m.fan_error(fired)),
            (&TM_ERROR_CLEARED, |m, fired| {
                m.clear_tm_error(fired);
                Ok(())
            }),
        ];

        for (regex, call) in regex_handlers {
            let me = Arc::downgrade(&manager);
            let handler: Handler = Arc::new(move |fired: &Fired| {
                if let Some(manager) = me.upgrade() {
                    let _ = call(&manager, fired);
                }
            });
            manager
                .serial_parser
                .add_decoupled_handler(regex, &handler)?;
        }

        for state in serial.iter() {
            let me = Arc::downgrade(&manager);
            let broke: CondHandler = Arc::new(move |condition, old_value| {
                if let Some(manager) = me.upgrade() {
                    let _ = manager.link_error_detected(condition, old_value);
                }
            });
            let me = Arc::downgrade(&manager);
            let fixed: CondHandler = Arc::new(move |condition, old_value| {
                if let Some(manager) = me.upgrade() {
                    let _ = manager.link_error_resolved(condition, old_value);
                }
            });
            state
                .add_broke_handler(broke)
                .map_err(|e| PyErr::ValueError(e.to_string()))?;
            state
                .add_fixed_handler(fixed)
                .map_err(|e| PyErr::ValueError(e.to_string()))?;
        }

        Ok(manager)
    }

    fn flags(&self) -> std::sync::MutexGuard<'_, Flags> {
        self.flags.lock().unwrap()
    }

    fn data(&self) -> std::sync::MutexGuard<'_, StateManagerData> {
        self.data.lock().unwrap()
    }

    /// `self.expected_state_change`
    pub fn expected_state_change(&self) -> Option<StateChange> {
        self.flags().expected_state_change.clone()
    }

    /// `self.fan_error_name`
    pub fn fan_error_name(&self) -> Option<String> {
        self.flags().fan_error_name.clone()
    }

    /// `self.unsure_whether_printing`
    pub fn unsure_whether_printing(&self) -> bool {
        self.flags().unsure_whether_printing
    }

    /// `self.unsure_whether_printing = value`
    pub fn set_unsure_whether_printing(&self, value: bool) {
        self.flags().unsure_whether_printing = value;
    }

    /// `self.believe_not_printing`
    pub fn believe_not_printing(&self) -> bool {
        self.flags().believe_not_printing
    }

    /// `self.resuming_from_fan_error`
    pub fn resuming_from_fan_error(&self) -> bool {
        self.flags().resuming_from_fan_error
    }

    /// `self.resuming_from_fan_error = value`
    pub fn set_resuming_from_fan_error(&self, value: bool) {
        self.flags().resuming_from_fan_error = value;
    }

    /// `self.tm_ignore_pause`
    pub fn tm_ignore_pause(&self) -> bool {
        self.flags().tm_ignore_pause
    }

    /// `self.in_power_panic`
    pub fn in_power_panic(&self) -> bool {
        self.flags().in_power_panic
    }

    /// `self.print_ended_at`
    pub fn print_ended_at(&self) -> Option<f64> {
        self.flags().print_ended_at
    }

    /// `self.print_ended_at = value`
    pub fn set_print_ended_at(&self, value: Option<f64>) {
        self.flags().print_ended_at = value;
    }

    /// `self.attention_clearing_timer`
    pub fn attention_clearing_timer(&self) -> Arc<dyn PyTimer> {
        self.flags().attention_clearing_timer.clone()
    }

    /// `self.model.<name>`: the module's data, `AttributeError` until it is set.
    fn module<T>(
        &self,
        name: &str,
        field: impl Fn(&Model) -> &Option<Shared<T>>,
    ) -> Result<Shared<T>, PyErr> {
        let model = self.model.lock().unwrap();
        Model::get(field(&model), name).cloned()
    }

    /// `state_influencer(state_change)`'s `wrapper` (`:70-86`), around the method's body.
    pub fn influenced(
        &self,
        state_change: Option<StateChange>,
        func: impl FnOnce() -> Result<(), PyErr>,
    ) -> Result<(), PyErr> {
        let _state_lock = self.state_lock.lock();
        let mut has_set_expected_change = false;
        let expected_none = self.flags().expected_state_change.is_none();
        match state_change {
            Some(state_change) if expected_none => {
                has_set_expected_change = true;
                self.expect_change(state_change);
            }
            _ => {
                // log.debug("Default expected state change is overridden")
            }
        }

        func()?;
        self.state_may_have_changed();

        if has_set_expected_change {
            self.stop_expecting_change();
        }
        Ok(())
    }

    fn new_attention_timer_for(env: &Arc<dyn Env>, me: &Weak<StateManager>) -> Box<dyn PyTimer> {
        let me = me.clone();
        env.timer(
            ATTENTION_CLEAR_INTERVAL as f64,
            Box::new(move || {
                if let Some(manager) = me.upgrade() {
                    let _ = manager.attention_timer_handler();
                }
            }),
        )
    }

    /// `new_attention_timer()` (`:211-218`): Creates a new attention clearing timer object
    pub fn new_attention_timer(&self) -> Box<dyn PyTimer> {
        Self::new_attention_timer_for(&self.env, &self.me)
    }

    /// `start_attention_timer()` (`:220-225`): Clears the previous timer and starts a new one
    pub fn start_attention_timer(&self) {
        let _state_lock = self.state_lock.lock();
        self.stop_attention_timer();
        let timer: Arc<dyn PyTimer> = Arc::from(self.new_attention_timer());
        self.flags().attention_clearing_timer = timer.clone();
        timer.start();
    }

    /// `stop_attention_timer()` (`:227-231`): Clears the attention clearing timer if it's
    /// running
    pub fn stop_attention_timer(&self) {
        let _state_lock = self.state_lock.lock();
        let timer = self.attention_clearing_timer();
        if timer.is_alive() {
            timer.cancel();
        }
    }

    /// `link_error_detected(condition, old_value)` (`:233-242`): increments an error counter
    /// once an error gets detected
    pub fn link_error_detected(
        &self,
        condition: Condition,
        old_value: CondState,
    ) -> Result<(), PyErr> {
        if old_value == CondState::Ok {
            // log.debug("Condition %s broke, causing an ERROR state", condition.name)
            if self.flags().expected_state_change.is_none() {
                self.expect_change(StateChange::to(
                    vec![(State::Error, Some(Source::Serial))],
                    Some(&condition.short_msg()),
                ));
            }
            self.error()?;
        }
        Ok(())
    }

    /// `link_error_resolved(condition, old_value)` (`:244-250`): decrements an error counter
    /// once an error gets resolved
    pub fn link_error_resolved(
        &self,
        _condition: Condition,
        old_value: CondState,
    ) -> Result<(), PyErr> {
        if old_value == CondState::Nok {
            // log.debug("Condition %s fixed", condition.name)
            if self.serial.successors_ok() {
                // log.debug("All printer conditions are OK")
                self.error_resolved()?;
            }
        }
        Ok(())
    }

    /// `file_printer_started_printing()` (`:252-259`): If the file printer truly is printing and
    /// we don't know about it yet, let's change our state to PRINTING.
    pub fn file_printer_started_printing(&self) -> Result<(), PyErr> {
        let printing = self
            .module("file_printer", |m| &m.file_printer)?
            .lock()
            .unwrap()
            .printing;
        if printing && self.data().printing_state != Some(State::Printing) {
            self.printing()?;
        }
        Ok(())
    }

    /// `get_state()` (`:261-271`): State manager has three levels of importance, the most
    /// important state is the one returned. The least important is the base state, followed by
    /// printing state and then the override state.
    pub fn get_state(&self) -> State {
        let data = self.data();
        if let Some(override_state) = data.override_state {
            return override_state;
        }
        if let Some(printing_state) = data.printing_state {
            return printing_state;
        }
        data.base_state
    }

    /// `expect_change(change)` (`:273-279`): Pairing state changes with events that could've
    /// caused them is done through expected state changes. This method sets it
    pub fn expect_change(&self, change: StateChange) {
        let _state_lock = self.state_lock.lock();
        self.flags().expected_state_change = Some(change);
    }

    /// `stop_expecting_change()` (`:281-284`): Resets the expected state change
    pub fn stop_expecting_change(&self) {
        let _state_lock = self.state_lock.lock();
        self.flags().expected_state_change = None;
    }

    /// `is_expected()` (`:286-297`): Figure out if the state change we are experiencing was
    /// expected
    pub fn is_expected(&self) -> bool {
        let _state_lock = self.state_lock.lock();
        let state_change = self.flags().expected_state_change.clone();
        let Some(state_change) = state_change else {
            return false;
        };
        let (current_state, last_state) = {
            let data = self.data();
            (data.current_state, data.last_state)
        };
        let expected_to = contains(&state_change.to_states, current_state);
        let expected_from = contains(&state_change.from_states, last_state);
        let has_default_source = state_change.default_source.is_some();
        expected_to || expected_from || has_default_source
    }

    /// `get_expected_source()` (`:299-344`): Figures out who or what could have caused the
    /// state change
    pub fn get_expected_source(&self) -> Option<Source> {
        let _state_lock = self.state_lock.lock();
        // No change expected,
        let state_change = self.flags().expected_state_change.clone()?;
        let (current_state, last_state) = {
            let data = self.data();
            (data.current_state, data.last_state)
        };

        // Get the expected sources
        let mut source_from = None;
        let mut source_to = None;
        if contains(&state_change.from_states, last_state) {
            source_from = source_of(&state_change.from_states, last_state);
        }
        if contains(&state_change.to_states, current_state) {
            source_to = source_of(&state_change.to_states, current_state);
        }

        // If there are conflicting sources, pick the one, paired with
        // from_state as this is useful for leaving states like
        // ATTENTION and ERROR
        let mut source = match (source_from, source_to) {
            (Some(from), Some(to)) if to != from => Some(from),
            // no conflict here, the sources are the same,
            // or one or both of them are None
            // make a list throwing out Nones and get the next item
            // (the first one)
            _ => source_from.or(source_to),
        };

        if source.is_none() {
            source = state_change.default_source;
        }

        // log.debug("Source has been determined to be %s. Default was: %s, "
        //           "from: %s, to: %s", source, state_change.default_source,
        //           source_from, source_to)

        source
    }

    /// `state_may_have_changed()` (`:346-402`): Should be called after every internal state
    /// change. If the internal state change changed the external reported state, updates the
    /// state history and lets everyone know the state change details.
    pub fn state_may_have_changed(&self) {
        let _state_lock = self.state_lock.lock();
        // Did our internal state change cause a reported state change?
        // If yes, update state stuff
        let state = self.get_state();
        if state == self.data().current_state {
            return;
        }
        self.flags().believe_not_printing = false;
        {
            let mut data = self.data();
            data.last_state = data.current_state;
            data.current_state = state;
            append_history(&mut data, state);
        }
        // log.debug("Changing state from %s to %s", self.data.last_state,
        //           self.data.current_state)

        // Now let's find out if the state change was expected
        // and what parameters can we deduce from that
        let mut command_id = None;
        let mut source = None;
        let mut reason = None;
        let mut ready = false;

        // if self.data.printing_state is not None:
        //     log.debug("We are printing - %s", self.data.printing_state)
        // if self.data.override_state is not None:
        //     log.debug("State is overridden by %s", self.data.override_state)

        // If the state changed to something expected,
        // then send the information about it
        if self.is_expected() {
            let expected = self.expected_state_change();
            if let Some(expected) = &expected {
                if expected.command_id.is_some() {
                    command_id = expected.command_id;
                }
            }
            source = self.get_expected_source();
            if let Some(expected) = expected {
                reason = expected.reason;
                ready = expected.ready;
            }
            // if reason is not None:
            //     log.debug("Reason for %s: %s", self.get_state(), reason)
        } else {
            // log.debug("Unexpected state change. This is weird")
        }
        self.flags().expected_state_change = None;

        self.pre_state_change_signal.send(&command_id);

        let (from_state, to_state) = {
            let data = self.data();
            (data.last_state, data.current_state)
        };
        self.state_changed_signal.send(&StateChanged {
            from_state,
            to_state,
            command_id,
            source,
            reason,
            ready,
        });
        self.post_state_change_signal.send(&());
    }

    /// `fan_error(sender, match)` (`:404-420`): Even though using these two callables is more
    /// complicated, I think the majority of the implementation got condensed into here
    pub fn fan_error(&self, fired: &Fired) -> Result<(), PyErr> {
        let fan_name = fired
            .r#match
            .as_ref()
            .and_then(|m| m.named("fan_name"))
            .map(str::to_owned);
        self.flags().fan_error_name = fan_name.clone();
        self.serial_parser
            .add_decoupled_handler(&FAN_REGEX, &self.fan_error_resolver)?;

        // log.debug("%s fan error has been observed.", self.fan_error_name)
        self.expect_change(StateChange::to(
            vec![(State::Attention, Some(Source::Firmware))],
            Some(&format!("{} fan error", py_str(fan_name.as_deref()))),
        ));

        let state = self.get_state();
        if ![State::Printing, State::Error].contains(&state) {
            self.attention()?;
        }
        Ok(())
    }

    /// `mmu_error_changed()` (`:422-438`): If the MMU error has changed, enter attention if the
    /// error is not None, attempt to leave attention otherwise
    pub fn mmu_error_changed(&self) -> Result<(), PyErr> {
        let current_error_code = self
            .module("mmu_observer", |m| &m.mmu_observer)?
            .lock()
            .unwrap()
            .current_error_code
            .clone();
        match current_error_code {
            None => {
                self.expect_change(StateChange::to(
                    vec![(State::Attention, Some(Source::Slot))],
                    None,
                ));
                self.clear_attention_inner()?;
            }
            Some(code) => {
                self.expect_change(StateChange::to(
                    vec![(State::Attention, Some(Source::Slot))],
                    Some(&code),
                ));
                self.attention()?;
            }
        }
        self.stop_expecting_change();
        Ok(())
    }

    /// `fan_error_resolver(sender, match)` (`:441-470`): If the fan speeds are indicative of a
    /// fan error being resolved clears the fan error
    ///
    /// This is very rudimentary, it only counts with one fan failing at a time, and it will quit
    /// the attention only if the firmware/user spins up the fan that's been reported or on print
    /// resume and stop weird edge cases expected
    pub fn fan_error_resolver(&self, fired: &Fired) -> Result<(), PyErr> {
        let group = |name: &str| -> Result<i64, PyErr> {
            let text = fired.r#match.as_ref().and_then(|m| m.named(name));
            py_int(text)
        };
        let hotend_fan_rpm = group("hotend_rpm")?;
        let hotend_fan_power = group("hotend_power")?;
        let print_fan_rpm = group("print_rpm")?;
        let print_fan_power = group("print_power")?;

        let hotend_fan_works = hotend_fan_rpm > hotend_fan_power && hotend_fan_power > 0;
        let print_fan_works = print_fan_rpm > print_fan_power && print_fan_power > 0;
        let fan_name = self.fan_error_name();

        let name = fan_name.as_deref();
        if (matches!(name, Some("Extruder") | Some("Hotend")) && hotend_fan_works)
            || (name == Some("Print") && print_fan_works)
        {
            self.expect_change(StateChange::from(
                vec![(State::Attention, Some(Source::User))],
                Some(&format!("{} fan error resolved", py_str(name))),
            ));
            self.cancel_fan_error()?;
            self.clear_attention()?;
            if self.data().printing_state == Some(State::Paused) {
                self.flags().resuming_from_fan_error = true;
            }
        }
        Ok(())
    }

    /// `_cancel_fan_error()` (`:472-476`): Removes the fan error
    fn cancel_fan_error(&self) -> Result<(), PyErr> {
        self.flags().fan_error_name = None;
        self.serial_parser
            .remove_handler(&FAN_ERROR_REGEX, &self.fan_error_resolver)
    }

    /// `error_handler()` (`:478-487`): Handle a generic error message. Start waiting for a
    /// reason an error was raised. If that times out, sets just a generic error
    pub fn error_handler(&self) {
        if self.data().override_state != Some(State::Error) {
            self.data().awaiting_error_reason = true;
            let me = self.me.clone();
            self.env.start_thread(Box::new(move || {
                if let Some(manager) = me.upgrade() {
                    manager.error_reason_waiter();
                }
            }));
        }
    }

    /// `error_reason_handler(sender, match)` (`:489-503`): Handle a specific error, which
    /// requires printer reset
    pub fn error_reason_handler(&self, fired: &Fired) -> Result<(), PyErr> {
        let groups = fired.r#match.as_deref();
        // End the previous reason waiting thread
        self.error_reason_event.set();
        self.error_reason_event.clear();

        let reason = StateManager::parse_error_reason(groups);
        self.expect_change(StateChange::to(
            vec![(State::Error, Some(Source::Marlin))],
            Some(&reason),
        ));

        self.hw
            .set_state(CondState::Nok)
            .map_err(|e| PyErr::ValueError(e.to_string()))
    }

    /// `attention_reason_handler(sender, match)` (`:505-530`): Handle a message, that is sure
    /// to cause an ATTENTION state use it as the reason for going into that state
    pub fn attention_reason_handler(&self, fired: &Fired) -> Result<(), PyErr> {
        let groups = fired.r#match.as_deref();
        // `groups[name]` is truthy: a group that took part with some text
        let truthy = |name: &str| {
            groups
                .and_then(|m| m.named(name))
                .is_some_and(|text| !text.is_empty())
        };

        let mut reason = "unknown".to_owned();
        if truthy("mbl_didnt_trigger") {
            reason = "Bed leveling failed. Sensor didn't trigger. \
                      Is there debris on the nozzle?"
                .to_owned();
        } else if truthy("mbl_too_high") {
            reason = "Bed leveling failed. Sensor triggered too high. ".to_owned();
        } else if truthy("tm_error") {
            let mut end_text = "Resolve the error and reset the printer.";
            if self.data().printing_state == Some(State::Printing) {
                end_text = "Print paused.";
            }
            reason = format!(
                "The nozzle temperature has deviated too far \
                 from the expected one. {end_text}"
            );
            self.flags().tm_ignore_pause = true;
        }

        self.expect_change(StateChange::to(
            vec![(State::Attention, Some(Source::Marlin))],
            Some(&reason),
        ));
        Ok(())
    }

    /// `filter_pause_events()` (`:532-541`): Filters the action: paused events, notifies the
    /// rest
    ///
    /// This is a giant workaround, this state machine should be separated from the state manager
    pub fn filter_pause_events(&self) -> Result<(), PyErr> {
        if self.tm_ignore_pause() {
            return Ok(());
        }

        self.pause_signal.send(&());
        self.paused()
    }

    /// `clear_tm_error(_, match)` (`:543-546`): Clear the TM error flag
    pub fn clear_tm_error(&self, _fired: &Fired) {
        self.flags().tm_ignore_pause = false;
    }

    /// `power_panic_observed()` (`:548-550`): Set the power panic flag
    pub fn power_panic_observed(&self) {
        self.flags().in_power_panic = true;
    }

    /// `reset_power_panic()` (`:552-554`): Reset the power panic flag
    pub fn reset_power_panic(&self) {
        self.flags().in_power_panic = false;
    }

    /// `parse_error_reason(groups)` (`:556-586`): Provided error parsed groups, put together a
    /// reason explaining why it occurred
    /// :param groups: re match group dictionary
    /// :return: a reason string
    pub fn parse_error_reason(groups: Option<&Match>) -> String {
        let group = |name: &str| groups.and_then(|m| m.named(name));
        let mut reason = String::new();
        if group("temp").is_some() {
            if group("mintemp").is_some() {
                reason += "Mintemp";
            } else if group("maxtemp").is_some() {
                reason += "Maxtemp";
            }
            reason += " triggered by the ";
            if group("bed").is_some() {
                reason += "heatbed thermistor.";
            } else {
                reason += "hotend thermistor.";
            }
        } else if group("runaway").is_some() {
            if group("hotend_runaway").is_some() {
                reason = "Hotend".to_owned();
            } else if group("heatbed_runaway").is_some() {
                reason = "Heatbed".to_owned();
            } else if group("preheat_hotend").is_some() {
                reason = "Hotend preheat".to_owned();
            } else if group("preheat_heatbed").is_some() {
                reason = "Heatbed preheat".to_owned();
            }
            reason += " thermal runaway.";
        }
        reason += " Manual restart required!";
        reason
    }

    /// `error_reason_waiter()` (`:588-600`): Waits for an error reason to be provided. If it
    /// times out, it will warn the user and send "404 reason not found" as the reason.
    pub fn error_reason_waiter(&self) {
        if !self
            .error_reason_event
            .wait(Some(self.env.error_reason_timeout()))
        {
            // log.warning("Did not capture any explanation for the error state")
            self.expect_change(StateChange::to(
                vec![(State::Error, Some(Source::Marlin))],
                Some("404 Reason not found"),
            ));
            let _ = self.hw.set_state(CondState::Nok);
        }
        self.data().awaiting_error_reason = false;
    }

    // --- State changing methods ---

    /// `stopped_or_not_printing()` (`:604-615`): Depending on state, clears the printing state
    /// or sets the printing state to STOPPED
    pub fn stopped_or_not_printing(&self) -> Result<(), PyErr> {
        if self.believe_not_printing() {
            let printing_state = self.data().printing_state;
            if matches!(printing_state, Some(State::Printing) | Some(State::Paused)) {
                self.stopped()
            } else {
                self.not_printing()
            }
        } else {
            self.flags().believe_not_printing = true;
            Ok(())
        }
    }

    /// `reset()` (`:617-626`): On printer reset, the printer is not idle yet, so set the base
    /// state to busy. After reset it surely can't carry on printing so take care of that as well
    pub fn reset(&self) -> Result<(), PyErr> {
        self.hw
            .set_state(CondState::Ok)
            .map_err(|e| PyErr::ValueError(e.to_string()))?;
        self.busy()?;
        self.stopped_or_not_printing()
    }

    /// `printing()` (`:628-642`): If not printing or paused, sets printing state to PRINTING
    // This state change can change the state to "PRINTING"
    pub fn printing(&self) -> Result<(), PyErr> {
        self.influenced(
            Some(StateChange::to(
                vec![(State::Printing, Some(Source::User))],
                None,
            )),
            || {
                // log.debug("Should be PRINTING")
                let mut data = self.data();
                if matches!(data.printing_state, None | Some(State::Paused)) {
                    self.flags().unsure_whether_printing = false;
                    data.printing_state = Some(State::Printing);
                } else {
                    // log.debug("Ignoring switch to PRINTING base: %s, printing: %s",
                    //           self.data.base_state, self.data.printing_state)
                }
                Ok(())
            },
        )
    }

    /// `not_printing()` (`:644-656`): We know we're not printing, keeps FINISHED and STOPPED
    /// because the user needs to confirm those manually now
    pub fn not_printing(&self) -> Result<(), PyErr> {
        self.influenced(
            Some(StateChange::from(
                vec![
                    (State::Printing, Some(Source::Marlin)),
                    (State::Paused, Some(Source::Marlin)),
                ],
                None,
            )),
            || {
                self.flags().unsure_whether_printing = false;
                let mut data = self.data();
                if !matches!(
                    data.printing_state,
                    Some(State::Finished) | Some(State::Stopped)
                ) {
                    data.printing_state = None;
                }
                Ok(())
            },
        )
    }

    /// `finished()` (`:658-663`): Sets the printing state to FINISHED if we are printing
    pub fn finished(&self) -> Result<(), PyErr> {
        self.influenced(
            Some(StateChange::to(
                vec![(State::Finished, Some(Source::Marlin))],
                None,
            )),
            || {
                let mut data = self.data();
                if data.printing_state == Some(State::Printing) {
                    self.flags().print_ended_at = Some(self.env.monotonic());
                    data.printing_state = Some(State::Finished);
                }
                Ok(())
            },
        )
    }

    /// `ready()` (`:665-669`): If we were IDLE, sets te base state to READY
    pub fn ready(&self) -> Result<(), PyErr> {
        self.influenced(
            Some(StateChange::to(
                vec![(State::Ready, Some(Source::User))],
                None,
            )),
            || {
                let mut data = self.data();
                if data.base_state == State::Idle {
                    data.base_state = State::Ready;
                }
                Ok(())
            },
        )
    }

    /// `idle()` (`:671-675`): If we were READY, sets te base state to IDLE
    pub fn idle(&self) -> Result<(), PyErr> {
        self.influenced(
            Some(StateChange::to(
                vec![(State::Idle, Some(Source::User))],
                None,
            )),
            || {
                let mut data = self.data();
                if data.base_state == State::Ready {
                    data.base_state = State::Idle;
                }
                Ok(())
            },
        )
    }

    /// `busy()` (`:677-681`): If we were idle, sets te base state to BUSY
    pub fn busy(&self) -> Result<(), PyErr> {
        self.influenced(
            Some(StateChange::to(
                vec![(State::Busy, Some(Source::Marlin))],
                None,
            )),
            || {
                let mut data = self.data();
                if matches!(data.base_state, State::Idle | State::Ready) {
                    data.base_state = State::Busy;
                }
                Ok(())
            },
        )
    }

    /// `paused()` (`:683-692`): If we were printing, sets the printing state to PAUSED
    // Cannot distinguish pauses from the user and the gcode
    pub fn paused(&self) -> Result<(), PyErr> {
        self.influenced(
            Some(StateChange::to(
                vec![(State::Paused, Some(Source::User))],
                None,
            )),
            || {
                let mut data = self.data();
                if matches!(data.printing_state, Some(State::Printing) | None) {
                    self.flags().unsure_whether_printing = false;
                    data.printing_state = Some(State::Paused);
                }

                if self.flags().fan_error_name.is_some() {
                    data.override_state = Some(State::Attention);
                }
                Ok(())
            },
        )
    }

    /// `resumed()` (`:694-705`): If we were paused, sets the printing state to PRINTING
    pub fn resumed(&self) -> Result<(), PyErr> {
        self.influenced(
            Some(StateChange::to(
                vec![(State::Printing, Some(Source::User))],
                None,
            )),
            || {
                {
                    let mut data = self.data();
                    if data.printing_state == Some(State::Paused) {
                        self.flags().unsure_whether_printing = false;
                        data.printing_state = Some(State::Printing);
                    }
                }

                if self.flags().fan_error_name.is_some() {
                    self.cancel_fan_error()?;
                }

                if self.resuming_from_fan_error() {
                    self.flags().resuming_from_fan_error = false;
                }
                Ok(())
            },
        )
    }

    /// `stopped()` (`:707-718`): If we were printing or paused, sets the printing state to
    /// STOPPED
    pub fn stopped(&self) -> Result<(), PyErr> {
        self.influenced(
            Some(StateChange::from(
                vec![(State::Printing, Some(Source::User))],
                None,
            )),
            || {
                {
                    let mut data = self.data();
                    if matches!(
                        data.printing_state,
                        Some(State::Printing) | Some(State::Paused)
                    ) {
                        let mut flags = self.flags();
                        flags.unsure_whether_printing = false;
                        flags.print_ended_at = Some(self.env.monotonic());
                        data.printing_state = Some(State::Stopped);
                    }
                }

                if self.flags().fan_error_name.is_some() {
                    self.cancel_fan_error()?;
                }
                Ok(())
            },
        )
    }

    /// `instruction_confirmed()` (`:720-751`): Instruction confirmation shall clear all
    /// temporary states. Starts at the least important so it generates only one state change
    pub fn instruction_confirmed(&self) -> Result<(), PyErr> {
        self.influenced(
            Some(StateChange::new(
                None,
                Some(vec![(State::Idle, Some(Source::Marlin))]),
                Some(vec![
                    (State::Attention, Some(Source::User)),
                    (State::Error, Some(Source::Marlin)),
                    (State::Busy, Some(Source::Hw)),
                    (State::Finished, Some(Source::Marlin)),
                    (State::Stopped, Some(Source::Marlin)),
                ]),
                None,
                None,
                false,
            )),
            || {
                if self.unsure_whether_printing() {
                    return Ok(());
                }

                {
                    let mut data = self.data();
                    if data.base_state == State::Busy {
                        data.base_state = State::Idle;
                    }

                    if matches!(
                        data.printing_state,
                        Some(State::Stopped) | Some(State::Finished)
                    ) && data.override_state != Some(State::Attention)
                    {
                        let Some(print_ended_at) = self.print_ended_at() else {
                            return Err(PyErr::TypeError(
                                "unsupported operand type(s) for +: 'NoneType' and 'int'"
                                    .to_owned(),
                            ));
                        };
                        if self.env.monotonic() > print_ended_at + PRINT_END_TIMEOUT as f64 {
                            data.printing_state = None;

                            // Make sure that if we just finished a print, or we
                            // stopped one, we return to IDLE
                            if data.base_state == State::Ready {
                                data.base_state = State::Idle;
                            }
                        }
                    }
                }

                self.clear_attention_inner()
            },
        )
    }

    /// `_attention_timer_handler()` (`:753-760`): Handles the attention timer running out.
    fn attention_timer_handler(&self) -> Result<(), PyErr> {
        let _state_lock = self.state_lock.lock();
        self.expect_change(StateChange::from(
            vec![(State::Attention, Some(Source::Marlin))],
            Some(
                "The ATTENTION state has stopped being \
                 reported by the printer",
            ),
        ));
        self.clear_attention()
    }

    /// `_attention_timer_handler()`, for a test that runs the timer out.
    pub fn run_attention_timer_out(&self) -> Result<(), PyErr> {
        self.attention_timer_handler()
    }

    /// `_clear_attention()` (`:762-773`): Clears the ATTENTION state, if the conditions are
    /// right
    fn clear_attention_inner(&self) -> Result<(), PyErr> {
        if self.data().override_state != Some(State::Attention) {
            return Ok(());
        }
        if self.flags().fan_error_name.is_some() {
            return Ok(());
        }
        let current_error_code = self
            .module("mmu_observer", |m| &m.mmu_observer)?
            .lock()
            .unwrap()
            .current_error_code
            .clone();
        if current_error_code.is_some() {
            return Ok(());
        }

        // log.debug("Clearing ATTENTION")
        self.data().override_state = None;
        self.stop_attention_timer();
        Ok(())
    }

    /// `clear_attention()` (`:775-778`): Calls the internal method for clearing the attention
    /// state
    pub fn clear_attention(&self) -> Result<(), PyErr> {
        self.influenced(
            Some(StateChange::from(
                vec![(State::Attention, Some(Source::User))],
                None,
            )),
            || self.clear_attention_inner(),
        )
    }

    /// `attention()` (`:780-794`): Sets the override state to ATTENTION
    pub fn attention(&self) -> Result<(), PyErr> {
        self.influenced(
            Some(StateChange::to(
                vec![(State::Attention, Some(Source::User))],
                None,
            )),
            || {
                if self.resuming_from_fan_error() {
                    self.expect_change(StateChange::to(
                        vec![(State::Attention, Some(Source::Marlin))],
                        Some("Most likely a false positive. Sorry about that 😅"),
                    ));
                }
                self.start_attention_timer();

                // log.debug("Overriding the state with ATTENTION")
                // log.warning("State was %s", self.get_state())
                self.data().override_state = Some(State::Attention);
                Ok(())
            },
        )
    }

    /// `error()` (`:796-800`): Sets the override state to ERROR
    pub fn error(&self) -> Result<(), PyErr> {
        self.influenced(
            Some(StateChange::to(
                vec![(State::Error, Some(Source::Wui))],
                None,
            )),
            || {
                // log.debug("Overriding the state with ERROR")
                self.data().override_state = Some(State::Error);
                Ok(())
            },
        )
    }

    /// `error_resolved()` (`:802-808`): Removes the override ERROR state
    pub fn error_resolved(&self) -> Result<(), PyErr> {
        self.influenced(
            Some(StateChange::from(
                vec![(State::Error, Some(Source::User))],
                None,
            )),
            || {
                let is_error = self.data().override_state == Some(State::Error);
                if is_error && self.serial.successors_ok() {
                    // log.debug("Cancelling the ERROR state override")
                    self.data().override_state = None;
                }
                Ok(())
            },
        )
    }

    /// `serial_error()` (`:810-819`): Also sets the override state to ERROR but has a different
    /// default source
    pub fn serial_error(&self) -> Result<(), PyErr> {
        self.influenced(
            Some(StateChange::to(
                vec![(State::Error, Some(Source::Serial))],
                Some("Communication with the printer has failed"),
            )),
            || {
                // log.debug("Serial ERROR overrode state")
                self.data().override_state = Some(State::Error);
                Ok(())
            },
        )
    }

    /// `serial_error_resolved()` (`:821-829`): Resets the error state if there is any
    pub fn serial_error_resolved(&self) -> Result<(), PyErr> {
        self.influenced(
            Some(StateChange::to(
                vec![(State::Idle, Some(Source::Serial))],
                Some(
                    "Re-established the communication \
                     with the printer",
                ),
            )),
            || {
                let mut data = self.data();
                if data.override_state == Some(State::Error) {
                    // log.debug("Serial ERROR resolved, removing override")
                    data.override_state = None;
                }
                Ok(())
            },
        )
    }
}

/// `f"{value}"` of an optional `str`: `None` for `None`.
fn py_str(value: Option<&str>) -> String {
    value.unwrap_or("None").to_owned()
}

/// `int(text)` of a group of digits (the fan patterns' `\d+`); `int(None)` is a `TypeError`.
fn py_int(text: Option<&str>) -> Result<i64, PyErr> {
    let Some(text) = text else {
        return Err(PyErr::TypeError(
            "int() argument must be a string, a bytes-like object or a real number, not \
             'NoneType'"
                .to_owned(),
        ));
    };
    text.trim()
        .parse::<i64>()
        .map_err(|_| PyErr::ValueError(format!("invalid literal for int() with base 10: '{text}'")))
}

#[cfg(test)]
mod tests;
