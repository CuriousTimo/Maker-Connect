//! PrusaLink's `tests/test_job.py` (`171148ce`), test by test. The `MagicMock` model is a
//! [`Model`] with the four modules `Job` reads; `patch.object(job_module, "enqueue_instruction")`
//! is a queue that records what is enqueued; `patch.object(job, "job_info_updated")` counts the
//! signal, with the job set up so that every call sends it.

use std::collections::VecDeque;

use indexmap::IndexMap;
use maker_connect_sdk::consts::State;

use super::*;
use crate::ports::prusalink::blinker::Receiver;
use crate::ports::prusalink::instruction::Instruction;
use crate::ports::prusalink::model_classes::SDState;
use crate::ports::prusalink::module_data_classes::{
    FilePrinterData, PrintStatsData, SDCardData, StateManagerData,
};

const SD: &str = "/SD Card";

/// `patch.object(job_module, "enqueue_instruction")`: the messages and `to_front`.
#[derive(Default)]
struct Queue {
    enqueued: Mutex<Vec<(String, bool)>>,
}

impl SerialQueue for Queue {
    fn enqueue_one(&self, instruction: Arc<Instruction>, to_front: bool) {
        self.enqueued
            .lock()
            .unwrap()
            .push((instruction.message(), to_front));
    }

    fn enqueue_list(&self, instruction_list: Vec<Arc<Instruction>>, to_front: bool) {
        for instruction in instruction_list {
            self.enqueue_one(instruction, to_front);
        }
    }
}

/// `job_.printer`: `fs.get` returns `file`, `mbl` is `mbl`.
#[derive(Default)]
struct Printer {
    file: Mutex<Option<File>>,
    mbl: Mutex<Option<Vec<f64>>>,
}

impl JobPrinter for Printer {
    fn fs_get(&self, _: &str) -> Option<File> {
        self.file.lock().unwrap().clone()
    }

    fn mbl(&self) -> Option<Vec<f64>> {
        self.mbl.lock().unwrap().clone()
    }
}

struct Fixture {
    job: Job,
    model: Shared<Model>,
    queue: Arc<Queue>,
    printer: Arc<Printer>,
}

/// The `model` fixture (`:20-28`): not recovering, inbuilt stats, no SD paths, IDLE.
fn model() -> Shared<Model> {
    let mut model = Model::new();
    model.file_printer = Some(Arc::new(Mutex::new(FilePrinterData {
        file_path: String::new(),
        pp_file_path: String::new(),
        printing: false,
        recovering: false,
        paused: false,
        was_stopped: false,
        power_panic: false,
        recovery_ready: false,
        enqueued: VecDeque::new(),
        gcode_number: 0,
    })));
    model.print_stats = Some(Arc::new(Mutex::new(PrintStatsData {
        has_inbuilt_stats: true,
        ..PrintStatsData::default()
    })));
    model.sd_card = Some(Arc::new(Mutex::new(SDCardData {
        expecting_insertion: false,
        invalidated: false,
        is_flash_air: false,
        last_updated: 0.0,
        last_checked_flash_air: 0.0,
        sd_state: SDState::Absent,
        files: None,
        sfn_to_lfn_paths: IndexMap::new(),
        lfn_to_sfn_paths: IndexMap::new(),
        mixed_to_lfn_paths: IndexMap::new(),
    })));
    model.state_manager = Some(Arc::new(Mutex::new(StateManagerData {
        base_state: State::Idle,
        printing_state: None,
        override_state: None,
        last_state: State::Idle,
        current_state: State::Idle,
        state_history: VecDeque::new(),
        awaiting_error_reason: false,
    })));
    Arc::new(Mutex::new(model))
}

/// The `job` fixture (`:31-37`)
fn job() -> Fixture {
    let model = model();
    let queue = Arc::new(Queue::default());
    let printer = Arc::new(Printer::default());
    let job = Job::new(queue.clone(), model.clone(), printer.clone());
    Fixture {
        job,
        model,
        queue,
        printer,
    }
}

impl Fixture {
    fn data(&self) -> std::sync::MutexGuard<'_, JobData> {
        self.job.data.lock().unwrap()
    }
}

/// `listen(signal)` (`:40-44`): collects calls of the signal.
fn listen<A: Clone + Send + Sync + 'static>(
    signal: &Signal<A>,
) -> (Arc<Mutex<Vec<A>>>, Arc<Receiver<A>>) {
    let calls = Arc::new(Mutex::new(vec![]));
    let into = calls.clone();
    let receiver: Arc<Receiver<A>> = Arc::new(move |args: &A| {
        into.lock().unwrap().push(args.clone());
    });
    signal.connect(&receiver, false);
    (calls, receiver)
}

