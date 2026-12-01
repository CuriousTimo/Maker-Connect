//! PrusaLink's `printer_adapter/job.py` (`reference/Prusa-Link`, `171148ce`): Contains
//! implementation of the Job class (#247, section E).
//!
//! **Differences:**
//! 1. `metaclass=MCSingleton` (`:26`): one job per printer module, made through the module's
//!    [`MCSingleton`](super::mc_singleton::MCSingleton) (section A), not per process.
//! 2. `printer: Printer` (`:32`), the SDK's `Printer` (`maker_connect_sdk::printer`, section
//!    G1), is taken as what `Job` uses of it, [`JobPrinter`]: `printer.fs.get(path)` and
//!    `printer.mbl`; the tests give their own.
//! 3. `job_id_updated_signal.send(self, job_id=...)` (`:57`, `:108`, `:119`): a receiver gets the
//!    `job_id`; `job_info_updated_signal.send(self)` (`:268`): a receiver gets `()`. The sender is
//!    the job its owner already holds.
//! 4. The model is the printer module's [`Shared`] [`Model`]; `self.model.<module>` is read when
//!    the method runs, as in the source, and is `AttributeError` while that module has not set it
//!    ([`Model::get`]).
//!
//! **Not covered:** logging (`log.debug`, `log.info`, `log.warning`): kept as comments.

use std::sync::{Arc, Mutex};

use maker_connect_gcode_metadata::py::PyErr;
use maker_connect_sdk::files::File;
use serde_json::{Map, Value, json};

use super::blinker::Signal;
use super::consts::{
    JOB_DESTROYING_STATES, JOB_ENDING_STATES, JOB_STARTING_STATES, SD_STORAGE_NAME,
};
use super::heap::Shared;
use super::helpers::{SerialQueue, enqueue_instruction};
use super::model::Model;
use super::model_classes::JobState;
use super::module_data_classes::JobData;

/// What `Job` uses of the SDK's `Printer` (difference 2).
pub trait JobPrinter: Send + Sync {
    /// `self.printer.fs.get(path)`
    fn fs_get(&self, path: &str) -> Option<File>;
    /// `self.printer.mbl`: `Optional[List[float]]`
    fn mbl(&self) -> Option<Vec<f64>>;
}

/// The SDK's `Printer` (section G1, `maker_connect_sdk::printer`).
impl JobPrinter for maker_connect_sdk::printer::Printer {
    fn fs_get(&self, path: &str) -> Option<File> {
        self.fs.get(path)
    }

    fn mbl(&self) -> Option<Vec<f64>> {
        self.attrs().mbl.clone()
    }
}

/// `os.path.join(a, p)` (posixpath) for one `p`.
fn path_join(a: &str, p: &str) -> String {
    if p.starts_with('/') {
        p.to_owned()
    } else if a.is_empty() || a.ends_with('/') {
        format!("{a}{p}")
    } else {
        format!("{a}/{p}")
    }
}

/// `f"{n:08x}"`: the sign counts in the width.
fn hex08(n: i64) -> String {
    if n < 0 {
        format!("-{:07x}", n.unsigned_abs())
    } else {
        format!("{n:08x}")
    }
}

/// `Job` (`:26-299`): Keeps track of print jobs and their properties
pub struct Job {
    pub printer: Arc<dyn JobPrinter>,
    pub serial_queue: Arc<dyn SerialQueue + Send + Sync>,
    // Unused
    pub job_id_updated_signal: Signal<Option<i64>>, // kwargs: job_id: int
    pub job_info_updated_signal: Signal<()>,
    pub model: Shared<Model>,
    pub data: Shared<JobData>,
}

impl Job {
    /// `__init__(serial_queue, model, printer)` (`:30-58`)
    pub fn new(
        serial_queue: Arc<dyn SerialQueue + Send + Sync>,
        model: Shared<Model>,
        printer: Arc<dyn JobPrinter>,
    ) -> Job {
        // Sent every time the job id should disappear, appear or update
        let data = Arc::new(Mutex::new(JobData {
            already_sent: Some(false),
            job_start_cmd_id: None,
            path_incomplete: Some(true),
            from_sd: None,
            inbuilt_reporting: None,
            selected_file_path: None,
            selected_file_m_timestamp: None,
            selected_file_size: None,
            printing_file_byte: None,
            job_state: JobState::Idle,
            job_id: None,
            job_id_offset: 0,
            last_job_path: None,
        }));
        model.lock().unwrap().job = Some(data.clone());

        let job = Job {
            printer,
            serial_queue,
            job_id_updated_signal: Signal::new(),
            job_info_updated_signal: Signal::new(),
            model,
            data,
        };
        job.send_job_id();
        job
    }

