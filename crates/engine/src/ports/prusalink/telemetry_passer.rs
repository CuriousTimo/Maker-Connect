//! PrusaLink's `printer_adapter/telemetry_passer.py` (`reference/Prusa-Link`, `171148ce`): The
//! frequency at which we send telemetry is being determined by quite a lot of factore. This
//! module takes care of monitoring, how often to send telemetry and what actual telemetry to send
//! (#250, section F2).
//!
//! **Differences:**
//! 1. `Settings.instance` (`pass_telemetry`, `:151`, `:159`) is a [`PasserSettings`] given to
//!    [`TelemetryPasser::new`]: the printer module's settings, or the tests' mock. (Under option 3
//!    the two checks were left out; the owner took that back on 2026-12-01 for the decision of
//!    2026-11-20.)
//! 2. `metaclass=MCSingleton` (`:84`): one passer per printer module (section A).
//! 3. A pydantic `Telemetry` model is handled as its tree ([`Telemetry::to_tree`],
//!    [`Telemetry::from_tree`]): the source walks models and dicts by the same paths
//!    (`_get_multi`, `_set_multi`), and `_path_to_model` maps a dict path to the model's
//!    (`slot.N` is `slot.slots.N` in the model). Setting a field the model does not have
//!    (pydantic's `ValueError`) is not covered: every path comes from a `Telemetry`'s own
//!    `dict()`.
//! 4. `self.model.latest_telemetry` is the model's [`Telemetry`]; the passer writes it back after
//!    each change, where the source changes the one object in place.
//! 5. The model is the printer module's [`Shared`] [`Model`] (`job.rs`, difference 4).
//! 6. `printer: Printer` (`:87`) is what the passer uses of the SDK's `Printer`,
//!    [`TelemetryPrinter`]; the tests give their own.
//!
//! **Not covered:** logging (`log.debug`): kept as comments.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, Weak};

use maker_connect_gcode_metadata::py::PyErr;
use maker_connect_sdk::consts::State;
use maker_connect_sdk::printer::Printer;
use serde_json::{Map, Value};

use super::consts::{
    JITTER_THRESHOLD, MMU_SLOTS, PRINTING_STATES, TELEMETRY_IDLE_INTERVAL,
    TELEMETRY_PRINTING_INTERVAL, TELEMETRY_REFRESH_INTERVAL, TELEMETRY_SLEEP_AFTER,
    TELEMETRY_SLEEPING_INTERVAL,
};
use super::heap::Shared;
use super::model::Model;
use super::model_classes::Telemetry;
use super::pydantic::deep_update;
use super::util::{loop_until, time, walk_dict};
use crate::ports::python::py_threading::{Event, RLock, RuntimeError, Thread};

/// What the passer uses of `Settings.instance` (difference 1).
pub trait PasserSettings: Send + Sync {
    /// `Settings.instance.use_connect()`
    fn use_connect(&self) -> bool;
    /// `Settings.instance.is_wizard_needed()`
    fn is_wizard_needed(&self) -> bool;
}

impl PasserSettings for Mutex<super::config::Settings> {
    fn use_connect(&self) -> bool {
        self.lock().unwrap().use_connect()
    }
    fn is_wizard_needed(&self) -> bool {
        self.lock().unwrap().is_wizard_needed()
    }
}

/// What the passer uses of the SDK's `Printer` (difference 6).
pub trait TelemetryPrinter: Send + Sync {
    /// `printer.is_initialised()`
    fn is_initialised(&self) -> bool;
    /// `printer.queue.qsize()`
    fn qsize(&self) -> usize;
    /// `printer.telemetry(**telemetry)`
    fn telemetry(&self, telemetry: Map<String, Value>);
    /// `printer.mmu_enabled`
    fn mmu_enabled(&self) -> bool;
}

impl TelemetryPrinter for Printer {
    fn is_initialised(&self) -> bool {
        Printer::is_initialised(self)
    }
    fn qsize(&self) -> usize {
        self.queue.qsize()
    }
    fn telemetry(&self, telemetry: Map<String, Value>) {
        Printer::telemetry(self, None, None, telemetry)
    }
    fn mmu_enabled(&self) -> bool {
        // `if not self.printer.mmu_enabled`: `None` is false
        self.attrs().mmu_enabled == Some(true)
    }
}

/// `QUEUE_LENGTH_LIMIT` (`:39`): beyond this many things waiting to get sent by the SDK, we'll
/// stop sending telemetry
pub const QUEUE_LENGTH_LIMIT: usize = 4;