/// Nothing is printed at the start (`:47-52`)
#[test]
fn test_initial_state() {
    let f = job();
    assert_eq!(f.data().job_state, JobState::Idle);
    assert_eq!(f.data().job_id, None);
    assert_eq!(f.data().path_incomplete, Some(true));
    // `Job.get_instance() is job`: the job is the model's
    assert!(Arc::ptr_eq(
        f.model.lock().unwrap().job.as_ref().unwrap(),
        &f.job.data
    ));
}

// --- paths ---

/// Nothing is done without a path (`:57-63`)
#[test]
fn test_file_opened_ignores_empty() {
    let f = job();
    f.job.file_opened(None).unwrap();
    f.job.file_opened(Some("")).unwrap();
    assert_eq!(f.data().selected_file_path, None);
    f.job.file_opened(Some("a/b.gcode")).unwrap();
    assert_eq!(
        f.data().selected_file_path.as_deref(),
        Some("/SD Card/a/b.gcode")
    );
}

/// A known mixed path is translated to the long one (`:66-73`)
#[test]
fn test_mixed_path_known() {
    let f = job();
    f.model
        .lock()
        .unwrap()
        .sd_card
        .as_ref()
        .unwrap()
        .lock()
        .unwrap()
        .mixed_to_lfn_paths =
        IndexMap::from([("dir~1/file.gco".to_owned(), "Dir/File.gcode".to_owned())]);
    f.job.process_mixed_path("DIR~1/FILE.GCO").unwrap();
    assert_eq!(
        f.data().selected_file_path.as_deref(),
        Some(format!("{SD}/Dir/File.gcode").as_str())
    );
    assert_eq!(f.data().path_incomplete, Some(false));
    assert_eq!(f.data().from_sd, Some(true));
}

/// An unknown path stays incomplete (`:76-80`)
#[test]
fn test_mixed_path_unknown() {
    let f = job();
    f.job.process_mixed_path("/DIR~1/FILE.GCO").unwrap();
    assert_eq!(
        f.data().selected_file_path.as_deref(),
        Some(format!("{SD}/DIR~1/FILE.GCO").as_str())
    );
    assert_eq!(f.data().path_incomplete, Some(true));
}

/// A better path is not overwritten by a worse one (`:83-88`)
#[test]
fn test_incomplete_path_does_not_replace_full_one() {
    let f = job();
    f.job.set_file_path("/local/a.gcode", false, false).unwrap();
    f.job.set_file_path("a.gcode", true, true).unwrap();
    assert_eq!(
        f.data().selected_file_path.as_deref(),
        Some("/local/a.gcode")
    );
    assert_eq!(f.data().from_sd, Some(false));
}

/// Time and size come from the file in the tree (`:91-97`)
#[test]
fn test_path_takes_attributes_from_the_file() {
    let f = job();
    let attrs = json!({"m_timestamp": 5, "size": 100});
    *f.printer.file.lock().unwrap() = Some(File::new(
        "a.gcode",
        false,
        None,
        attrs.as_object().unwrap().clone(),
    ));
    f.job.set_file_path("/local/a.gcode", false, false).unwrap();
    let data = f.data();
    assert_eq!(
        (
            data.selected_file_m_timestamp,
            data.selected_file_size.clone()
        ),
        (Some(5), Some(json!(100)))
    );
}

/// The file is not in the tree (`:100-104`)
#[test]
fn test_path_of_unknown_file() {
    let f = job();
    f.job.set_file_path("/local/a.gcode", false, false).unwrap();
    assert_eq!(f.data().selected_file_size, None);
}

/// The files are selected only when they exist (`:107-117`)
#[test]
fn test_select_and_deselect() {
    let f = job();
    let error = f.job.select_file("/local/a.gcode").unwrap_err();
    assert_eq!(error.class_name(), "RuntimeError");
    *f.printer.file.lock().unwrap() = Some(File::new("a.gcode", false, None, Map::new()));
    f.job.select_file("/local/a.gcode").unwrap();
    assert_eq!(
        f.data().selected_file_path.as_deref(),
        Some("/local/a.gcode")
    );
    f.job.deselect_file().unwrap();
    assert_eq!(f.data().selected_file_path, None);
    assert_eq!(f.data().from_sd, None);
}

/// The printed file stays selected (`:120-124`)
#[test]
fn test_cannot_deselect_while_printing() {
    let f = job();
    f.data().job_state = JobState::InProgress;
    let error = f.job.deselect_file().unwrap_err();
    assert_eq!(error.class_name(), "RuntimeError");
}

// --- life cycle ---