    /// `self.job_id_updated_signal.send(self, job_id=self.data.get_job_id_for_api())`
    fn send_job_id(&self) {
        let job_id = self.data.lock().unwrap().get_job_id_for_api();
        self.job_id_updated_signal.send(&job_id);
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

    /// `file_opened(_, match)` (`:60-65`): Handles the M23 output by extracting the mixed path
    /// and sends it for parsing. `sdn_lfn` is the match's group (`None` when it did not take
    /// part).
    pub fn file_opened(&self, sdn_lfn: Option<&str>) -> Result<(), PyErr> {
        // `match is not None and match.group("sdn_lfn") != ""`
        if let Some(mixed_path) = sdn_lfn.filter(|group| !group.is_empty()) {
            self.process_mixed_path(mixed_path)?;
        }
        Ok(())
    }

    /// `process_mixed_path(mixed_path)` (`:67-83`): Takes the mixed path and tries translating
    /// it into the long format. Sends the result to set_file_path
    /// :param mixed_path: the path in SDR_LFN format (short dir name, long file name)
    pub fn process_mixed_path(&self, mixed_path: &str) -> Result<(), PyErr> {
        // log.debug("Processing %s", mixed_path)
        let sd_card = self.module("sd_card", |m| &m.sd_card)?;
        let found = sd_card
            .lock()
            .unwrap()
            .mixed_to_lfn_paths
            .get(&mixed_path.to_lowercase())
            .cloned();
        match found {
            Some(lfn_path) => {
                // log.debug("It has been found in the SD card file tree")
                self.set_file_path(&lfn_path, false, true)
            }
            None => {
                // log.debug("It has not been found in the SD card file tree.")
                self.set_file_path(mixed_path, true, true)
            }
        }
    }

    /// `job_started(command_id=None)` (`:85-109`): Reacts to a new job happening, increments
    /// job_id and fills out as much info as possible about the print job
    ///
    /// Also writes the new job_id to a file, so there aren't two jobs with the same id
    pub fn job_started(&self, command_id: Option<i64>) -> Result<(), PyErr> {
        self.data.lock().unwrap().already_sent = Some(false);
        // Try to not increment the job id on PP recovery
        let recovering = self
            .module("file_printer", |m| &m.file_printer)?
            .lock()
            .unwrap()
            .recovering;
        let from_sd = {
            let mut data = self.data.lock().unwrap();
            if !recovering {
                match data.job_id {
                    None => data.job_id_offset += 1,
                    Some(job_id) => data.job_id = Some(job_id + 1),
                }
            }
            data.job_start_cmd_id = command_id;
            data.from_sd
        };
        // If we don't print from sd, we know this immediately
        // If not, let's leave it None, it will get filled later
        if !from_sd.unwrap_or(false) {
            let has_inbuilt_stats = self
                .module("print_stats", |m| &m.print_stats)?
                .lock()
                .unwrap()
                .has_inbuilt_stats;
            self.data.lock().unwrap().inbuilt_reporting = Some(has_inbuilt_stats);
        }
        self.change_state(JobState::InProgress);
        self.write()?;
        self.update_last_job_path();
        // log.debug("New job started, id = %s", self.data.job_id)
        self.send_job_id();
        Ok(())
    }

    /// `job_ended()` (`:111-120`): Resets the job info
    pub fn job_ended(&self) {
        {
            let mut data = self.data.lock().unwrap();
            data.already_sent = Some(false);
            data.job_start_cmd_id = None;
            data.path_incomplete = Some(true);
            data.inbuilt_reporting = None;
        }
        self.change_state(JobState::Idle);
        // log.info("Job ended")
        self.send_job_id();
    }

    /// `state_changed(command_id=None)` (`:122-133`): Called before anything regarding state is
    /// sent
    pub fn state_changed(&self, command_id: Option<i64>) -> Result<(), PyErr> {
        let to_state = self
            .module("state_manager", |m| &m.state_manager)?
            .lock()
            .unwrap()
            .current_state;
        let job_state = || self.data.lock().unwrap().job_state;
        if JOB_STARTING_STATES.contains(&to_state) && job_state() == JobState::Idle {
            self.job_started(command_id)?;
        }
        if JOB_ENDING_STATES.contains(&to_state) && job_state() == JobState::InProgress {
            self.change_state(JobState::Ending);
        }
        if JOB_DESTROYING_STATES.contains(&to_state) && job_state() == JobState::InProgress {
            self.job_ended();
        }
        Ok(())
    }

    /// `tick()` (`:135-138`): Called after sending, if the job was ending, it ends now
    pub fn tick(&self) {
        if self.data.lock().unwrap().job_state == JobState::Ending {
            self.job_ended();
        }
    }

    /// `change_state(state)` (`:140-145`): Previously wrote the state into a file, now only logs
    /// the state change
    pub fn change_state(&self, state: JobState) {
        // log.debug("Job changed state to %s", state)
        self.data.lock().unwrap().job_state = state;
    }

    /// `write()` (`:147-156`): Writes_the job_id into the printer EEPROM
    pub fn write(&self) -> Result<(), PyErr> {
        // TODO: prime candidate for refactoring, it's awful
        // Cannot block
        let Some(job_id) = self.data.lock().unwrap().job_id else {
            return Ok(());
        };

        enqueue_instruction(
            self.serial_queue.as_ref(),
            &format!("D3 Ax0D05 X{}", hex08(job_id)),
            true,
            false,
        )?;
        Ok(())
    }

    /// `set_file_path(path, path_incomplete, prepend_sd_storage)` (`:158-200`): Decides if the
    /// supplied file path is better, than what we had previously, and updates the job info file
    /// parameters accordingly
    /// :param path: the path/file name to assign to the job
    /// :param path_incomplete: flag for distinguishing between paths which could not be linked
    /// to an SD file and those which could
    /// :param prepend_sd_storage: Whether to prepend the SD Card storage name
    pub fn set_file_path(
        &self,
        path: &str,
        path_incomplete: bool,
        prepend_sd_storage: bool,
    ) -> Result<(), PyErr> {
        let mut path = path.to_owned();
        // If asked to, prepend the SD storage name
        if prepend_sd_storage {
            // Path joins don't work on paths with leading slashes
            if let Some(stripped) = path.strip_prefix('/') {
                path = stripped.to_owned();
            }
            // log.debug("prepending %s, result = %s", SD_STORAGE_NAME,
            //           os.path.join(f"/{SD_STORAGE_NAME}", path))
            path = path_join(&format!("/{SD_STORAGE_NAME}"), &path);
        }

        // log.debug("Processing a file path: %s, incomplete path=%s, "
        //           "already known path is incomplete=%s, job state=%s, "
        //           "known path=%s", ...)

        {
            let mut data = self.data.lock().unwrap();
            // If we have a full path, don't overwrite it with an incomplete one
            if path_incomplete && !data.path_incomplete.unwrap_or(false) {
                return Ok(());
            }

            // log.debug("Overwriting file path with %s", path)
            data.selected_file_path = Some(path.clone());
            data.path_incomplete = Some(path_incomplete);
        }

        if !path_incomplete {
            if let Some(file_obj) = self.printer.fs_get(&path) {
                let attrs = file_obj.attrs();
                let mut data = self.data.lock().unwrap();
                if let Some(m_timestamp) = attrs.get("m_timestamp") {
                    data.selected_file_m_timestamp = m_timestamp.as_i64();
                }
                if let Some(size) = attrs.get("size") {
                    data.selected_file_size = Some(size.clone());
                }
            }
        }
        self.data.lock().unwrap().from_sd =
            Some(path.starts_with(&path_join("/", SD_STORAGE_NAME)));
        self.update_last_job_path();
        self.job_info_updated();
        Ok(())
    }

    /// `update_last_job_path()` (`:202-206`): Updates the last job path to be used for the
    /// re-print menu item
    pub fn update_last_job_path(&self) {
        let mut data = self.data.lock().unwrap();
        if data.job_state != JobState::InProgress {
            return;
        }
        data.last_job_path = data.selected_file_path.clone();
    }

    /// `get_job_info_data(for_connect=False)` (`:208-230`): Compiles the job info data into a
    /// dict
    pub fn get_job_info_data(&self, for_connect: bool) -> Map<String, Value> {
        let mbl = self.printer.mbl();
        let mut job = self.data.lock().unwrap();
        if for_connect {
            job.already_sent = Some(true);
        }

        let mut data = Map::new();

        if job.path_incomplete.unwrap_or(false) {
            data.insert("path_incomplete".to_owned(), json!(job.path_incomplete));
        }
        if let Some(start_cmd_id) = job.job_start_cmd_id {
            data.insert("start_cmd_id".to_owned(), json!(start_cmd_id));
        }
        if let Some(path) = &job.selected_file_path {
            data.insert("path".to_owned(), json!(path));
        }
        if let Some(m_timestamp) = job.selected_file_m_timestamp {
            data.insert("m_timestamp".to_owned(), json!(m_timestamp));
        }
        if let Some(size) = &job.selected_file_size {
            data.insert("size".to_owned(), size.clone());
        }
        if let Some(from_sd) = job.from_sd {
            data.insert("from_sd".to_owned(), json!(from_sd));
        }
        if let Some(mbl) = mbl {
            data.insert("mbl".to_owned(), json!(mbl));
        }

        data
    }

    /// `progress_broken(progress_broken)` (`:232-244`): Uses the info about whether the progress
    /// percentage reported by the printer is broken, to deduce, whether the gcode has inbuilt
    /// percentage reporting for sd prints.
    pub fn progress_broken(&self, progress_broken: bool) {
        let changed = {
            let mut data = self.data.lock().unwrap();
            if !data.from_sd.unwrap_or(false) {
                return;
            }
            let old_inbuilt_reporting = data.inbuilt_reporting;
            if data.inbuilt_reporting.is_none() && progress_broken {
                data.inbuilt_reporting = Some(false);
            } else if !progress_broken {
                data.inbuilt_reporting = Some(true);
            }
            old_inbuilt_reporting != data.inbuilt_reporting
        };

        if changed {
            self.job_info_updated();
        }
    }

    /// `file_position(current, total)` (`:246-258`): Call to report a position in a file that's
    /// being printed
    /// :param current: The byte number being printed
    /// :param total: The file size
    pub fn file_position(&self, current: i64, total: i64) {
        let updated = {
            let mut data = self.data.lock().unwrap();
            data.printing_file_byte = Some(current);
            if data
                .selected_file_size
                .as_ref()
                .is_some_and(|size| *size != json!(total))
            {
                // log.warning("Reported file sizes differ %s vs %s",
                //             self.data.selected_file_size, total)
            }
            if data.selected_file_size.is_none() {
                // In the future, this should be pointless, now it may get used
                data.selected_file_size = Some(json!(total));
                true
            } else {
                false
            }
        };
        if updated {
            self.job_info_updated();
        }
    }

    /// `job_info_updated()` (`:260-268`): If a job is in progress, a signal about an update will
    /// be sent
    pub fn job_info_updated(&self) {
        // The same check as in the job info command, se we aren't trying
        // to send the job info, when it'll just fail instantly
        let send = {
            let data = self.data.lock().unwrap();
            data.job_state == JobState::InProgress
                && data.selected_file_path.is_some()
                && data.already_sent.unwrap_or(false)
                && data.job_id.is_some()
        };
        if send {
            self.job_info_updated_signal.send(&());
        }
    }

    /// `select_file(path)` (`:270-279`): For Octoprint API to select a file to print supply only
    /// existing file paths
    ///
    /// :param path: The connect path to a file, including the storage name
    pub fn select_file(&self, path: &str) -> Result<(), PyErr> {
        if self.printer.fs_get(path).is_none() {
            return Err(PyErr::Other(
                "RuntimeError",
                format!("Cannot select a non existing file {path}"),
            ));
        }
        self.set_file_path(path, false, false)
    }

    /// `deselect_file()` (`:281-287`): For Octoprint API to deselect a file. Only works when IDLE
    pub fn deselect_file(&self) -> Result<(), PyErr> {
        let mut data = self.data.lock().unwrap();
        if data.job_state != JobState::Idle {
            return Err(PyErr::Other(
                "RuntimeError",
                "Cannot deselect a file while printing it".to_owned(),
            ));
        }
        data.selected_file_path = None;
        data.from_sd = None;
        Ok(())
    }

    /// `job_id_from_eeprom(job_id)` (`:289-299`): Sets the job id read from the printer EEPROM
    pub fn job_id_from_eeprom(&self, job_id: i64) -> Result<(), PyErr> {
        {
            let mut data = self.data.lock().unwrap();
            if data.job_id.is_some() {
                return Ok(());
            }

            data.job_id = Some(job_id);
            if data.job_id_offset <= 0 {
                return Ok(());
            }
            data.job_id = Some(job_id + data.job_id_offset);
            data.job_id_offset = 0;
        }
        self.write()?;
        self.job_info_updated();
        Ok(())
    }
}

#[cfg(test)]
mod tests;