/// `Modifier` (`:42-49`): The modifiers for telemetry
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Modifier {
    FilterIdle,       // Filtered when idle
    FilterPrinting,   // Filtered when printing
    FilterMmuOff,     // Filtered when MMU is disconnected
    JitterTemp,       // Temperature jitter filtr preset
    ActivateIdle,     // Wakes up fast telemetry when idle
    ActivatePrinting, // Same but when printing
}

type KeyPath = Vec<String>;

/// `MODIFIERS` (`:52-81`): Important - all filter paths are in the dict format; model is
/// different in structure, the paths are mapped using a mapping below
pub static MODIFIERS: LazyLock<Vec<(KeyPath, Vec<Modifier>)>> = LazyLock::new(|| {
    use Modifier::*;
    let path = |keys: &[&str]| keys.iter().map(|k| (*k).to_owned()).collect::<KeyPath>();
    let mut modifiers = vec![
        (path(&["target_nozzle"]), vec![ActivateIdle]),
        (path(&["target_bed"]), vec![ActivateIdle]),
        (path(&["axis_x"]), vec![ActivateIdle, FilterPrinting]),
        (path(&["axis_y"]), vec![ActivateIdle, FilterPrinting]),
        (path(&["axis_z"]), vec![ActivateIdle]),
        (path(&["target_fan_print"]), vec![ActivateIdle]),
        (path(&["speed"]), vec![ActivateIdle, ActivatePrinting]),
        (path(&["temp_nozzle"]), vec![JitterTemp]),
        (path(&["temp_bed"]), vec![JitterTemp]),
        (path(&["time_printing"]), vec![FilterIdle]),
        (path(&["time_remaining"]), vec![FilterIdle]),
        (path(&["progress"]), vec![FilterIdle]),
        (path(&["inaccurate_estimates"]), vec![FilterIdle]),
        (path(&["slot"]), vec![FilterMmuOff]),
        // ("a", "b") - applies to a key b in a subtree a
        // ("a") - applies to "a", so if it's filtered, its children are too
    ];
    for i in 1..=MMU_SLOTS {
        // Add jitter temps to every slot temp value
        modifiers.push((
            vec!["slot".to_owned(), i.to_string(), "temp".to_owned()],
            vec![JitterTemp],
        ));
    }
    modifiers
});

/// `MODIFIERS.get(key_path, set())`
fn modifiers_of(key_path: &[String]) -> Vec<Modifier> {
    MODIFIERS
        .iter()
        .find(|(path, _)| path.as_slice() == key_path)
        .map(|(_, modifiers)| modifiers.clone())
        .unwrap_or_default()
}

/// `_path_to_model(key_path)` (`:348-363`): As the ORM is now different from the dict structure,
/// this maps the key path to the model. `MAPPING` (`:73-79`): `slot` -> `N` ->
/// `("slot", "slots", N)` for the slots `1..=MMU_SLOTS`.
pub fn path_to_model(key_path: &[String]) -> Result<KeyPath, PyErr> {
    let mut iterable_path = key_path.iter();
    // sub_mapping = MAPPING
    let Some(first) = iterable_path.next() else {
        return Err(PyErr::ValueError("Mapping seems to be invalid".to_owned()));
    };
    if first != "slot" {
        return Ok(key_path.to_vec());
    }
    let Some(second) = iterable_path.next() else {
        // no break or return encountered
        return Err(PyErr::ValueError("Mapping seems to be invalid".to_owned()));
    };
    let is_slot = second
        .parse::<i64>()
        .is_ok_and(|n| (1..=MMU_SLOTS).contains(&n) && n.to_string() == *second);
    if !is_slot {
        return Ok(key_path.to_vec());
    }
    let mut result = vec!["slot".to_owned(), "slots".to_owned(), second.clone()];
    result.extend(iterable_path.cloned());
    Ok(result)
}

/// A dict or a model (as its tree, difference 3).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Dict,
    Model,
}

/// `_get_correct_path(structure, key_path)` (`:284-290`)
fn correct_path(kind: Kind, key_path: &[String]) -> Result<KeyPath, PyErr> {
    match kind {
        Kind::Dict => Ok(key_path.to_vec()),
        Kind::Model => path_to_model(key_path),
    }
}

fn unsupported() -> PyErr {
    PyErr::TypeError("Unsupported type for traversing".to_owned())
}