/// Before the id is known, the offset is counted (`:129-141`)
#[test]
fn test_job_started_first_time() {
    let f = job();
    let (ids, _receiver) = listen(&f.job.job_id_updated_signal);
    f.data().from_sd = Some(false);
    f.job.job_started(Some(9)).unwrap();
    assert_eq!(f.data().job_id, None);
    assert_eq!(f.data().job_id_offset, 1);
    assert_eq!(f.data().job_start_cmd_id, Some(9));
    assert_eq!(f.data().inbuilt_reporting, Some(true));
    assert_eq!(f.data().job_state, JobState::InProgress);
    assert!(f.queue.enqueued.lock().unwrap().is_empty()); // the id is unknown yet
    assert_eq!(ids.lock().unwrap().last(), Some(&None));
}

/// The known id is increased and written to the printer (`:144-153`)
#[test]
fn test_job_started_increments_the_id() {
    let f = job();
    f.data().job_id = Some(15);
    f.data().from_sd = Some(true);
    f.job.job_started(None).unwrap();
    assert_eq!(f.data().job_id, Some(16));
    assert_eq!(f.data().inbuilt_reporting, None); // known later for SD prints
    assert_eq!(
        *f.queue.enqueued.lock().unwrap(),
        vec![("D3 Ax0D05 X00000010".to_owned(), true)]
    );
}

/// The recovered print is the same job (`:156-162`)
#[test]
fn test_power_panic_recovery_keeps_the_id() {
    let f = job();
    f.model
        .lock()
        .unwrap()
        .file_printer
        .as_ref()
        .unwrap()
        .lock()
        .unwrap()
        .recovering = true;
    f.data().job_id = Some(15);
    f.job.job_started(None).unwrap();
    assert_eq!(f.data().job_id, Some(15));
}

/// The job info is reset (`:165-174`)
#[test]
fn test_job_ended() {
    let f = job();
    f.data().job_state = JobState::InProgress;
    f.data().job_start_cmd_id = Some(3);
    f.data().inbuilt_reporting = Some(true);
    f.job.job_ended();
    assert_eq!(f.data().job_state, JobState::Idle);
    assert_eq!(f.data().job_start_cmd_id, None);
    assert_eq!(f.data().path_incomplete, Some(true));
    assert_eq!(f.data().inbuilt_reporting, None);
}

/// The job follows the printer state (`:177-195`)
#[test]
fn test_state_changes() {
    for (state, before, after) in [
        (State::Printing, JobState::Idle, JobState::InProgress),
        (State::Paused, JobState::Idle, JobState::InProgress),
        (State::Printing, JobState::InProgress, JobState::InProgress),
        (State::Finished, JobState::InProgress, JobState::Ending),
        (State::Stopped, JobState::InProgress, JobState::Ending),
        (State::Finished, JobState::Idle, JobState::Idle),
        (State::Idle, JobState::InProgress, JobState::Idle),
        (State::Error, JobState::InProgress, JobState::Idle),
        (State::Ready, JobState::InProgress, JobState::InProgress),
    ] {
        let f = job();
        f.model
            .lock()
            .unwrap()
            .state_manager
            .as_ref()
            .unwrap()
            .lock()
            .unwrap()
            .current_state = state;
        f.data().job_state = before;
        f.data().job_id = Some(1);
        f.job.state_changed(None).unwrap();
        assert_eq!(f.data().job_state, after, "{state:?} from {before:?}");
    }
}

/// The job which was ending, ends after the sending (`:198-205`)
#[test]
fn test_tick_ends_the_ending_job() {
    let f = job();
    f.data().job_state = JobState::Ending;
    f.job.tick();
    assert_eq!(f.data().job_state, JobState::Idle);
    f.data().job_state = JobState::InProgress;
    f.job.tick();
    assert_eq!(f.data().job_state, JobState::InProgress);
}

/// The re-print menu knows the last printed path (`:208-215`)
#[test]
fn test_last_job_path_is_remembered_only_in_progress() {
    let f = job();
    f.data().selected_file_path = Some("/local/a.gcode".to_owned());
    f.job.update_last_job_path();
    assert_eq!(f.data().last_job_path, None);
    f.data().job_state = JobState::InProgress;
    f.job.update_last_job_path();
    assert_eq!(f.data().last_job_path.as_deref(), Some("/local/a.gcode"));
}

// --- job id ---

/// The first id is taken, later ones are ignored (`:220-226`)
#[test]
fn test_job_id_from_eeprom() {
    let f = job();
    f.job.job_id_from_eeprom(10).unwrap();
    f.job.job_id_from_eeprom(99).unwrap();
    assert_eq!(f.data().job_id, Some(10));
    assert!(f.queue.enqueued.lock().unwrap().is_empty());
}