/// `_get_multi(structure, key)` (`:276-282`): `None` is an absent key or a `null`.
fn get_multi<'a>(structure: &'a Value, key: &str) -> Result<Option<&'a Value>, PyErr> {
    match structure {
        Value::Object(map) => Ok(map.get(key).filter(|value| !value.is_null())),
        _ => Err(unsupported()),
    }
}

/// `_update_by_path(target, source, key_path, set_none=False)` (`:292-325`): Sets a value in the
/// model, allow setting none, or pushing more data; key path is auto mapped, provide the dict
/// equivalent one
fn update_by_path(
    kind: Kind,
    target: &mut Map<String, Value>,
    source: &Map<String, Value>,
    key_path: &[String],
    set_none: bool,
) -> Result<(), PyErr> {
    let model_path = correct_path(kind, key_path)?;
    let Some((last, path)) = model_path.split_last() else {
        return Err(PyErr::Other(
            "IndexError",
            "tuple index out of range".to_owned(),
        ));
    };

    let mut target = target;
    let mut source = source;
    for key in path {
        let next_source = source.get(key).filter(|value| !value.is_null());
        let Some(next_source) = next_source else {
            // Source has less depth than target
            if set_none {
                target.insert(key.clone(), Value::Null);
            }
            return Ok(());
        };
        let has_target = target.get(key).is_some_and(|value| !value.is_null());
        if !has_target {
            target.insert(key.clone(), next_source.clone());
            return Ok(()); // We have set a subtree, we're done
        }
        let (Value::Object(next_source), Some(Value::Object(next_target))) =
            (next_source, target.get_mut(key))
        else {
            return Err(PyErr::TypeError(
                "Source and target differ in structure".to_owned(),
            ));
        };
        source = next_source;
        target = next_target;
    }
    let value = source.get(last).filter(|value| !value.is_null()).cloned();
    if value.is_none() && !set_none {
        return Ok(()); // We don't want to set None, only add more data
    }
    target.insert(last.clone(), value.unwrap_or(Value::Null));
    Ok(())
}

/// `_reset_by_path(target, key_path)` (`:327-336`): Resets a value in the model, does so only
/// for the node at the end of the supplied path
fn reset_by_path(
    kind: Kind,
    target: &mut Map<String, Value>,
    key_path: &[String],
) -> Result<(), PyErr> {
    let model_path = correct_path(kind, key_path)?;
    let Some((last, path)) = model_path.split_last() else {
        return Ok(());
    };
    let mut target = target;
    for key in path {
        match target.get_mut(key) {
            Some(Value::Object(next)) => target = next,
            Some(Value::Null) | None => return Ok(()),
            Some(_) => return Err(unsupported()),
        }
    }
    target.insert(last.clone(), Value::Null);
    Ok(())
}

/// `_get_by_path(source, key_path)` (`:338-346`): Gets a value from model or dict
fn get_by_path(
    kind: Kind,
    source: &Map<String, Value>,
    key_path: &[String],
) -> Result<Option<Value>, PyErr> {
    let model_path = correct_path(kind, key_path)?;
    let mut source = &Value::Object(source.clone());
    for key in &model_path {
        match get_multi(source, key)? {
            Some(next) => source = next,
            None => return Ok(None),
        }
    }
    Ok(Some(source.clone()))
}

/// The attributes `__init__` sets (`:91-107`) behind `self.lock`.
struct Inner {
    sleeping: bool,
    telemetry_interval: f64,
    full_refresh_at: f64,
    active_filters: HashSet<Modifier>,
    last_sent: Map<String, Value>,
    to_send: Map<String, Value>,
    /// `self._latest_full`, a `Telemetry` model as its tree
    latest_full: Map<String, Value>,
    last_activity_at: f64,
}

/// `TelemetryPasser` (`:84-417`): Tasked with passing the correct telemetry with the correct
/// timing
pub struct TelemetryPasser {
    pub model: Shared<Model>,
    pub printer: Arc<dyn TelemetryPrinter>,
    pub settings: Arc<dyn PasserSettings>,
    pub lock: RLock,
    pub notify_evt: Arc<Event>,
    running: AtomicBool,
    pub thread: Thread,
    inner: Mutex<Inner>,
    me: Weak<TelemetryPasser>,
}