/// The jobs started before the id was known are added (`:229-236`)
#[test]
fn test_job_id_from_eeprom_with_offset() {
    let f = job();
    f.data().job_id_offset = 2;
    f.job.job_id_from_eeprom(10).unwrap();
    assert_eq!(f.data().job_id, Some(12));
    assert_eq!(f.data().job_id_offset, 0);
    assert_eq!(f.queue.enqueued.lock().unwrap()[0].0, "D3 Ax0D05 X0000000c");
}

// --- info ---

/// Only the known things are listed (`:241-244`)
#[test]
fn test_job_info_data_minimal() {
    let f = job();
    assert_eq!(
        Value::Object(f.job.get_job_info_data(false)),
        json!({"path_incomplete": true})
    );
    assert_eq!(f.data().already_sent, Some(false));
}

/// Everything known is listed, Connect marks it as sent (`:247-259`)
#[test]
fn test_job_info_data_full() {
    let f = job();
    {
        let mut data = f.data();
        data.path_incomplete = Some(false);
        data.job_start_cmd_id = Some(4);
        data.selected_file_path = Some("/local/a.gcode".to_owned());
        data.selected_file_m_timestamp = Some(5);
        data.selected_file_size = Some(json!(6));
        data.from_sd = Some(false);
    }
    *f.printer.mbl.lock().unwrap() = Some(vec![1.0, 2.0]);
    assert_eq!(
        Value::Object(f.job.get_job_info_data(true)),
        json!({
            "start_cmd_id": 4, "path": "/local/a.gcode", "m_timestamp": 5,
            "size": 6, "from_sd": false, "mbl": [1.0, 2.0]})
    );
    assert_eq!(f.data().already_sent, Some(true));
}

/// The update is signalled only when the info can be sent (`:262-273`)
#[test]
fn test_job_info_updated_signal() {
    let f = job();
    let (updates, _receiver) = listen(&f.job.job_info_updated_signal);
    f.job.job_info_updated();
    {
        let mut data = f.data();
        data.job_state = JobState::InProgress;
        data.selected_file_path = Some("/local/a.gcode".to_owned());
        data.job_id = Some(1);
    }
    f.job.job_info_updated();
    assert!(updates.lock().unwrap().is_empty()); // not sent to Connect yet
    f.data().already_sent = Some(true);
    f.job.job_info_updated();
    assert_eq!(updates.lock().unwrap().len(), 1);
}

/// A job whose every `job_info_updated()` sends the signal: the count is the calls.
fn sending_job() -> (Fixture, Arc<Mutex<Vec<()>>>, Arc<Receiver<()>>) {
    let f = job();
    {
        let mut data = f.data();
        data.job_state = JobState::InProgress;
        data.selected_file_path = Some("/local/a.gcode".to_owned());
        data.job_id = Some(1);
        data.already_sent = Some(true);
    }
    let (updates, receiver) = listen(&f.job.job_info_updated_signal);
    (f, updates, receiver)
}

/// Broken progress means the file has no inbuilt reporting (`:276-290`)
#[test]
fn test_progress_broken() {
    for (start, broken, end, signals) in [
        (None, true, Some(false), 1),
        (None, false, Some(true), 1),
        (Some(false), false, Some(true), 1),
        (Some(true), false, Some(true), 0),
        (Some(false), true, Some(false), 0),
    ] {
        let (f, updates, _receiver) = sending_job();
        f.data().from_sd = Some(true);
        f.data().inbuilt_reporting = start;
        f.job.progress_broken(broken);
        assert_eq!(f.data().inbuilt_reporting, end, "{start:?} {broken}");
        assert_eq!(updates.lock().unwrap().len(), signals, "{start:?} {broken}");
    }
}

/// Only the SD prints are judged (`:293-297`)
#[test]
fn test_progress_broken_ignored_for_local_files() {
    let f = job();
    f.data().from_sd = Some(false);
    f.job.progress_broken(true);
    assert_eq!(f.data().inbuilt_reporting, None);
}

/// The size is learned from the position report (`:300-309`)
#[test]
fn test_file_position() {
    let (f, updates, _receiver) = sending_job();
    f.job.file_position(10, 100);
    assert_eq!(f.data().printing_file_byte, Some(10));
    assert_eq!(f.data().selected_file_size, Some(json!(100)));
    assert_eq!(updates.lock().unwrap().len(), 1);
    f.job.file_position(20, 200); // size differs, only a warning
    assert_eq!(f.data().selected_file_size, Some(json!(100)));
    assert_eq!(f.data().printing_file_byte, Some(20));
}