impl TelemetryPasser {
    /// `__init__(model, printer)` (`:87-107`)
    pub fn new(
        model: Shared<Model>,
        printer: Arc<dyn TelemetryPrinter>,
        settings: Arc<dyn PasserSettings>,
    ) -> Arc<TelemetryPasser> {
        model.lock().unwrap().latest_telemetry = Telemetry::default();
        Arc::new_cyclic(|me| TelemetryPasser {
            model,
            printer,
            settings,
            lock: RLock::new(),
            notify_evt: Arc::new(Event::new()),
            running: AtomicBool::new(true),
            // name="telemetry_passer"
            thread: Thread::new(false),
            inner: Mutex::new(Inner {
                sleeping: false,
                telemetry_interval: TELEMETRY_SLEEPING_INTERVAL as f64,
                full_refresh_at: 0.0,
                active_filters: HashSet::new(),
                last_sent: Map::new(),
                to_send: Map::new(),
                latest_full: Telemetry::default().to_tree(),
                last_activity_at: time(),
            }),
            me: me.clone(),
        })
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap()
    }

    /// `self.running`
    pub fn running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    /// `self.sleeping`
    pub fn sleeping(&self) -> bool {
        self.inner().sleeping
    }

    /// `self.sleeping = value`
    pub fn set_sleeping(&self, value: bool) {
        self.inner().sleeping = value;
    }

    /// `self.last_activity_at`
    pub fn last_activity_at(&self) -> f64 {
        self.inner().last_activity_at
    }

    /// `self.full_refresh_at`
    pub fn full_refresh_at(&self) -> f64 {
        self.inner().full_refresh_at
    }

    /// `self.telemetry_interval`
    pub fn telemetry_interval(&self) -> f64 {
        self.inner().telemetry_interval
    }

    /// `self.last_activity_at = value`
    pub fn set_last_activity_at(&self, value: f64) {
        self.inner().last_activity_at = value;
    }

    /// `self.full_refresh_at = value`
    pub fn set_full_refresh_at(&self, value: f64) {
        self.inner().full_refresh_at = value;
    }

    /// `self._last_sent`
    pub fn last_sent(&self) -> Map<String, Value> {
        self.inner().last_sent.clone()
    }

    /// `self._to_send`
    pub fn to_send(&self) -> Map<String, Value> {
        self.inner().to_send.clone()
    }

    /// `self._active_filters`
    pub fn active_filters(&self) -> HashSet<Modifier> {
        self.inner().active_filters.clone()
    }

    /// `self._latest_full`
    pub fn latest_full(&self) -> Telemetry {
        Telemetry::from_tree(&self.inner().latest_full)
    }

    /// `self.model.state_manager.current_state`
    fn current_state(&self) -> Result<State, PyErr> {
        let state_manager = {
            let model = self.model.lock().unwrap();
            Model::get(&model.state_manager, "state_manager")?.clone()
        };
        let state = state_manager.lock().unwrap().current_state;
        Ok(state)
    }

    /// `start()` (`:109-111`): Starts the passer
    pub fn start(&self) -> Result<(), RuntimeError> {
        let me = self.me.clone();
        self.thread.start(move || {
            if let Some(passer) = me.upgrade() {
                passer.keep_updating();
            }
        })
    }

    /// `stop()` (`:113-116`): Stops the passer
    pub fn stop(&self) {
        self.running.store(false, Ordering::SeqCst);
        self.notify_evt.set();
    }

    /// `wait_stopped()` (`:118-120`): Wait for the passer to stop
    pub fn wait_stopped(&self) -> Result<(), RuntimeError> {
        self.thread.join(None)
    }

    /// `_keep_updating()` (`:122-131`): keeps spinning until supposed to stop
    ///
    /// The loop here facilitates the instant wakeup of the telemetry passer after activity is
    /// observed
    fn keep_updating(&self) {
        while self.running() {
            self.notify_evt.clear();
            loop_until(
                &self.notify_evt,
                || self.telemetry_interval(),
                || {
                    // an exception ends the thread, as Python's does
                    if let Err(error) = self.update() {
                        panic!("{}: {}", error.class_name(), error);
                    }
                },
            );
        }
    }

    /// `_update()` (`:133-146`): Updates how fast to send and sends the telemetry
    pub fn update(&self) -> Result<(), PyErr> {
        let sleeping = time() - self.inner().last_activity_at > TELEMETRY_SLEEP_AFTER as f64;
        self.inner().sleeping = sleeping;
        if sleeping {
            // log.debug("Telemetry passer is sleeping... zzz")
            self.inner().telemetry_interval = TELEMETRY_SLEEPING_INTERVAL as f64;
        } else {
            let state = self.current_state()?;
            self.inner().telemetry_interval = if PRINTING_STATES.contains(&state) {
                TELEMETRY_PRINTING_INTERVAL as f64
            } else {
                TELEMETRY_IDLE_INTERVAL
            };
        }

        self.pass_telemetry();
        Ok(())
    }

    /// `pass_telemetry()` (`:148-175`): Passes the telemetry to the SDK and pushes the newer
    /// telemetry into the sent telemetry
    pub fn pass_telemetry(&self) {
        if !self.settings.use_connect() {
            // log.debug("Connect isn't configured -> no telemetry")
            return;
        }

        if !self.printer.is_initialised() {
            // log.debug("Printer isn't initialised -> no telemetry")
            return;
        }

        if self.settings.is_wizard_needed() {
            // log.debug("Wizard has not been completed yet -> no telemetry")
            return;
        }

        if self.printer.qsize() >= QUEUE_LENGTH_LIMIT {
            // log.debug("SDK queue looks stuck -> no telemetry")
            return;
        }

        let telemetry = {
            let _lock = self.lock.lock();
            let mut inner = self.inner();
            // Update what we sent last time
            inner.last_sent = deep_update(&inner.last_sent, &[&inner.to_send]);
            std::mem::take(&mut inner.to_send)
        };

        self.printer.telemetry(telemetry);
    }

    /// `_get_filtered_paths()` (`:177-191`)
    pub fn get_filtered_paths(&self) -> Result<Vec<KeyPath>, PyErr> {
        let state = self.current_state()?;
        let looking_for = if !PRINTING_STATES.contains(&state) {
            Modifier::FilterIdle
        } else if state == State::Printing {
            Modifier::FilterPrinting
        } else {
            return Ok(vec![]);
        };

        Ok(MODIFIERS
            .iter()
            .filter(|(_, filters)| filters.contains(&looking_for))
            .map(|(key_path, _)| key_path.clone())
            .collect())
    }

    /// `_get_modifiers(key_path)` (`:193-197`)
    pub fn get_modifiers(key_path: &[String]) -> HashSet<Modifier> {
        let mut modifiers = HashSet::new();
        for i in 0..key_path.len() {
            modifiers.extend(modifiers_of(&key_path[..i + 1]));
        }
        modifiers
    }

    /// `set_telemetry(new_telemetry)` (`:199-248`): Filters jitter, state inappropriate or
    /// unchanged data. Updates the telemetries with new data
    pub fn set_telemetry(&self, new_telemetry: &Telemetry) -> Result<(), PyErr> {
        {
            let _lock = self.lock.lock();
            let new_telemetry_dict = new_telemetry.dict(true);
            let new_tree = new_telemetry.to_tree();
            for (key_path, value) in walk_dict(&new_telemetry_dict, None) {
                if value.is_null() || value == Value::Object(Map::new()) {
                    continue; // ignore nones and empty dicts
                }

                let modifiers = Self::get_modifiers(&key_path);

                {
                    let mut inner = self.inner();
                    update_by_path(
                        Kind::Model,
                        &mut inner.latest_full,
                        &new_tree,
                        &key_path,
                        false,
                    )?;
                }

                let filtered = {
                    let inner = self.inner();
                    modifiers.iter().any(|m| inner.active_filters.contains(m))
                };
                if filtered {
                    // Internally we need to check against none
                    self.with_latest_telemetry(|latest| {
                        reset_by_path(Kind::Model, latest, &key_path)
                    })?;
                    continue;
                }

                self.with_latest_telemetry(|latest| {
                    update_by_path(Kind::Model, latest, &new_tree, &key_path, false)
                })?;

                let old = get_by_path(Kind::Dict, &self.inner().last_sent, &key_path)?;
                let mut to_update = false;
                match &old {
                    None => to_update = true,
                    Some(old) if modifiers.contains(&Modifier::JitterTemp) => {
                        let new = &value;
                        // assert isinstance(new, float); assert isinstance(old, float)
                        let (Some(new), Some(old)) = (new.as_f64(), old.as_f64()) else {
                            return Err(PyErr::AssertionError(String::new()));
                        };
                        if (old - new).abs() > JITTER_THRESHOLD {
                            to_update = true;
                        }
                    }
                    Some(old) => {
                        if value != *old {
                            to_update = true;
                        }
                    }
                }

                // Wake up from sleep, when specific values change
                if to_update {
                    if self.should_wake_up(&modifiers)? {
                        self.activity_observed();
                    }
                    let mut inner = self.inner();
                    update_by_path(
                        Kind::Dict,
                        &mut inner.to_send,
                        &new_telemetry_dict,
                        &key_path,
                        false,
                    )?;
                }
            }
        }

        self.resend_telemetry_on_timer();
        Ok(())
    }

    /// Changes `self.model.latest_telemetry` as its tree (difference 4).
    fn with_latest_telemetry(
        &self,
        change: impl FnOnce(&mut Map<String, Value>) -> Result<(), PyErr>,
    ) -> Result<(), PyErr> {
        let mut model = self.model.lock().unwrap();
        let mut tree = model.latest_telemetry.to_tree();
        change(&mut tree)?;
        model.latest_telemetry = Telemetry::from_tree(&tree);
        Ok(())
    }

    /// `_should_wake_up(modifiers)` (`:250-259`): Returns true if the telemetry passer should
    /// wake up from sleep based on the current state and the modifiers present
    fn should_wake_up(&self, modifiers: &HashSet<Modifier>) -> Result<bool, PyErr> {
        let state = self.current_state()?;
        if PRINTING_STATES.contains(&state) {
            if !modifiers.contains(&Modifier::ActivatePrinting) {
                return Ok(false);
            }
            if modifiers.contains(&Modifier::FilterPrinting) {
                return Ok(true);
            }
        }
        Ok(modifiers.contains(&Modifier::ActivateIdle))
    }

    /// `reset_value(key_path)` (`:261-265`): Resets the value for filament_change_in and nothing
    /// else
    pub fn reset_value(&self, key_path: &[String]) -> Result<(), PyErr> {
        let _lock = self.lock.lock();
        reset_by_path(Kind::Model, &mut self.inner().latest_full, key_path)?;
        self.with_latest_telemetry(|latest| reset_by_path(Kind::Model, latest, key_path))
    }

    /// `_resend_telemetry_on_timer()` (`:365-369`): If sufficient time elapsed, mark all
    /// telemetry values to be sent
    fn resend_telemetry_on_timer(&self) {
        let due = time() - self.inner().full_refresh_at > TELEMETRY_REFRESH_INTERVAL as f64;
        if due {
            self.inner().full_refresh_at = time();
            self.resend_latest_telemetry();
        }
    }

    /// `state_changed()` (`:371-394`): When the state changes, update what keys do we filter.
    /// Call the setters on any keys for which the filtered status changes, to update them
    pub fn state_changed(&self) -> Result<(), PyErr> {
        let _lock = self.lock.lock();
        // Update the active filters
        let state = self.current_state()?;
        let mmu_enabled = self.printer.mmu_enabled();
        let latest_full = {
            let mut inner = self.inner();
            if !PRINTING_STATES.contains(&state) {
                inner.active_filters.insert(Modifier::FilterIdle);
            } else {
                inner.active_filters.remove(&Modifier::FilterIdle);
            }

            if state == State::Printing {
                inner.active_filters.insert(Modifier::FilterPrinting);
            } else {
                inner.active_filters.remove(&Modifier::FilterPrinting);
            }

            if !mmu_enabled {
                inner.active_filters.insert(Modifier::FilterMmuOff);
            } else {
                inner.active_filters.remove(&Modifier::FilterMmuOff);
            }
            Telemetry::from_tree(&inner.latest_full)
        };

        // Update the telemetry to reflect new filters
        self.set_telemetry(&latest_full)
    }

    /// `activity_observed()` (`:396-401`): Call if any activity that constitutes waking up from
    /// sleep occurs
    pub fn activity_observed(&self) {
        let sleeping = {
            let mut inner = self.inner();
            inner.last_activity_at = time();
            inner.sleeping
        };
        if sleeping {
            // log.debug("Telemetry passer woke up.")
            self.notify_evt.set();
        }
    }

    /// `wipe_telemetry()` (`:403-410`): Resets the telemetry, so the values don't lie. Paired
    /// with polling value invalidation, this will get and send fresh telemetry values
    pub fn wipe_telemetry(&self) {
        let _lock = self.lock.lock();
        self.model.lock().unwrap().latest_telemetry = Telemetry::default();
        let mut inner = self.inner();
        inner.last_sent = Map::new();
        inner.to_send = Map::new();
    }

    /// `resend_latest_telemetry()` (`:412-417`): Move the latest telemetry, so it gets sent next
    /// time. Great for reconnections and other telemetry forgetting situations
    pub fn resend_latest_telemetry(&self) {
        {
            let _lock = self.lock.lock();
            let latest = self.model.lock().unwrap().latest_telemetry.dict(true);
            self.inner().to_send = latest;
        }
        self.pass_telemetry();
    }
}

#[cfg(test)]
mod tests;
