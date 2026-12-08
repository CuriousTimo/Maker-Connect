//! Files on a Prusa printer's USB stick, over its built-in Connect (a MINI on Buddy 8.0.2), and
//! on the storage of a Marlin printer on the agent: looking through it, a file's picture,
//! printing from it, deleting, making a folder, and sending a file of the space to it (then
//! printing it, for a job).
//!
//! What the firmware does (read in Prusa-Firmware-Buddy 8.0.2, `reference/buddy-8.0.2`, GPL;
//! nothing copied):
//!
//! - `SEND_FILE_INFO {path}`: it answers with a `FILE_INFO` event. For a folder: `children`
//!   (`name`, the short 8.3 name to use in paths; `display_name`, the long one; `size`,
//!   `m_timestamp`, `type`: `PRINT_FILE`, `FOLDER`, `FIRMWARE`, `FILE`). For a file: its
//!   `preview` (a PNG thumbnail from the G-code, base64: the first larger than 17×17) and the
//!   G-code's metadata (`estimated printing time (normal mode)`, `filament_type`, ...).
//! - `START_PRINT {path}`, `DELETE_FILE {path}`, `DELETE_FOLDER {path}`, `CREATE_FOLDER {path}`;
//!   a change comes back as `FILE_CHANGED`.
//! - `START_CONNECT_DOWNLOAD {path, orig_size, team_id, hash}`: Buddy 8.0.2 fetches a file of
//!   the space over its socket (`inline_download.rs`), then `TRANSFER_FINISHED` (or
//!   `TRANSFER_ABORTED`, `TRANSFER_STOPPED`), with `start_cmd_id`.

use crate::access::Access;
use crate::store::{BoxError, JobState, Legacy, now};
use crate::{Store, failed};
use axum::{
    Form, Json, Router,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use base64::Engine;
use rand::RngCore;
use serde::Deserialize;
use serde_json::{Value, json};

/// A folder is listed again when its listing is older than this (files come and go).
const FOLDER_FRESH_SECONDS: i64 = 30;
/// A file's details and picture are kept this long: a file on the stick does not change
/// without a `FILE_CHANGED` (which forgets it at once) or a new size in its folder.
const FILE_FRESH_SECONDS: i64 = 6 * 3600;
/// Not asked again while an answer may still be on its way (a MINI takes 2 to 4 s a file;
/// a command waits at most two minutes for one).
const ASK_EVERY_SECONDS: i64 = 6;
const PREFETCH_ASK_EVERY_SECONDS: i64 = 120;
/// At most this many files of a folder are read ahead.
const PREFETCH_MAX: usize = 60;
/// A command for the log, on one line.
pub fn for_the_log(body: &str) -> String {
    body.replace('\n', " | ")
}

/// A path on the printer's storage: under its root (`storage_root`), no `..`, not too long.
fn storage_path(path: &str, root: &str) -> Option<String> {
    let path = path.trim().trim_end_matches('/');
    let ok = (path == root || path.strip_prefix(root).is_some_and(|r| r.starts_with('/')))
        && path.len() <= 200
        && !path.split('/').any(|p| p == ".." || p == ".")
        && !path.contains(['\\', '\0', '\n', '"']);
    ok.then(|| path.to_owned())
}

fn parent(path: &str) -> &str {
    match path.rfind('/') {
        Some(0) | None => path,
        Some(i) => &path[..i],
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// What the printer last said of a path and when, and when it was last asked.
type Seen = (Option<(Value, i64)>, Option<i64>);

/// A transfer of a space's file to a printer.
#[derive(Debug, Clone)]
pub struct Transfer {
    pub iv: String,
    pub machine: String,
    pub space: i64,
    pub file: String,
    pub size: u64,
    pub path: String,
    pub job: Option<i64>,
    pub print_after: bool,
    pub state: String,
}

/// What became of a transfer placed on a Buddy printer ([`Store::place`]).
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Placed {
    /// The download went out.
    Sent,
    /// It waits for the folder's listing.
    Looking,
    /// A file by that name is there: it waits for the user (Replace).
    Taken,
    /// A file by that name is there and this one overwrites it: deleted first, then sent.
    Replacing,
    /// The printer takes no commands.
    NotSent,
    /// Its job is over (stopped while it waited): nothing goes, the transfer fails.
    Over,
    /// The hub's own copy is there, listed with the same size: printed (a job) without a
    /// download.
    Already,
}

/// The columns of a transfer, as the transfer queries read them ([`TransferRow`]).
macro_rules! transfer_select {
    ($tail:literal) => {
        concat!(
            "SELECT iv, machine_id, space_id, file_id, size, path, job_id, print_after, state
             FROM printer_transfers WHERE ",
            $tail
        )
    };
}

#[derive(sqlx::FromRow)]
struct TransferRow {
    iv: String,
    machine_id: String,
    space_id: i64,
    file_id: String,
    size: i64,
    path: String,
    job_id: Option<i64>,
    print_after: bool,
    state: String,
}

impl From<TransferRow> for Transfer {
    fn from(r: TransferRow) -> Self {
        Transfer {
            iv: r.iv,
            machine: r.machine_id,
            space: r.space_id,
            file: r.file_id,
            size: r.size as u64,
            path: r.path,
            job: r.job_id,
            print_after: r.print_after,
            state: r.state,
        }
    }
}

/// What a printer's stick holds and what is on its way to it, on Postgres
/// (`store/migrations/20261118000300_machines.sql`). Each in the machine's space's transaction (the
/// caller says the space); a printer's stick moves with it to another space (Store::move_machine).
impl Store {
    /// What the printer last said of a path, and when (Unix seconds); and when it was last
    /// asked.
    async fn printer_file(&self, space: i64, machine: &str, path: &str) -> sqlx::Result<Seen> {
        let mut tx = self.pg().space(space).await?;
        let row = sqlx::query!(
            "SELECT data, unix_seconds(at) AS at, unix_seconds(asked_at) AS asked_at
             FROM printer_files WHERE machine_id = $1 AND path = $2",
            machine,
            path
        )
        .fetch_optional(&mut *tx)
        .await?;
        Ok(match row {
            Some(r) => (
                r.data.and_then(|d| serde_json::from_str(&d).ok()).zip(r.at),
                r.asked_at,
            ),
            None => (None, None),
        })
    }

    async fn set_printer_file(
        &self,
        space: i64,
        machine: &str,
        path: &str,
        data: &Value,
    ) -> sqlx::Result<()> {
        let mut tx = self.pg().space(space).await?;
        sqlx::query!(
            "INSERT INTO printer_files (machine_id, space_id, path, data, at) VALUES ($1, $2, $3, $4, at_unix($5))
             ON CONFLICT (machine_id, path) DO UPDATE SET data = excluded.data, at = excluded.at",
            machine,
            space,
            path,
            data.to_string(),
            now()
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    async fn asked_printer_file(&self, space: i64, machine: &str, path: &str) -> sqlx::Result<()> {
        let mut tx = self.pg().space(space).await?;
        sqlx::query!(
            "INSERT INTO printer_files (machine_id, space_id, path, asked_at) VALUES ($1, $2, $3, at_unix($4))
             ON CONFLICT (machine_id, path) DO UPDATE SET asked_at = excluded.asked_at",
            machine,
            space,
            path,
            now()
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// A path changed: it and its folder are read again when next looked at.
    async fn forget_printer_path(&self, space: i64, machine: &str, path: &str) -> sqlx::Result<()> {
        let mut tx = self.pg().space(space).await?;
        sqlx::query!(
            "UPDATE printer_files SET at = at_unix(0), asked_at = NULL
             WHERE machine_id = $1 AND (path = $2 OR path = $3)",
            machine,
            path,
            parent(path)
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// A new transfer of a file to a printer's stick: its id (the `iv` column), random.
    /// For a job, the file is printed once it is there.
    async fn create_transfer(
        &self,
        space: i64,
        machine: &str,
        file: &str,
        size: u64,
        path: &str,
        job: Option<i64>,
    ) -> sqlx::Result<Transfer> {
        let mut tx = self.pg().space(space).await?;
        let print_after = job.is_some();
        // The transfer's id, as it was the iv of the encrypted download Buddy 8.0.2 no longer
        // has (#212); its `key` column stays empty.
        let mut iv = [0u8; 16];
        rand::rngs::OsRng.fill_bytes(&mut iv[..12]);
        let transfer = Transfer {
            iv: hex(&iv),
            machine: machine.to_owned(),
            space,
            file: file.to_owned(),
            size,
            path: path.to_owned(),
            job,
            print_after,
            state: "waiting".to_owned(),
        };
        sqlx::query!(
            "INSERT INTO printer_transfers (iv, machine_id, space_id, file_id, key, size, path, job_id, print_after, created_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, at_unix($10))",
            transfer.iv,
            machine,
            space,
            file,
            "",
            size as i64,
            path,
            job,
            print_after,
            now()
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(transfer)
    }

    /// The paths on a printer's stick that we put there (downloads that got through).
    async fn sent_paths(&self, space: i64, machine: &str) -> sqlx::Result<Vec<String>> {
        let mut tx = self.pg().space(space).await?;
        sqlx::query_scalar!(
            r#"SELECT DISTINCT path AS "path!" FROM printer_transfers
               WHERE machine_id = $1 AND state IN ('finished', 'starting', 'printing', 'done')"#,
            machine
        )
        .fetch_all(&mut *tx)
        .await
    }

    /// A file we put on the stick is not there any more: its transfers no longer say so.
    async fn gone_from_stick(&self, space: i64, machine: &str, path: &str) -> sqlx::Result<()> {
        let mut tx = self.pg().space(space).await?;
        sqlx::query!(
            "UPDATE printer_transfers SET state = 'gone'
             WHERE machine_id = $1 AND path = $2 AND state IN ('finished', 'done')",
            machine,
            path
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Where this file already is on the printer's stick, put there by us before: the same
    /// file (and size), so it need not go again. With when that transfer began.
    async fn on_stick(
        &self,
        space: i64,
        machine: &str,
        file: &str,
        size: u64,
    ) -> sqlx::Result<Option<(String, i64)>> {
        let mut tx = self.pg().space(space).await?;
        Ok(sqlx::query!(
            r#"SELECT path, unix_seconds(created_at) AS "created_at!" FROM printer_transfers
               WHERE machine_id = $1 AND file_id = $2 AND size = $3
                 AND state IN ('finished', 'starting', 'printing', 'done')
               ORDER BY created_at DESC LIMIT 1"#,
            machine,
            file,
            size as i64
        )
        .fetch_optional(&mut *tx)
        .await?
        .map(|r| (r.path, r.created_at)))
    }

    /// How many files are on their way to a machine (what holds it in its space,
    /// [`Store::move_machine`], in its transaction on the admin pool).
    pub(crate) async fn files_on_their_way(
        admin: &mut sqlx::PgConnection,
        machine: &str,
    ) -> sqlx::Result<i64> {
        sqlx::query_scalar!(
            r#"SELECT COUNT(*) AS "n!" FROM printer_transfers WHERE machine_id = $1 AND state IN ('waiting', 'sent')"#,
            machine
        )
        .fetch_one(admin)
        .await
    }

    /// A machine moved to another space: its transfers not through yet fail (in
    /// [`Store::move_machine`]'s transaction on the admin pool).
    pub(crate) async fn transfers_moved_away(
        admin: &mut sqlx::PgConnection,
        machine: &str,
    ) -> sqlx::Result<()> {
        sqlx::query!(
            "UPDATE printer_transfers SET state = 'failed', reason = 'the machine moved to another space'
             WHERE machine_id = $1 AND state NOT IN ('finished', 'done', 'failed')",
            machine
        )
        .execute(admin)
        .await?;
        Ok(())
    }

    /// Prints a file that is on the stick: START_PRINT, and the transfer waits for it.
    async fn print_from_stick(&self, transfer: &Transfer, machine: &str) -> Result<(), BoxError> {
        let command = json!({"command": "START_PRINT", "kwargs": {"path": transfer.path}});
        let label = format!("Print {}", transfer.path.rsplit('/').next().unwrap_or(""));
        let link = self.link_of(transfer.space, machine).await?;
        let id = self.lock().unwrap().queue_connect_command(
            link.as_deref(),
            machine,
            &label,
            &command,
            false,
        );
        if let Some(id) = id {
            self.set_transfer(transfer.space, &transfer.iv, "starting", Some(id), None)
                .await?;
        }
        Ok(())
    }

    /// A Buddy printer's transfer, placed as the owner decided (2026-11-24, #212 c, B5): the
    /// destination looked at first. Buddy refuses a download to a name it holds
    /// (`transfers/transfer.cpp:102-107`, `planner.cpp:813-814`); what the hub does about it is
    /// ours: with a listing of the folder less than `FOLDER_FRESH_SECONDS` old, a name that is
    /// there waits for the user (`taken`, Replace), any other goes out. Without one, the
    /// folder is asked for (`SEND_FILE_INFO`) and the transfer waits (`looking`) until it is
    /// listed ([`on_event`], `FILE_INFO`).
    async fn place(&self, transfer: &Transfer, name: &str) -> Result<Placed, BoxError> {
        let (space, machine) = (transfer.space, transfer.machine.as_str());
        if self.job_is_over(transfer).await? {
            return Ok(Placed::Over);
        }
        let (folder, file_name) = transfer.path.rsplit_once('/').unwrap_or(("", ""));
        let (entry, asked) = self.printer_file(space, machine, folder).await?;
        if !entry
            .as_ref()
            .is_some_and(|(_, at)| now() - at < FOLDER_FRESH_SECONDS)
        {
            // Asked once: while the same ask waits or is on its way it is not queued again
            // (`queue_connect_command`), and its answer settles the transfer: FILE_INFO goes on
            // (`place_looking`), REJECTED fails it ([`on_event`]).
            let link = self.link_of(space, machine).await?;
            let command = json!({"command": "SEND_FILE_INFO", "kwargs": {"path": folder}});
            let queued = self.lock().unwrap().queue_connect_command(
                link.as_deref(),
                machine,
                &format!("Read {folder}"),
                &command,
                true,
            );
            if queued.is_some() && asked.is_none_or(|a| now() - a >= ASK_EVERY_SECONDS) {
                self.asked_printer_file(space, machine, folder).await?;
            }
            self.set_transfer(space, &transfer.iv, "looking", queued, None)
                .await?;
            return Ok(Placed::Looking);
        }
        let names = listed_in(self, space, machine, folder)
            .await
            .unwrap_or_default();
        // The hub's own copy (sent there by it before, this file and size), still listed with
        // the same size: "has not changed since" (owner, 2026-11-24, B5; the size is what the
        // listing says of a file, `render.cpp:1226-1228`).
        let listed_size = entry.as_ref().and_then(|(listing, _)| {
            listing["children"]
                .as_array()?
                .iter()
                .find(|c| c["display_name"] == file_name || c["name"] == file_name)?["size"]
                .as_u64()
        });
        let own = self
            .on_stick(space, machine, &transfer.file, transfer.size)
            .await?
            .is_some_and(|(path, _)| path == transfer.path);
        if own && listed_size == Some(transfer.size) {
            self.set_transfer(
                space,
                &transfer.iv,
                "finished",
                None,
                Some("on the stick already"),
            )
            .await?;
            if let Some(job) = transfer.job {
                self.print_from_stick(transfer, machine).await?;
                self.set_job(space, job, JobState::Printing, None).await?;
            }
            self.changed();
            return Ok(Placed::Already);
        }
        if names.iter().any(|n| n == file_name) {
            if self.overwrites(space, &transfer.file).await? {
                return self.replace_on_stick(transfer, machine).await;
            }
            let why = format!("a file named {file_name} is on the stick already");
            self.set_transfer(space, &transfer.iv, "taken", None, Some(&why))
                .await?;
            self.changed();
            return Ok(Placed::Taken);
        }
        if self.start_transfer(transfer, name).await?.is_none() {
            return Ok(Placed::NotSent);
        }
        if let Some(job) = transfer.job {
            self.set_job(space, job, JobState::Printing, None).await?;
        }
        Ok(Placed::Sent)
    }

    /// A file of the OctoPrint upload overwrites a name that is there, as OctoPrint does
    /// (`files.py:701`, `allow_overwrite=True`) and PrusaLink's OctoPrint upload
    /// (`files_legacy.py:193-196`: refused only for the file being printed; owner, 2026-11-30).
    /// Buddy refuses a download to a name it holds (`transfer.cpp:102-107`), so `DELETE_FILE`
    /// first, as Replace; Buddy refuses that for a file in use ("File is busy",
    /// `marlin_printer.cpp:617-627`), and its FILE_CHANGED sends the download ([`on_event`]).
    async fn replace_on_stick(
        &self,
        transfer: &Transfer,
        machine: &str,
    ) -> Result<Placed, BoxError> {
        let name = transfer.path.rsplit('/').next().unwrap_or("");
        let command = json!({"command": "DELETE_FILE", "kwargs": {"path": transfer.path}});
        let link = self.link_of(transfer.space, machine).await?;
        let Some(id) = self.lock().unwrap().queue_connect_command(
            link.as_deref(),
            machine,
            &format!("Delete {name}, to replace it"),
            &command,
            false,
        ) else {
            return Ok(Placed::NotSent);
        };
        self.set_transfer(transfer.space, &transfer.iv, "deleting", Some(id), None)
            .await?;
        self.changed();
        Ok(Placed::Replacing)
    }

    /// A machine's transfers in one state.
    async fn transfers_in(
        &self,
        space: i64,
        machine: &str,
        state: &str,
    ) -> sqlx::Result<Vec<Transfer>> {
        let mut tx = self.pg().space(space).await?;
        let rows: Vec<TransferRow> =
            sqlx::query_as(transfer_select!("machine_id = $1 AND state = $2"))
                .bind(machine)
                .bind(state)
                .fetch_all(&mut *tx)
                .await?;
        tx.commit().await?;
        Ok(rows.into_iter().map(Transfer::from).collect())
    }

    /// A transfer waiting for its job (B5) whose job ended meanwhile (stopped while it waited):
    /// it fails, and nothing more goes for it.
    async fn job_is_over(&self, transfer: &Transfer) -> Result<bool, BoxError> {
        let Some(job) = transfer.job else {
            return Ok(false);
        };
        let over = self.job(transfer.space, job).await?.is_none_or(|j| {
            matches!(
                j.state,
                JobState::Finished | JobState::Stopped | JobState::Failed
            )
        });
        if over {
            self.set_transfer(
                transfer.space,
                &transfer.iv,
                "failed",
                None,
                Some("its job is over"),
            )
            .await?;
            self.changed();
        }
        Ok(over)
    }

    /// A space's transfers waiting for the user to replace a file (`taken`), with their
    /// file's name: (machine, transfer, path, file name, why).
    pub(crate) async fn names_taken(
        &self,
        space: i64,
    ) -> sqlx::Result<Vec<(String, String, String, String, Option<String>)>> {
        let mut tx = self.pg().space(space).await?;
        let rows = sqlx::query_as(
            "SELECT t.machine_id, t.iv, t.path, f.name, t.reason FROM printer_transfers t
             JOIN files f ON f.space_id = t.space_id AND f.id = t.file_id
             LEFT JOIN jobs j ON j.space_id = t.space_id AND j.id = t.job_id
             WHERE t.space_id = $1 AND t.state = 'taken'
               AND (j.id IS NULL OR j.state NOT IN ('finished', 'stopped', 'failed'))
             ORDER BY t.created_at",
        )
        .bind(space)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(rows)
    }

    /// The transfers that waited for this folder's listing, placed now it is there.
    async fn place_looking(&self, space: i64, machine: &str, folder: &str) -> Result<(), BoxError> {
        for transfer in self.transfers_in(space, machine, "looking").await? {
            if transfer.path.rsplit_once('/').map(|(f, _)| f) != Some(folder) {
                continue;
            }
            let name = self
                .file(space, &transfer.file)
                .await?
                .map(|f| f.name)
                .unwrap_or_default();
            self.place(&transfer, &name).await?;
        }
        Ok(())
    }

    /// Everything on a printer's stick is read again when next looked at.
    async fn forget_printer_stick(&self, space: i64, machine: &str) -> sqlx::Result<()> {
        let mut tx = self.pg().space(space).await?;
        sqlx::query!(
            "UPDATE printer_files SET at = at_unix(0), asked_at = NULL WHERE machine_id = $1",
            machine
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// A path deleted from the stick: forgotten, and taken out of its folder's listing
    /// (which stays as fresh as it was: the rest of the folder did not change). In one
    /// transaction.
    async fn drop_printer_path(&self, space: i64, machine: &str, path: &str) -> sqlx::Result<()> {
        let mut tx = self.pg().space(space).await?;
        // `LIKE` as SQLite had it: ASCII case does not matter.
        sqlx::query!(
            "DELETE FROM printer_files WHERE machine_id = $1 AND (path = $2 OR path ILIKE $3)",
            machine,
            path,
            format!("{path}/%")
        )
        .execute(&mut *tx)
        .await?;
        let folder = parent(path);
        let name = path.rsplit('/').next().unwrap_or("");
        let listing = sqlx::query!(
            "SELECT data, unix_seconds(at) AS at FROM printer_files
             WHERE machine_id = $1 AND path = $2 FOR UPDATE",
            machine,
            folder
        )
        .fetch_optional(&mut *tx)
        .await?
        .and_then(|r| {
            r.data
                .and_then(|d| serde_json::from_str::<Value>(&d).ok())
                .zip(r.at)
        });
        if let Some((mut data, at)) = listing
            && let Some(children) = data["children"].as_array_mut()
        {
            let before = children.len();
            // By its short name or its long one: Buddy writes `old_path` as the path the
            // command carried (`render.cpp:727-729`), the long one for the hub's Replace.
            children.retain(|c| {
                c["name"].as_str() != Some(name) && c["display_name"].as_str() != Some(name)
            });
            if children.len() != before {
                if let Some(count) = data["file_count"].as_i64() {
                    data["file_count"] = json!(count - 1);
                }
                sqlx::query!(
                    "UPDATE printer_files SET data = $3, at = at_unix($4) WHERE machine_id = $1 AND path = $2",
                    machine,
                    folder,
                    data.to_string(),
                    at
                )
                .execute(&mut *tx)
                .await?;
            }
        }
        tx.commit().await
    }

    /// What a folder's listing says of one of its children, by its path.
    async fn listed_child(
        &self,
        space: i64,
        machine: &str,
        path: &str,
    ) -> sqlx::Result<Option<Value>> {
        let name = path.rsplit('/').next().unwrap_or("");
        Ok(self
            .printer_file(space, machine, parent(path))
            .await?
            .0
            .and_then(|(data, _)| {
                data["children"]
                    .as_array()?
                    .iter()
                    .find(|c| c["name"].as_str() == Some(name))
                    .cloned()
            }))
    }

    async fn transfer_of_command(
        &self,
        space: i64,
        machine: &str,
        command: u32,
    ) -> sqlx::Result<Option<Transfer>> {
        let mut tx = self.pg().space(space).await?;
        let row: Option<TransferRow> =
            sqlx::query_as(transfer_select!("machine_id = $1 AND command_id = $2"))
                .bind(machine)
                .bind(command as i64)
                .fetch_optional(&mut *tx)
                .await?;
        Ok(row.map(Transfer::from))
    }

    async fn transfer_of_job(&self, space: i64, job: i64) -> sqlx::Result<Option<Transfer>> {
        let mut tx = self.pg().space(space).await?;
        let row: Option<TransferRow> = sqlx::query_as(transfer_select!(
            "job_id = $1 ORDER BY created_at DESC LIMIT 1"
        ))
        .bind(job)
        .fetch_optional(&mut *tx)
        .await?;
        Ok(row.map(Transfer::from))
    }

    async fn set_transfer(
        &self,
        space: i64,
        iv: &str,
        state: &str,
        command: Option<u32>,
        reason: Option<&str>,
    ) -> sqlx::Result<()> {
        let mut tx = self.pg().space(space).await?;
        sqlx::query!(
            "UPDATE printer_transfers SET state = $2, command_id = COALESCE($3, command_id), reason = $4 WHERE iv = $1",
            iv,
            state,
            command.map(i64::from),
            reason
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Queues the download of a transfer on its printer.
    async fn start_transfer(
        &self,
        transfer: &Transfer,
        name: &str,
    ) -> Result<Option<u32>, BoxError> {
        let marlin = self
            .machine(transfer.space, &transfer.machine)
            .await?
            .is_some_and(|m| crate::prusa_connect::sdk_storage(&m));
        // The agent's SDK fetches the file as it fetches one
        // (`__init__.py:457-483`, `/p/teams/{team_id}/files/{hash}/raw`), into its storage,
        // `printing` off: the print starts by `START_PRINT` once it is there, as a stick's.
        let (command, what) = if marlin {
            let command = json!({
                "command": "START_CONNECT_DOWNLOAD",
                "kwargs": {
                    "path": transfer.path,
                    "team_id": transfer.space,
                    "hash": transfer.file,
                    "printing": false,
                }
            });
            (command, format!("Send {name} to the printer"))
        } else {
            // Buddy 8.0.2 (WEBSOCKET) fetches it over its socket (`inline_download.rs`):
            // `ARGS_INLINE_DOWN = ArgPath | ArgOrigSize | ArgTeamId | ArgHash` (`command.cpp:98`).
            let command = json!({
                "command": "START_CONNECT_DOWNLOAD",
                "kwargs": {
                    "path": transfer.path,
                    "orig_size": transfer.size,
                    "team_id": transfer.space,
                    "hash": transfer.file,
                }
            });
            (command, format!("Send {name} to the USB stick"))
        };
        let link = self.link_of(transfer.space, &transfer.machine).await?;
        let id = self.lock().unwrap().queue_connect_command(
            link.as_deref(),
            &transfer.machine,
            &what,
            &command,
            false,
        );
        if let Some(id) = id {
            self.set_transfer(transfer.space, &transfer.iv, "sent", Some(id), None)
                .await?;
        }
        Ok(id)
    }
}

/// Prusa Connect's `stagedWarning` (`xbuddy/landing.go:69-72`, @2e8c62b), with a capital.
const STAGED_WARNING: &str = "The printer has the whole file and has not moved it into place yet, \
     usually because the file is open, for example in the print preview. \
     It cannot be deleted or replaced until the print preview or the end-of-print screen on the printer is closed";

/// Prusa Connect's `explained` (`xbuddy/filemanager.go:75-93`, @2e8c62b): the firmware's
/// "File is being transferred" replaced by what a person does about it; any other reason as it
/// came.
fn held_explained(reason: &str) -> String {
    if reason != "File is being transferred" {
        return reason.to_owned();
    }
    "The printer kept its file at this path because it still has it open, \
     in a transfer, the print preview, a print or the end-of-print screen. \
     Close it or let it end on the printer, then try again"
        .to_owned()
}

/// Where a job's file goes on the printer: a Marlin printer's agent storage (part 9; its name,
/// `gcodes`, is the agent's), a Prusa's USB stick.
async fn storage_root(
    store: &Store,
    space: i64,
    machine: &str,
    path: Option<&str>,
) -> Result<Root, BoxError> {
    let root = store.machine(space, machine).await?.as_ref().map_or_else(
        || Root {
            path: "/usb".to_owned(),
            read_only: false,
        },
        |m| root_of_path(m, path),
    );
    Ok(read_only_by_listing(store, space, machine, root).await?)
}

/// A storage is read only when its INFO entry says so, or when its own folder, as the printer
/// listed it, is: the SDK sends `read_only` in a storage's entry only when it has a path on the
/// disk (`files.py:322-323`, `if self.path_storage`), so the SD card says it in its tree's root
/// (PrusaLink's `SDFile`, read only, `sdk_augmentation/file.py`).
async fn read_only_by_listing(
    store: &Store,
    space: i64,
    machine: &str,
    mut root: Root,
) -> sqlx::Result<Root> {
    if !root.read_only
        && let (Some((data, _)), _) = store.printer_file(space, machine, &root.path).await?
    {
        root.read_only = data["read_only"].as_bool() == Some(true);
    }
    Ok(root)
}

/// A storage of a printer, as the Files tab shows it: its mountpoint and whether it is read only
/// (the SD card of a Marlin printer, as PrusaLink attaches it, `sd_card.py`).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub(crate) struct Root {
    pub path: String,
    pub read_only: bool,
}

/// A printer's storages: the one `root_of` names first, then each other one its INFO named or a
/// MEDIUM_INSERTED added (`prusa_connect::medium`), in the order they came.
pub(crate) fn storages_of(machine: &crate::store::Machine) -> Vec<Root> {
    let named = machine
        .details
        .as_ref()
        .map(|d| d.storages.as_slice())
        .unwrap_or_default();
    // PrusaLink names its own: its folder (`basename` of `[printer] directory`,
    // `prusa_link.py:934-936`) and `/SD Card` (`:944`, `const.py:128`), in its INFO.
    let first = match named.iter().find(|s| !s.path.is_empty()) {
        Some(s) if crate::prusa_connect::prusalink(machine) => s.path.as_str(),
        _ => root_of(machine),
    };
    let mut roots = vec![Root {
        path: first.to_owned(),
        read_only: named.iter().any(|s| s.path == first && s.read_only),
    }];
    for s in named {
        if !s.path.is_empty() && !roots.iter().any(|r| r.path == s.path) {
            roots.push(Root {
                path: s.path.clone(),
                read_only: s.read_only,
            });
        }
    }
    roots
}

/// The storage a path is on; the first storage for none, or a path on none of them (which
/// `storage_path` then refuses).
fn root_of_path(machine: &crate::store::Machine, path: Option<&str>) -> Root {
    let mut roots = storages_of(machine);
    let at = path.map(|p| p.trim().trim_end_matches('/')).and_then(|p| {
        roots.iter().position(|r| {
            p == r.path || p.strip_prefix(&r.path).is_some_and(|x| x.starts_with('/'))
        })
    });
    roots.swap_remove(at.unwrap_or(0))
}

/// A read-only storage takes no file, folder or delete: said before the printer is asked.
fn refused_read_only(root: &Root) -> Option<Response> {
    root.read_only.then(|| {
        (
            StatusCode::CONFLICT,
            format!("{} is read only", root.path.trim_start_matches('/')),
        )
            .into_response()
    })
}

/// The root of a printer's storage on its Connect (see `storage_root`).
pub(crate) fn root_of(machine: &crate::store::Machine) -> &'static str {
    if crate::prusa_connect::cutter_agent(machine) {
        "/cuts"
    } else if crate::prusa_connect::marlin_agent(machine) {
        "/gcodes"
    } else {
        "/usb"
    }
}

/// Whether a file is binary G-code by its name, as the hub takes it (`files.rs` `suits`).
fn is_bgcode(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".bgcode")
}

/// A file's name in the agent's storage: a `.bgcode` goes there converted, named as libbgcode's
/// `bgcode` command names what it converts (`cmd/main.cpp:182-187`: the name less its extension,
/// then `.gcode`).
fn agent_name(name: &str) -> String {
    if is_bgcode(name) {
        format!("{}.gcode", &name[..name.len() - ".bgcode".len()])
    } else {
        name.to_owned()
    }
}

/// What the agent downloads of a file (`prusa_connect.rs` `raw_file`): the file, or for a
/// `.bgcode` the text G-code the libbgcode port converts it to (#279). A file libbgcode refuses
/// is `InvalidData`, with libbgcode's message.
pub(crate) async fn bytes_for_agent(
    path: &std::path::Path,
    name: &str,
) -> std::io::Result<Vec<u8>> {
    let bytes = tokio::fs::read(path).await?;
    if !is_bgcode(name) {
        return Ok(bytes);
    }
    tokio::task::spawn_blocking(move || {
        crate::bgcode::to_gcode(&bytes).map_err(|error| {
            std::io::Error::new(std::io::ErrorKind::InvalidData, error.to_string())
        })
    })
    .await
    .map_err(std::io::Error::other)?
}

/// A free name on the stick for a file: plain ASCII letters, digits, `-` and `_` (what FAT
/// takes everywhere), its extension kept, a number added if the folder has one by that name.
fn stick_name(name: &str, taken: &[String]) -> String {
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) => (stem, ext.to_ascii_lowercase()),
        None => (name, "gcode".to_owned()),
    };
    let mut clean: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    clean.truncate(60);
    if clean.trim_matches('_').is_empty() {
        clean = "file".to_owned();
    }
    let mut candidate = format!("{clean}.{ext}");
    let mut n = 2;
    while taken.iter().any(|t| t.eq_ignore_ascii_case(&candidate)) {
        candidate = format!("{clean}-{n}.{ext}");
        n += 1;
    }
    candidate
}

/// The long names in a folder, as the printer last listed it.
/// The names on the stick in a folder, as far as we know: what the printer listed, and what
/// we put there ourselves (a listing can be older than our last upload).
async fn names_in(store: &Store, space: i64, machine: &str, folder: &str) -> Vec<String> {
    let mut names = listed_in(store, space, machine, folder)
        .await
        .unwrap_or_default();
    names.extend(
        store
            .sent_paths(space, machine)
            .await
            .unwrap_or_default()
            .into_iter()
            .filter_map(|p| {
                p.strip_prefix(folder)
                    .and_then(|rest| rest.strip_prefix('/'))
                    .filter(|name| !name.contains('/'))
                    .map(str::to_owned)
            }),
    );
    names
}

/// Where a file we put on the stick before still is. Not where the printer's listing of
/// that folder no longer has it: deleted since (on the printer, or by us; the printer says
/// so by its short name, which no transfer of ours is known by), and so forgotten.
async fn still_on_stick(
    store: &Store,
    space: i64,
    machine: &str,
    file: &str,
    size: u64,
) -> sqlx::Result<Option<String>> {
    let Some((path, began)) = store.on_stick(space, machine, file, size).await? else {
        return Ok(None);
    };
    let (folder, name) = path.rsplit_once('/').unwrap_or(("/usb", path.as_str()));
    // Only a listing the printer gave after the transfer (one from before it does not have
    // the file yet; a finished transfer marks its folder to be read again, `at` 0).
    let Some((listing, at)) = store.printer_file(space, machine, folder).await?.0 else {
        return Ok(Some(path));
    };
    if at <= began {
        return Ok(Some(path));
    }
    let child = listing["children"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|c| c["display_name"] == name || c["name"] == name);
    match child {
        None => {
            store.gone_from_stick(space, machine, &path).await?;
            Ok(None)
        }
        // Changed on the stick since (owner, 2026-11-24, B5: only an unchanged copy is
        // printed without sending it again): a file by that name, not ours any more.
        Some(c) if c["size"].as_u64().is_some_and(|s| s != size) => Ok(None),
        Some(_) => Ok(Some(path)),
    }
}

/// The names (long and short) the printer last listed in a folder of its stick; None when
/// it has not listed that folder yet.
async fn listed_in(store: &Store, space: i64, machine: &str, folder: &str) -> Option<Vec<String>> {
    let entry = store.printer_file(space, machine, folder).await.ok()?.0?;
    let children = entry.0["children"].as_array()?.clone();
    Some(
        children
            .iter()
            .flat_map(|c| [c["display_name"].as_str(), c["name"].as_str()])
            .flatten()
            .map(str::to_owned)
            .collect(),
    )
}

/// An event from a printer about its files and transfers (called for every event).
pub async fn on_event(
    store: &Store,
    token: &str,
    name: &str,
    event: &Value,
) -> Result<(), BoxError> {
    let Some((machine, space)) = store.placed(token).await? else {
        return Ok(());
    };
    let caller = store.caller(token).await?;
    let data = &event["data"];
    match name {
        // Its state changed; while it wants someone (ATTENTION) or is in error (ERROR), it says
        // what is on its screen (Buddy's connect/render.cpp: code, title, text, buttons).
        "STATE_CHANGED" => {
            let asks = matches!(event["state"].as_str(), Some("ATTENTION" | "ERROR"));
            let text = |key: &str| {
                data[key]
                    .as_str()
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    .map(str::to_owned)
            };
            // A dialog with a code and no words (the MINI's 12805): the words Prusa-Error-Codes
            // has for it, as Prusa Connect fills them in (`printer-dialog.svelte:89-91`).
            let named = text("code").and_then(|c| describe_printer_code(&c));
            let title = text("title").or_else(|| named.as_ref().map(|n| n.0.clone()));
            let body = text("text").or_else(|| named.and_then(|n| n.1));
            let mut store = store.lock().unwrap();
            match (asks, title, body) {
                (true, title, body) if title.is_some() || body.is_some() => {
                    let title = title.or_else(|| body.clone()).unwrap_or_default();
                    let mut body = body.unwrap_or_default();
                    // Prusa's error codes (Prusa-Error-Codes: printer, category, number in
                    // five digits) each have a help page at prusa.io/<code>, as the printer's
                    // own screen shows.
                    if let Some(code) = text("code") {
                        let help = if code.len() == 5 && code.bytes().all(|b| b.is_ascii_digit()) {
                            format!(", prusa.io/{code}")
                        } else {
                            Default::default()
                        };
                        body = format!("{body} (#{code}{help})").trim().to_owned();
                    }
                    store.asking.insert(machine.clone(), (title, body));
                    // Its buttons, answered from the website with DIALOG_ACTION: the dialog
                    // (the event's `dialog_id`, `render.cpp:673`) and the button's name.
                    // Buddy refuses a DIALOG_ACTION without a `dialog_id`, so the buttons are
                    // offered only when the printer named a dialog.
                    let buttons: Vec<String> = data["buttons"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|b| b.as_str().map(str::to_owned))
                        .collect();
                    let dialog = event["dialog_id"].as_u64();
                    store.dialogs.insert(machine.clone(), (buttons, dialog));
                }
                (true, ..) => {}
                (false, ..) => {
                    store.asking.remove(&machine);
                    store.dialogs.remove(&machine);
                }
            }
            store.changed();
        }
        // The print's objects (#213). Buddy 8.0.2 sends them when its cancel fingerprint (the
        // job id and the objects' revision, `marlin_printer.cpp:403-413`) changes
        // (`planner.cpp:521-526`) and as the answer to CANCEL_OBJECT / UNCANCEL_OBJECT
        // (`planner.cpp:824-836`), written as `render.cpp:748-762` does: `data.objects`, each
        // `{"canceled": <bool>, "id": <int>}`. Without `HAS_CANCEL_OBJECT` it has no `data`
        // (`render.cpp:746`, `:768`): no objects then.
        "CANCELABLE_CHANGED" => {
            let objects: Vec<crate::store::PrintObject> = data["objects"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|o| {
                    Some(crate::store::PrintObject {
                        id: u16::try_from(o["id"].as_u64()?).ok()?,
                        canceled: o["canceled"].as_bool()?,
                    })
                })
                .collect();
            let mut store = store.lock().unwrap();
            store.print_objects.insert(machine.clone(), objects);
            store.changed();
        }
        "FILE_INFO" => {
            let root = storage_root(store, space, &machine, data["path"].as_str()).await?;
            if let Some(path) = data["path"]
                .as_str()
                .and_then(|p| storage_path(p, &root.path))
            {
                store.set_printer_file(space, &machine, &path, data).await?;
                // A folder: its files' details and pictures are read ahead, one by one, and
                // a transfer that waited for its listing goes on (B5).
                if data["children"].is_array() {
                    prefetch(store, space, &machine, &path, data).await?;
                    store.place_looking(space, &machine, &path).await?;
                }
                store.changed();
            }
        }
        // Which file a print is (ours or the printer's own): said as it starts, and when
        // asked (SEND_JOB_INFO, see `on_report`); its telemetry only says how far.
        "JOB_INFO" => {
            if let Some(name) = data["display_name"]
                .as_str()
                .or_else(|| data["path"].as_str())
                .filter(|n| !n.is_empty())
            {
                let job = event["job_id"].as_u64().or_else(|| data["job_id"].as_u64());
                store
                    .lock()
                    .unwrap()
                    .printing_file
                    .insert(token.to_owned(), (job, name.to_owned()));
            }
        }
        // A file or folder made or deleted (by a command of ours, or on the printer itself).
        // Buddy 8.0.2 (connect/render.cpp:727-733): `old_path` when deleted, `new_path` when made,
        // `new_path` with `rescan` when several things changed at once; each path as the command
        // carried it, or as the printer names it for a change of its own (`render.cpp:724-733`).
        "FILE_CHANGED" => {
            if data["rescan"].as_bool() == Some(true) {
                store.forget_printer_stick(space, &machine).await?;
            }
            let root = storage_root(store, space, &machine, data["old_path"].as_str()).await?;
            if let Some(path) = data["old_path"]
                .as_str()
                .and_then(|p| storage_path(p, &root.path))
            {
                // Gone at once from its folder's listing: not shown until the folder is
                // read again.
                store.drop_printer_path(space, &machine, &path).await?;
            }
            if let Some(path) = data["new_path"].as_str() {
                store.forget_printer_path(space, &machine, path).await?;
            }
            // The file deleted to be replaced (Buddy answers a DELETE_FILE so,
            // `planner.cpp:894-897`, with its command's id): now the download.
            if let Some(command) = event["command_id"].as_u64()
                && let Some(transfer) = store
                    .transfer_of_command(space, &machine, command as u32)
                    .await?
                && transfer.state == "deleting"
                && !store.job_is_over(&transfer).await?
            {
                let name = store
                    .file(space, &transfer.file)
                    .await?
                    .map(|f| f.name)
                    .unwrap_or_default();
                if store.start_transfer(&transfer, &name).await?.is_some()
                    && let Some(job) = transfer.job
                {
                    store.set_job(space, job, JobState::Printing, None).await?;
                }
            }
            store.changed();
        }
        // A download's start is answered with TRANSFER_INFO (Buddy's handle_transfer_result,
        // 6.3 and later) once the printer takes it, but the file is still on its way: said
        // so, until TRANSFER_FINISHED (or a stop) settles the command.
        "TRANSFER_INFO" | "FINISHED" => {
            if let Some(command) = event["command_id"].as_u64()
                && let Some(transfer) = store
                    .transfer_of_command(space, &machine, command as u32)
                    .await?
                && !matches!(
                    transfer.state.as_str(),
                    "finished" | "failed" | "starting" | "printing" | "done"
                )
            {
                store.lock().unwrap().command_went(
                    caller.as_ref(),
                    command as u32,
                    crate::store::CommandState::Finished,
                    Some("taken: the file is on its way (see USB)".to_owned()),
                    Vec::new(),
                );
            }
        }
        "TRANSFER_FINISHED" | "TRANSFER_ABORTED" | "TRANSFER_STOPPED" => {
            let command = data["start_cmd_id"]
                .as_u64()
                .or_else(|| event["command_id"].as_u64());
            let transfer = match command {
                Some(c) => store
                    .transfer_of_command(space, &machine, c as u32)
                    .await
                    .ok()
                    .flatten(),
                None => None,
            };
            let Some(transfer) = transfer else {
                return Ok(());
            };
            store
                .forget_printer_path(space, &machine, &transfer.path)
                .await?;
            // The download command is done with its transfer, whatever it said before.
            if let Some(command) = command {
                let (state, reason) = if name == "TRANSFER_FINISHED" {
                    (crate::store::CommandState::Finished, None)
                } else {
                    (crate::store::CommandState::Rejected, Some(name.to_owned()))
                };
                store.lock().unwrap().command_went(
                    caller.as_ref(),
                    command as u32,
                    state,
                    reason,
                    Vec::new(),
                );
            }
            if name == "TRANSFER_FINISHED" {
                println!("on the stick: {}", transfer.path);
                store
                    .set_transfer(space, &transfer.iv, "finished", None, None)
                    .await?;
                // A temporary copy (D-J #225) goes once it is sent (`incoming.go`, `relayed`).
                store.forget_incoming(space, &transfer.file).await?;
                // A download opens the file's print preview on the printer's screen (Buddy's
                // one-click print), and while it shows the file stays where the download
                // put it, listed read-only. To print: started from there (Buddy takes
                // START_PRINT while the preview shows). Only to the stick: the preview is
                // closed (`on_report`; ours, approved, audit D6).
                if transfer.print_after {
                    store.print_from_stick(&transfer, &machine).await?;
                } else {
                    store.close_preview(space, &machine, Some(true)).await?;
                }
            } else {
                // Why, when it says: STORAGE_FAILURE (the USB stick), NETWORK_FAILURE.
                let why = match event["machine_reason"].as_str().filter(|r| !r.is_empty()) {
                    Some("STORAGE_FAILURE") => format!(
                        "the printer stopped the download ({name}): it could not write to its USB stick"
                    ),
                    Some("NETWORK_FAILURE") => format!(
                        "the printer stopped the download ({name}): it could not reach the hub"
                    ),
                    Some(reason) => format!("the printer stopped the download ({name}, {reason})"),
                    None => format!("the printer stopped the download ({name})"),
                };
                store
                    .set_transfer(space, &transfer.iv, "failed", None, Some(&why))
                    .await?;
                // Stopped by someone: its temporary copy (D-J #225) goes too; one that failed is
                // kept an hour, to be sent again (`incoming.go`, `sendSettled`, `incomingKeep`).
                if name == "TRANSFER_STOPPED" {
                    store.forget_incoming(space, &transfer.file).await?;
                }
                if let Some(job) = transfer.job {
                    store
                        .set_job(space, job, JobState::Failed, Some(&why))
                        .await?;
                }
            }
            store.changed();
        }
        // Refused at once, or started and then failed: for a download or a print of ours.
        "REJECTED" | "FAILED" => {
            if let Some(command) = event["command_id"].as_u64()
                && let Some(transfer) = store
                    .transfer_of_command(space, &machine, command as u32)
                    .await?
            {
                let why = event["reason"]
                    .as_str()
                    .unwrap_or("refused by the printer")
                    .to_owned();
                if transfer.state == "looking" {
                    // The folder could not be read (no stick, no such folder: Buddy's
                    // "File not found", `render.cpp:349-352`): every transfer that waited for it
                    // fails, and its job (owner, 2026-11-24, point 3).
                    let folder = parent(&transfer.path).to_owned();
                    let why = format!("the printer could not read {folder}: {why}");
                    for t in store.transfers_in(space, &machine, "looking").await? {
                        if parent(&t.path) != folder {
                            continue;
                        }
                        store
                            .set_transfer(space, &t.iv, "failed", None, Some(&why))
                            .await?;
                        if let Some(job) = t.job {
                            store
                                .set_job(space, job, JobState::Failed, Some(&why))
                                .await?;
                        }
                    }
                } else if transfer.state == "deleting" && why == "File not found" {
                    // Buddy found nothing to delete there (`planner.cpp:888-889`): the download
                    // is tried, and Buddy decides (FILE_EXISTS puts it back, below; owner,
                    // 2026-11-24, point 4).
                    let name = store
                        .file(space, &transfer.file)
                        .await?
                        .map(|f| f.name)
                        .unwrap_or_default();
                    if store.start_transfer(&transfer, &name).await?.is_some()
                        && let Some(job) = transfer.job
                    {
                        store.set_job(space, job, JobState::Printing, None).await?;
                    }
                } else if transfer.state == "deleting" {
                    // The file to be replaced was not deleted: it still waits for the user. The
                    // firmware's "File is being transferred" (a file it still holds open, in the
                    // print preview most often) is said as Prusa Connect says it, no retry
                    // (`reference/prusa-connect` @2e8c62b, `xbuddy/filemanager.go:75-93`).
                    let why = format!(
                        "the printer did not delete the file there: {}",
                        held_explained(&why)
                    );
                    store
                        .set_transfer(space, &transfer.iv, "taken", None, Some(&why))
                        .await?;
                } else if transfer.state == "sent"
                    && file_exists(event)
                    && !store
                        .machine(space, &machine)
                        .await?
                        .is_some_and(|m| crate::prusa_connect::sdk_storage(&m))
                {
                    // A file by that name is there after all: it waits for the user (Replace),
                    // and so does its job (owner, 2026-11-24, B5, A); one of the OctoPrint upload
                    // overwrites it (2026-11-30). Buddy says so in `machine_reason`
                    // (`planner.cpp:813-814`, `:308`), not in `reason`'s text.
                    if store.overwrites(space, &transfer.file).await? {
                        if let Some(job) = transfer.job {
                            store.set_job(space, job, JobState::Queued, None).await?;
                        }
                        store.replace_on_stick(&transfer, &machine).await?;
                        store.changed();
                        return Ok(());
                    }
                    store
                        .set_transfer(
                            space,
                            &transfer.iv,
                            "taken",
                            None,
                            Some("the printer says a file by that name is on the stick"),
                        )
                        .await?;
                    if let Some(job) = transfer.job {
                        store.set_job(space, job, JobState::Queued, None).await?;
                    }
                } else {
                    store
                        .set_transfer(space, &transfer.iv, "failed", None, Some(&why))
                        .await?;
                    if let Some(job) = transfer.job {
                        store
                            .set_job(space, job, JobState::Failed, Some(&why))
                            .await?;
                    }
                }
                store.changed();
            }
        }
        _ => {}
    }
    Ok(())
}

/// The title and text of a printer's code, ported from Prusa Connect's `describePrinterCode`
/// (`packages/svelte/src/i18n/printer-code.ts`, GPL-3.0), over its table generated from
/// Prusa-Error-Codes at 27d6a27 (`en.printerCode.json`, written by its own
/// `generate-printer-error-codes` with that commit as `data/printer_codes.json`).
/// A printer's own words first (`XX805.p12` for the MINI), then every printer's (`XX805`); an
/// MMU code (04) only its own. None for a code the table does not name.
pub(crate) fn describe_printer_code(code: &str) -> Option<(String, Option<String>)> {
    static TABLE: std::sync::LazyLock<(Value, std::collections::HashMap<String, String>)> =
        std::sync::LazyLock::new(|| {
            let table: Value =
                serde_json::from_str(include_str!("data/printer_codes.json")).unwrap_or_default();
            // `XX301.p17_41.title`: printers 17 and 41 say error 301 their own way.
            let mut own = std::collections::HashMap::new();
            for key in table.as_object().into_iter().flat_map(|o| o.keys()) {
                let Some(name) = key
                    .strip_prefix("printerCode.xbuddy.")
                    .and_then(|k| k.strip_suffix(".title"))
                else {
                    continue;
                };
                if let Some((error, printers)) =
                    name.strip_prefix("XX").and_then(|n| n.split_once(".p"))
                {
                    for printer in printers.split('_') {
                        own.insert(format!("{printer}{error}"), name.to_owned());
                    }
                }
            }
            (table, own)
        });
    if code.len() != 5 || !code.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (table, own) = &*TABLE;
    let (printer, error) = code.split_at(2);
    let mut candidates = vec![own.get(code).cloned().unwrap_or_else(|| code.to_owned())];
    if printer != "04" {
        candidates.push(format!("XX{error}"));
    }
    let word = |key: &str, part: &str| {
        table[format!("printerCode.xbuddy.{key}.{part}")]
            .as_str()
            .map(str::to_owned)
    };
    let key = candidates.iter().find(|k| word(k, "title").is_some())?;
    Some((word(key, "title")?, word(key, "text")))
}

#[test]
fn a_code_without_words_is_named() {
    // The MINI's own words for 805 (`buddy-error-codes.yaml:1615-1618`), and every printer's.
    assert_eq!(
        describe_printer_code("12805"),
        Some((
            "Warning".to_owned(),
            Some("This G-code was set up for another filament type.".to_owned())
        ))
    );
    assert_eq!(
        describe_printer_code("13805").map(|n| n.1),
        Some(Some(
            "A filament specified in the G-code is either not loaded or wrong type.".to_owned()
        ))
    );
    assert_eq!(describe_printer_code("12999"), None);
    assert_eq!(describe_printer_code("X2805"), None);
}

/// Whether a REJECTED event says a file by that name is there already: Buddy's `machine_reason`
/// `FILE_EXISTS` (`planner.cpp:813-814`, `planner.cpp:308`), top level of the event, not the text of
/// `reason`.
pub(crate) fn file_exists(event: &Value) -> bool {
    event["machine_reason"].as_str() == Some("FILE_EXISTS")
}

/// Whether what the printer said of a file still holds: recent enough, and the same size
/// as its folder lists it now.
fn still_good(entry: &Option<(Value, i64)>, size: Option<u64>) -> bool {
    entry.as_ref().is_some_and(|(data, at)| {
        now() - at < FILE_FRESH_SECONDS
            && (size.is_none() || data["size"].as_u64().is_none() || data["size"].as_u64() == size)
    })
}

/// Asks the printer (in the background, behind anyone's own commands) for each printable file
/// of a folder whose details it does not have yet.
async fn prefetch(
    store: &Store,
    space: i64,
    machine: &str,
    folder: &str,
    listing: &Value,
) -> Result<(), BoxError> {
    let link = store.link_of(space, machine).await?;
    let root = storage_root(store, space, machine, Some(folder)).await?;
    let children = listing["children"].as_array().cloned().unwrap_or_default();
    let mut asked = 0;
    // A file still arriving is listed read only (Buddy); on a read-only storage every file is.
    for child in children
        .iter()
        .filter(|c| c["type"] == "PRINT_FILE" && (root.read_only || c["read_only"] != true))
    {
        let Some(name) = child["name"].as_str() else {
            continue;
        };
        let path = format!("{folder}/{name}");
        if storage_path(&path, &root.path).is_none() {
            continue;
        }
        let (entry, when) = store.printer_file(space, machine, &path).await?;
        if still_good(&entry, child["size"].as_u64())
            || when.is_some_and(|a| now() - a < PREFETCH_ASK_EVERY_SECONDS)
        {
            continue;
        }
        let command = json!({"command": "SEND_FILE_INFO", "kwargs": {"path": path}});
        let queued = store.lock().unwrap().queue_connect_command(
            link.as_deref(),
            machine,
            &format!("Read {path}"),
            &command,
            true,
        );
        if queued.is_some() {
            store.asked_printer_file(space, machine, &path).await?;
            asked += 1;
        }
        if asked >= PREFETCH_MAX {
            break;
        }
    }
    Ok(())
}

/// What the page shows of a file: its picture (whether there is one), time, material and
/// weight. The rest the printer sends (the slicer's whole configuration, for a text G-code)
/// stays here.
fn summary(data: &Value, at: i64) -> Value {
    let text = |k: &str| {
        data[k]
            .as_str()
            .map(str::to_owned)
            .or_else(|| data[k].as_f64().map(|n| n.to_string()))
    };
    json!({
        "picture": data["preview"].as_str().is_some_and(|p| !p.is_empty()),
        "at": at,
        "time": text("estimated printing time (normal mode)"),
        "material": text("filament_type").map(|m| m.replace(';', ", ")),
        "grams": text("filament used [g]"),
        "layer_mm": text("layer_height"),
        "nozzle_mm": text("nozzle_diameter"),
        "printer_model": text("printer_model"),
    })
}

/// After each report of a printer: a job waiting for it goes to its stick (when it is free),
/// and a job printing follows the printer's state to its end.
///
/// `active` is the machine's job that is not over ([`Store::active_job`]).
pub async fn on_report(
    store: &Store,
    token: &str,
    state: &str,
    job: Option<u64>,
    active: Option<crate::store::Job>,
) -> Result<(), BoxError> {
    let Some((machine, space)) = store.placed(token).await? else {
        return Ok(());
    };
    let link = store.link_of(space, &machine).await?;
    let link = link.as_deref();
    {
        let mut store = store.lock().unwrap();
        // A print whose file is not known here (started at the printer's screen, or before the
        // hub started): asked once, as Prusa Connect does; JOB_INFO answers.
        if let Some(job) = job
            && store
                .printing_file
                .get(token)
                .is_none_or(|(known, _)| *known != Some(job))
            && store.job_info_asked.get(token) != Some(&job)
        {
            store.job_info_asked.insert(token.to_owned(), job);
            let command = json!({"command": "SEND_JOB_INFO", "kwargs": {"job_id": job}});
            store.queue_connect_command(link, &machine, "Which file it prints", &command, true);
        }
        // No longer asking, or out of its error: what it said goes.
        if !matches!(state, "ATTENTION" | "ERROR") && store.asking.remove(&machine).is_some() {
            store.dialogs.remove(&machine);
            store.changed();
        }
    }
    // OURS, approved by the owner (2026-11-17, audit D6). Buddy opens a file's print preview
    // after a Connect download (`transfers/transfer.cpp:423-430`), and while it shows the file
    // stays read-only. Buddy 6.3.0 gave Connect no command that closes it (audit D6, not checked
    // again against 8.0.2): STOP_PRINT, SET_IDLE and DIALOG_ACTION do not apply; only its own screen
    // or M604 reach the abort (`marlin_server.cpp:1244-1251`). So a download only to the stick closes
    // the preview with M604 (in the preview Buddy only closes it, as its Back button; tried on the
    // MINI; in a print it would stop it), only as the answer to a report that says IDLE or READY
    // (owner, 2026-11-30: "ja, M604 ook in READY"), with nothing else to go before it. Anything else:
    // someone pressed Print, or it is busy; no preview to close then. Kept in the store, so a restart
    // of the hub does not leave it open (owner, 2026-11-30). Prusa Connect itself never closes it
    // (`reference/prusa-connect` @2e8c62b, `xbuddy/landing.go:60-72`).
    if store.close_preview(space, &machine, None).await? {
        if !matches!(state, "IDLE" | "READY") {
            store.close_preview(space, &machine, Some(false)).await?;
        } else if store.lock().unwrap().open_commands(&machine).is_empty() {
            store.close_preview(space, &machine, Some(false)).await?;
            store
                .lock()
                .unwrap()
                .queue_command(link, &machine, "Close the print preview", "M604");
        }
    }
    // Transfers still waiting for their folder's listing: asked again when the last ask is old
    // (`place`), with a job or without.
    for t in store.transfers_in(space, &machine, "looking").await? {
        let name = store
            .file(space, &t.file)
            .await?
            .map(|f| f.name)
            .unwrap_or_default();
        store.place(&t, &name).await?;
    }
    let Some(job) = active.filter(|j| j.machine_id == machine) else {
        return Ok(());
    };
    let transfer = store.transfer_of_job(space, job.id).await?;
    match (job.state, transfer) {
        (JobState::Queued, None) if matches!(state, "IDLE" | "READY" | "FINISHED" | "STOPPED") => {
            let Some(file) = store.file(space, &job.file_id).await? else {
                store
                    .set_job(space, job.id, JobState::Failed, Some("its file is gone"))
                    .await?;
                return Ok(());
            };
            let marlin = store
                .machine(space, &machine)
                .await?
                .is_some_and(|m| crate::prusa_connect::sdk_storage(&m));
            // The agent's storage: sent there before and still the same file, that copy printed,
            // no download. A Buddy printer's stick is looked at first ([`Store::place`], B5).
            if marlin
                && let Some(path) =
                    still_on_stick(store, space, &machine, &file.id, file.size).await?
            {
                let transfer = store
                    .create_transfer(space, &machine, &file.id, file.size, &path, Some(job.id))
                    .await?;
                store
                    .set_transfer(
                        space,
                        &transfer.iv,
                        "finished",
                        None,
                        Some("on the stick already"),
                    )
                    .await?;
                store.print_from_stick(&transfer, &machine).await?;
                store
                    .set_job(space, job.id, JobState::Printing, None)
                    .await?;
                return Ok(());
            }
            let root = storage_root(store, space, &machine, None).await?.path;
            let root = root.as_str();
            // A Buddy printer: where the hub put this file before, else under the file's name
            // (made plain, `stick_name`); the stick looked at first (B5). The agent's storage
            // as before.
            let taken = if marlin {
                names_in(store, space, &machine, root).await
            } else {
                Vec::new()
            };
            let own = if marlin {
                None
            } else {
                store
                    .on_stick(space, &machine, &file.id, file.size)
                    .await?
                    .map(|(path, _)| path)
            };
            let name = if marlin {
                agent_name(&file.name)
            } else {
                file.name.clone()
            };
            let path = own.unwrap_or_else(|| format!("{root}/{}", stick_name(&name, &taken)));
            let transfer = store
                .create_transfer(space, &machine, &file.id, file.size, &path, Some(job.id))
                .await?;
            if marlin {
                if store.start_transfer(&transfer, &file.name).await?.is_some() {
                    store
                        .set_job(space, job.id, JobState::Printing, None)
                        .await?;
                }
            } else {
                store.place(&transfer, &file.name).await?;
            }
        }
        (JobState::Printing | JobState::Paused | JobState::Stopping, Some(t)) => {
            match (t.state.as_str(), state) {
                ("starting", "PRINTING") => {
                    store
                        .set_transfer(space, &t.iv, "printing", None, None)
                        .await?
                }
                ("printing", "PAUSED") if job.state == JobState::Printing => {
                    store.set_job(space, job.id, JobState::Paused, None).await?
                }
                ("printing", "PRINTING") if job.state == JobState::Paused => {
                    store
                        .set_job(space, job.id, JobState::Printing, None)
                        .await?
                }
                ("printing", "FINISHED") => {
                    store.set_transfer(space, &t.iv, "done", None, None).await?;
                    store
                        .set_job(space, job.id, JobState::Finished, None)
                        .await?;
                }
                ("printing", "STOPPED" | "IDLE" | "READY") => {
                    store.set_transfer(space, &t.iv, "done", None, None).await?;
                    store
                        .set_job(space, job.id, JobState::Stopped, None)
                        .await?;
                }
                // #153: asked to stop before its print started (a START_PRINT the agent took, the
                // port then refused): it ends, as a job the machine does not run (`link.rs`).
                ("starting", "STOPPED" | "IDLE" | "READY") if job.state == JobState::Stopping => {
                    store.set_transfer(space, &t.iv, "done", None, None).await?;
                    store
                        .set_job(space, job.id, JobState::Stopped, None)
                        .await?;
                }
                ("printing" | "starting", "ERROR") => {
                    store.set_transfer(space, &t.iv, "done", None, None).await?;
                    store
                        .set_job(
                            space,
                            job.id,
                            JobState::Failed,
                            Some("the printer reports an error"),
                        )
                        .await?;
                }
                _ => {}
            }
        }
        _ => {}
    }
    Ok(())
}

/// The command for a job's pause, resume or stop on a printer on its built-in Connect.
pub fn job_control(store: &mut Legacy, link: Option<&str>, machine: &str, action: &str) {
    let command = match action {
        "pause" => "PAUSE_PRINT",
        "resume" => "RESUME_PRINT",
        "stop" => "STOP_PRINT",
        _ => return,
    };
    store.queue_connect_command(
        link,
        machine,
        &command.replace('_', " ").to_lowercase(),
        &json!({"command": command}),
        false,
    );
}

// ---- routes ---------------------------------------------------------------------------

pub fn routes() -> Router<Store> {
    Router::new()
        .route("/api/machines/{id}/usb", get(look))
        .route("/machines/{id}/usb/preview", get(preview))
        .route("/machines/{id}/usb/print", post(print))
        .route("/machines/{id}/usb/delete", post(delete))
        .route("/machines/{id}/usb/folder", post(new_folder))
        .route("/machines/{id}/usb/send", post(send))
        .route(
            "/machines/{id}/usb/upload",
            post(upload).layer(axum::extract::DefaultBodyLimit::disable()),
        )
        .route("/machines/{id}/usb/replace", post(replace))
}

#[derive(Deserialize)]
struct PathQuery {
    path: Option<String>,
}

/// A Prusa printer of the space on its built-in Connect, or the answer to give.
async fn connect_printer(
    store: &Store,
    access: &Access,
    machine: &str,
) -> Result<crate::store::Machine, Box<Response>> {
    match store.machine(access.space, machine).await {
        Ok(Some(m)) if m.link == "prusa-connect" => Ok(m),
        Ok(Some(_)) => Err(Box::new(
            (
                StatusCode::CONFLICT,
                "only a Prusa on its built-in Connect shows its USB stick here",
            )
                .into_response(),
        )),
        Ok(None) => Err(Box::new(
            (StatusCode::NOT_FOUND, "no such machine").into_response(),
        )),
        Err(error) => Err(Box::new(failed(error))),
    }
}

/// What the printer last said of a path (a folder's children, a file's details), asking it
/// again when that is old; `asking` while an answer is on its way.
async fn look(
    access: Access,
    State(store): State<Store>,
    Path(machine): Path<String>,
    Query(query): Query<PathQuery>,
) -> Response {
    let found = match store.machine(access.space, &machine).await {
        Ok(found) => found,
        Err(error) => return failed(error),
    };
    let storages = found.as_ref().map(storages_of).unwrap_or_default();
    let root = found.as_ref().map_or_else(
        || Root {
            path: "/usb".to_owned(),
            read_only: false,
        },
        |m| root_of_path(m, query.path.as_deref()),
    );
    let Root {
        path: root,
        read_only,
    } = match read_only_by_listing(&store, access.space, &machine, root).await {
        Ok(root) => root,
        Err(error) => return failed(error),
    };
    let root = root.as_str();
    let Some(path) = storage_path(query.path.as_deref().unwrap_or(root), root) else {
        return (
            StatusCode::BAD_REQUEST,
            format!("a path on the printer, under {root}"),
        )
            .into_response();
    };
    let printer = match connect_printer(&store, &access, &machine).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    // A Buddy printer says in its INFO whether a stick is in: `storages` with `/usb` or empty
    // (`render.cpp:399-413`; sent again when the stick comes or goes, `connect/printer.cpp:255`,
    // `planner.cpp:423-427`). No stick: said so, and nothing is asked (ours, the owner's UI,
    // 2026-11-24: "ja, toon geen USB-stick op de Files-tab").
    if !crate::prusa_connect::sdk_storage(&printer)
        && printer
            .details
            .as_ref()
            .is_some_and(|d| !d.storages.iter().any(|s| s.path == "/usb"))
    {
        return Json(
            json!({"path": path, "data": null, "no_stick": true, "online": printer.online}),
        )
        .into_response();
    }
    let (entry, asked) = match store.printer_file(access.space, &machine, &path).await {
        Ok(found) => found,
        Err(error) => return failed(error),
    };
    let folder = entry
        .as_ref()
        .is_none_or(|(d, _)| d["children"].is_array() || d["type"] == "FOLDER");
    let fresh = if folder || path == root {
        entry
            .as_ref()
            .is_some_and(|(_, at)| now() - at < FOLDER_FRESH_SECONDS)
    } else {
        still_good(&entry, None)
    };
    let waiting = asked.is_some_and(|a| now() - a < ASK_EVERY_SECONDS);
    let mut asking = waiting && !fresh;
    if !fresh && !waiting && printer.online {
        let command = json!({"command": "SEND_FILE_INFO", "kwargs": {"path": path}});
        let queued = store.lock().unwrap().queue_connect_command(
            Some(printer.link.as_str()),
            &machine,
            &format!("Read {path}"),
            &command,
            true,
        );
        if queued.is_some() {
            let _ = store
                .asked_printer_file(access.space, &machine, &path)
                .await;
            asking = true;
        }
    }
    let Some((data, at)) = entry else {
        return Json(json!({"path": path, "data": null, "at": null, "asking": asking, "online": printer.online, "storages": storages, "read_only": read_only})).into_response();
    };
    // A folder: its children, each with what is known of it (its picture and details, read
    // ahead by the printer one by one), and how many are still to come.
    if let Some(children) = data["children"].as_array() {
        let mut pending = 0;
        // Children with a delete on its way: shown as such until the printer says it is done.
        let deleting: Vec<String> = store
            .lock()
            .unwrap()
            .open_path_commands(&machine)
            .into_iter()
            .filter(|(_, c)| c.starts_with("DELETE_"))
            .map(|(p, _)| p)
            .collect();
        // A file the hub's download still writes: arriving. One listed read-only after its
        // download finished is staged: Prusa Connect's warning (`xbuddy/landing.go:60-72`,
        // @2e8c62b).
        let arriving: Vec<String> = store
            .transfers_in(access.space, &machine, "sent")
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|t| t.path)
            .collect();
        let mut listed: Vec<Value> = Vec::with_capacity(children.len());
        for c in children {
            let mut c = c.clone();
            let child = format!("{path}/{}", c["name"].as_str().unwrap_or(""));
            if deleting.contains(&child) {
                c["deleting"] = json!(true);
            }
            if c["read_only"] == true && !read_only && !arriving.contains(&child) {
                c["staged"] = json!(STAGED_WARNING);
            }
            if c["type"] == "PRINT_FILE" {
                let known = store
                    .printer_file(access.space, &machine, &child)
                    .await
                    .ok()
                    .map(|(e, _)| e)
                    .unwrap_or(None);
                match &known {
                    Some((d, at)) if still_good(&known, c["size"].as_u64()) => {
                        c["details"] = summary(d, *at);
                    }
                    _ => pending += 1,
                }
            }
            listed.push(c);
        }
        return Json(json!({
            "path": path,
            "data": { "type": "FOLDER", "children": listed, "file_count": data["file_count"] },
            "pending": pending,
            "at": at,
            "asking": asking,
            "online": printer.online,
            "storages": storages,
            "read_only": read_only,
        }))
        .into_response();
    }
    Json(json!({
        "path": path,
        "data": summary(&data, at),
        "at": at,
        "asking": asking,
        "online": printer.online,
    }))
    .into_response()
}

async fn preview(
    access: Access,
    State(store): State<Store>,
    Path(machine): Path<String>,
    Query(query): Query<PathQuery>,
) -> Response {
    let root = match storage_root(&store, access.space, &machine, query.path.as_deref()).await {
        Ok(root) => root.path,
        Err(error) => return failed(error),
    };
    let Some(path) = query.path.as_deref().and_then(|p| storage_path(p, &root)) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    if let Err(r) = connect_printer(&store, &access, &machine).await {
        return *r;
    }
    let png = store
        .printer_file(access.space, &machine, &path)
        .await
        .ok()
        .and_then(|(entry, _)| entry)
        .and_then(|(data, _)| data["preview"].as_str().map(str::to_owned))
        .and_then(|b64| {
            base64::engine::general_purpose::STANDARD
                .decode(b64.trim())
                .ok()
        })
        .filter(|png| png.starts_with(b"\x89PNG"));
    match png {
        Some(png) => (
            [
                (header::CONTENT_TYPE, "image/png"),
                (header::CACHE_CONTROL, "max-age=60"),
            ],
            png,
        )
            .into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

#[derive(Deserialize)]
struct PathForm {
    path: String,
    /// For delete: a folder (and what is in it).
    folder: Option<String>,
    /// For a new folder: its name, in `path`.
    name: Option<String>,
}

/// Sends one of Connect's commands about a path, for someone.
async fn path_command(
    store: &Store,
    access: &Access,
    machine: &str,
    command: &str,
    label: String,
    path: &str,
) -> Response {
    let printer = match connect_printer(store, access, machine).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    if !printer.online {
        return (StatusCode::CONFLICT, "the printer is offline").into_response();
    }
    let body = json!({"command": command, "kwargs": {"path": path}});
    let queued = store.lock().unwrap().queue_connect_command(
        Some(printer.link.as_str()),
        machine,
        &label,
        &body,
        false,
    );
    match queued {
        Some(_) => {
            let _ = store.forget_printer_path(access.space, machine, path).await;
            StatusCode::NO_CONTENT.into_response()
        }
        None => (StatusCode::CONFLICT, "the printer takes no commands").into_response(),
    }
}

async fn print(
    access: Access,
    State(store): State<Store>,
    Path(machine): Path<String>,
    Form(form): Form<PathForm>,
) -> Response {
    let root = match storage_root(&store, access.space, &machine, Some(&form.path)).await {
        Ok(root) => root.path,
        Err(error) => return failed(error),
    };
    let Some(path) = storage_path(&form.path, &root).filter(|p| *p != root) else {
        return (StatusCode::BAD_REQUEST, "a file on the stick").into_response();
    };
    if let Err(refused) = crate::access::times::check_times(
        &store,
        &access,
        crate::access::times::Right::Machine(&machine, crate::access::Level::Use),
    )
    .await
    {
        return refused;
    }
    {
        let ppe_checks = store.ppe_rule(access.space, &machine).await;
        let active = match store.active_job(access.space, &machine).await {
            Ok(active) => active,
            Err(error) => return failed(error),
        };
        let found = store.machine(access.space, &machine).await;
        let s = store.lock().unwrap();
        if let Err(refused) = crate::safety::check_ppe(&s, &ppe_checks, &access, &machine) {
            return *refused;
        }
        if let Ok(Some(m)) = found {
            let state = m.telemetry.as_ref().map(|t| t.state);
            if active.is_some() || matches!(state, Some(maker_connect_protocol::MachineState::Busy))
            {
                return (StatusCode::CONFLICT, "it is busy: one print at a time").into_response();
            }
        }
    }
    let name = path.rsplit('/').next().unwrap_or("").to_owned();
    let response = path_command(
        &store,
        &access,
        &machine,
        "START_PRINT",
        format!("Print {name} from the stick"),
        &path,
    )
    .await;
    if response.status().is_success() {
        // Who started it, for as long as it runs (Now's "Ends next").
        let _ = store
            .set_usb_print_by(access.space, &machine, &access.actor)
            .await;
    }
    response
}

async fn delete(
    access: Access,
    State(store): State<Store>,
    Path(machine): Path<String>,
    Form(form): Form<PathForm>,
) -> Response {
    let root = match storage_root(&store, access.space, &machine, Some(&form.path)).await {
        Ok(root) => root,
        Err(error) => return failed(error),
    };
    if let Some(refused) = refused_read_only(&root) {
        return refused;
    }
    let Some(path) = storage_path(&form.path, &root.path).filter(|p| *p != root.path) else {
        return (StatusCode::BAD_REQUEST, "a file or folder on the stick").into_response();
    };
    let folder = form.folder.is_some();
    let name = path.rsplit('/').next().unwrap_or("").to_owned();
    // A file still arriving is refused by the printer ("File is being transferred"):
    // said here, before it is asked. Buddy lists such a file as read_only.
    if !folder
        && let Ok(Some(child)) = store.listed_child(access.space, &machine, &path).await
        && child["read_only"].as_bool() == Some(true)
    {
        return (
            StatusCode::CONFLICT,
            "it is still arriving on the stick: delete it once it is there",
        )
            .into_response();
    }
    if store
        .lock()
        .unwrap()
        .open_path_commands(&machine)
        .iter()
        .any(|(p, c)| p == &path && c.starts_with("DELETE_"))
    {
        return (StatusCode::CONFLICT, "it is being deleted already").into_response();
    }
    let (command, label) = if folder {
        ("DELETE_FOLDER", format!("Delete the folder {name}"))
    } else {
        ("DELETE_FILE", format!("Delete {name}"))
    };
    path_command(&store, &access, &machine, command, label, &path).await
}

async fn new_folder(
    access: Access,
    State(store): State<Store>,
    Path(machine): Path<String>,
    Form(form): Form<PathForm>,
) -> Response {
    let name = form.name.as_deref().unwrap_or("").trim().to_owned();
    let plain = !name.is_empty()
        && name.len() <= 60
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || " -_".contains(c));
    let root = match storage_root(&store, access.space, &machine, Some(&form.path)).await {
        Ok(root) => root,
        Err(error) => return failed(error),
    };
    if let Some(refused) = refused_read_only(&root) {
        return refused;
    }
    let Some(folder) = storage_path(&form.path, &root.path) else {
        return (StatusCode::BAD_REQUEST, "a folder on the stick").into_response();
    };
    if !plain {
        return (
            StatusCode::BAD_REQUEST,
            "a folder name of letters, digits, spaces, - and _",
        )
            .into_response();
    }
    let path = format!("{folder}/{name}");
    path_command(
        &store,
        &access,
        &machine,
        "CREATE_FOLDER",
        format!("New folder {name}"),
        &path,
    )
    .await
}

#[derive(Deserialize)]
struct SendForm {
    /// A file of the space (its id).
    file: String,
    /// The folder on the stick.
    folder: Option<String>,
}

/// A file of the space onto the printer's stick (not printed: that is Print on the Files page).
async fn send(
    access: Access,
    State(store): State<Store>,
    Path(machine): Path<String>,
    Form(form): Form<SendForm>,
) -> Response {
    send_file(
        &access,
        &store,
        &machine,
        &form.file,
        form.folder.as_deref(),
    )
    .await
    .0
}

#[derive(Deserialize)]
struct UploadQuery {
    /// The file's name on this computer.
    name: String,
    /// The folder on the stick.
    folder: Option<String>,
}

/// From this computer (D-J #225, the wiki's "From this computer…"), as Prusa Connect Local sends
/// one (`sends.svelte.ts`, `#uploadTemporary` then `transfers.send`): the browser's file kept as a
/// temporary copy, never one of the space's Files (`incoming.go`), then sent as *Send here* sends
/// one. The copy goes once it is sent or stopped, at once when the printer has it already
/// (`sendSettled`); else the sweep takes it after an hour ([`Store::sweep_incoming`]).
async fn upload(
    access: Access,
    State(store): State<Store>,
    Path(machine): Path<String>,
    Query(query): Query<UploadQuery>,
    body: axum::body::Body,
) -> Response {
    // What would refuse it, before its bytes come.
    let printer = match connect_printer(&store, &access, &machine).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    if !printer.online {
        return (StatusCode::CONFLICT, "the printer is offline").into_response();
    }
    if !query.name.to_ascii_lowercase().ends_with("code") {
        return (
            StatusCode::BAD_REQUEST,
            "only G-code (.gcode, .bgcode) goes on the stick",
        )
            .into_response();
    }
    let (id, name, size) =
        match crate::files::keep(&store, access.space, &query.name, body, true).await {
            Ok(kept) => kept,
            Err(response) => return *response,
        };
    println!("temporary copy kept: {name} ({size} bytes), for {machine}");
    let (response, already) =
        send_file(&access, &store, &machine, &id, query.folder.as_deref()).await;
    if already && let Err(error) = store.forget_incoming(access.space, &id).await {
        eprintln!("temporary copy {id} not removed: {error}");
    }
    response
}

/// A file of the space, or a temporary copy, onto the printer's storage, and whether it was there
/// already.
async fn send_file(
    access: &Access,
    store: &Store,
    machine: &str,
    file_id: &str,
    folder: Option<&str>,
) -> (Response, bool) {
    let mut already = false;
    let machine = machine.to_owned();
    let form = SendForm {
        file: file_id.to_owned(),
        folder: folder.map(str::to_owned),
    };
    let answer = async {
        let printer = match connect_printer(store, access, &machine).await {
            Ok(p) => p,
            Err(r) => return *r,
        };
        if !printer.online {
            return (StatusCode::CONFLICT, "the printer is offline").into_response();
        }
        let root = match storage_root(store, access.space, &machine, form.folder.as_deref()).await {
            Ok(root) => root,
            Err(error) => return failed(error),
        };
        if let Some(refused) = refused_read_only(&root) {
            return refused;
        }
        let root = root.path.as_str();
        let Some(folder) = storage_path(form.folder.as_deref().unwrap_or(root), root) else {
            return (StatusCode::BAD_REQUEST, "a folder on the stick").into_response();
        };
        let file = match store.file(access.space, &form.file).await {
            Ok(Some(f)) => f,
            Ok(None) => return (StatusCode::NOT_FOUND, "no such file").into_response(),
            Err(error) => return failed(error),
        };
        if !file.name.to_ascii_lowercase().ends_with("code") {
            return (
                StatusCode::BAD_REQUEST,
                "only G-code (.gcode, .bgcode) goes on the stick",
            )
                .into_response();
        }
        // There already (sent by us, the same file): no second copy. Unless the printer's
        // listing of the folder no longer has it (deleted since, on the printer, by hand or by
        // us: the printer names it by its short name then, so the transfer is not matched).
        let marlin = crate::prusa_connect::sdk_storage(&printer);
        // The agent's storage as before; a Buddy printer's stick is looked at first (`place`, B5).
        let own = if marlin {
            match still_on_stick(store, access.space, &machine, &file.id, file.size).await {
                Ok(Some(path))
                    if path.rsplit_once('/').map(|(f, _)| f) == Some(folder.as_str()) =>
                {
                    already = true;
                    return Json(json!({ "path": path, "already": true })).into_response();
                }
                Ok(_) => None,
                Err(error) => return failed(error),
            }
        } else {
            match store
                .on_stick(access.space, &machine, &file.id, file.size)
                .await
            {
                Ok(own) => own
                    .map(|(path, _)| path)
                    .filter(|path| path.rsplit_once('/').map(|(f, _)| f) == Some(folder.as_str())),
                Err(error) => return failed(error),
            }
        };
        // A Buddy printer: under the file's name (made plain, `stick_name`), the stick looked at
        // first (B5); the agent's storage as before.
        let taken = if marlin {
            names_in(store, access.space, &machine, &folder).await
        } else {
            Vec::new()
        };
        let name = if marlin {
            agent_name(&file.name)
        } else {
            file.name.clone()
        };
        let path = own.unwrap_or_else(|| format!("{folder}/{}", stick_name(&name, &taken)));
        let transfer = match store
            .create_transfer(access.space, &machine, &file.id, file.size, &path, None)
            .await
        {
            Ok(t) => t,
            Err(error) => return failed(error),
        };
        let placed = if marlin {
            match store.start_transfer(&transfer, &file.name).await {
                Ok(Some(_)) => Ok(Placed::Sent),
                Ok(None) => Ok(Placed::NotSent),
                Err(error) => Err(error),
            }
        } else {
            store.place(&transfer, &file.name).await
        };
        match placed {
            Ok(Placed::Sent) => Json(json!({ "path": path })).into_response(),
            Ok(Placed::Looking) => Json(json!({ "path": path, "looking": true })).into_response(),
            Ok(Placed::Taken) => {
                Json(json!({ "path": path, "taken": transfer.iv })).into_response()
            }
            Ok(Placed::Replacing) => {
                Json(json!({ "path": path, "replacing": true })).into_response()
            }
            Ok(Placed::NotSent) => {
                (StatusCode::CONFLICT, "the printer takes no commands").into_response()
            }
            Ok(Placed::Over) => (StatusCode::CONFLICT, "its job is over").into_response(),
            Ok(Placed::Already) => {
                already = true;
                Json(json!({ "path": path, "already": true })).into_response()
            }
            Err(error) => failed(error),
        }
    }
    .await;
    (answer, already)
}

#[derive(Deserialize)]
struct ReplaceForm {
    transfer: String,
}

/// The user replaces the file by that name (owner, 2026-11-24, B5): it is deleted first
/// (`DELETE_FILE`, which Buddy answers with FILE_CHANGED on success, `planner.cpp:894-897`, or
/// REJECTED, `:898-899`), then the download goes ([`on_event`]).
async fn replace(
    access: Access,
    State(store): State<Store>,
    Path(machine): Path<String>,
    Form(form): Form<ReplaceForm>,
) -> Response {
    let printer = match connect_printer(&store, &access, &machine).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let transfer = match store.transfers_in(access.space, &machine, "taken").await {
        Ok(ts) => ts.into_iter().find(|t| t.iv == form.transfer),
        Err(error) => return failed(error),
    };
    let Some(transfer) = transfer else {
        return (StatusCode::NOT_FOUND, "nothing waits to be replaced").into_response();
    };
    match store.job_is_over(&transfer).await {
        Ok(true) => return (StatusCode::CONFLICT, "its job is over").into_response(),
        Ok(false) => {}
        Err(error) => return failed(error),
    }
    let name = transfer.path.rsplit('/').next().unwrap_or("").to_owned();
    let command = json!({"command": "DELETE_FILE", "kwargs": {"path": transfer.path}});
    let queued = store.lock().unwrap().queue_connect_command(
        Some(printer.link.as_str()),
        &machine,
        &format!("Delete {name}, to replace it"),
        &command,
        false,
    );
    let Some(id) = queued else {
        return (StatusCode::CONFLICT, "the printer takes no commands").into_response();
    };
    match store
        .set_transfer(access.space, &transfer.iv, "deleting", Some(id), None)
        .await
    {
        Ok(()) => {
            store.changed();
            Json(json!({ "path": transfer.path })).into_response()
        }
        Err(error) => failed(error),
    }
}

#[cfg(test)]
mod tests {

    /// A printer on PrusaLink: its first storage is its own folder as its INFO named it, then its
    /// SD card; a Buddy printer's stays `/usb`.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn prusalinks_storages_are_its_own(pool: sqlx::PgPool) {
        let store = crate::store::Store::for_test(&pool).await;
        let storage = |path: &str, read_only| crate::store::Storage {
            kind: String::new(),
            path: path.into(),
            free_bytes: None,
            read_only,
        };
        for (printer_type, first) in [("1.3.1", "/PrusaLink gcodes"), ("2.1.0", "/usb")] {
            let (space, id, _) = store
                .add_test_machine("prusa/mk3s", Some("prusa-connect"))
                .await;
            let details = crate::store::Details {
                printer_type: Some(printer_type.into()),
                storages: vec![
                    storage("/PrusaLink gcodes", false),
                    storage("/SD Card", true),
                ],
                ..Default::default()
            };
            store
                .set_details(&store.token_of(&id).await, &details)
                .await
                .unwrap();
            let machine = store.machine(space, &id).await.unwrap().unwrap();
            assert_eq!(storages_of(&machine)[0].path, first, "{printer_type}");
        }
    }
    /// Prusa Connect's `TestARefusalForAHeldFileSaysWhatToClose` (`files_internal_test.go:339-356`).
    #[test]
    fn a_refusal_for_a_held_file_says_what_to_close() {
        let held = super::held_explained("File is being transferred");
        assert!(
            !held.contains("transferred")
                && held.contains("kept its file")
                && held.contains("print preview")
        );
        for reason in ["File is busy", "File not found", ""] {
            assert_eq!(super::held_explained(reason), reason);
        }
    }

    use super::*;

    #[test]
    fn paths_stay_on_the_stick() {
        assert_eq!(storage_path("/usb/", "/usb").as_deref(), Some("/usb"));
        assert_eq!(
            storage_path("/usb/PARTS/A.GCO", "/usb").as_deref(),
            Some("/usb/PARTS/A.GCO")
        );
        for bad in [
            "/",
            "/etc/passwd",
            "/usb/../x",
            "usb/a",
            "/usbx",
            "/usb/a\\b",
            "/usb/\"x",
        ] {
            assert!(storage_path(bad, "/usb").is_none(), "{bad}");
        }
        assert_eq!(parent("/usb/a/b.gcode"), "/usb/a");
        assert_eq!(parent("/usb/b.gcode"), "/usb");
    }

    #[test]
    fn names_on_the_stick_are_plain_and_free() {
        assert_eq!(
            stick_name("Benchy 0.2mm PLA.gcode", &[]),
            "Benchy_0_2mm_PLA.gcode"
        );
        let taken = vec!["cube.bgcode".to_owned(), "CUBE-2.BGCODE".to_owned()];
        assert_eq!(stick_name("cube.bgcode", &taken), "cube-3.bgcode");
        // A `.bgcode` in the agent's storage: converted, named as libbgcode's command names it.
        assert_eq!(agent_name("Cube 0.2mm.bgcode"), "Cube 0.2mm.gcode");
        assert_eq!(agent_name("cube.BGCODE"), "cube.gcode");
        assert_eq!(agent_name("cube.gcode"), "cube.gcode");
        assert_eq!(stick_name("ü.gcode", &[]), "file.gcode");
    }

    #[test]
    fn a_command_is_logged_on_one_line() {
        assert_eq!(for_the_log("G28\nG1 X10"), "G28 | G1 X10");
    }
}

#[cfg(test)]
mod flow {
    use super::*;
    use crate::store::{Legacy, now};
    use axum::body::Body;
    use axum::http::{HeaderMap, Request};
    use http_body_util::BodyExt;

    use tower::ServiceExt;

    async fn call(app: &Router, request: Request<Body>) -> (StatusCode, HeaderMap, Vec<u8>) {
        let response = app.clone().oneshot(request).await.unwrap();
        let (status, headers) = (response.status(), response.headers().clone());
        let body = response
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec();
        (status, headers, body)
    }

    /// The printer's next command past the hub's reading of its stick (owner, 2026-11-24, B5:
    /// the folder looked at first; `prefetch` reads a listed file ahead): each SEND_FILE_INFO is
    /// answered as Buddy answers it (FILE_INFO, `render.cpp:642-674`), the root as `listing`.
    async fn past_the_look(
        app: &Router,
        token: &str,
        state: &str,
        listing: &Value,
    ) -> (StatusCode, HeaderMap, Vec<u8>) {
        let send = |path: &str, body: String| {
            Request::post(path.to_owned())
                .header("Token", token)
                .body(Body::from(body))
                .unwrap()
        };
        for _ in 0..10 {
            let answer = call(
                app,
                send("/p/telemetry", format!(r#"{{"state":"{state}"}}"#)),
            )
            .await;
            let Ok(command) = serde_json::from_slice::<Value>(&answer.2) else {
                return answer;
            };
            if command["command"] != "SEND_FILE_INFO" {
                return answer;
            }
            let id: u64 = answer.1["command-id"].to_str().unwrap().parse().unwrap();
            let path = command["kwargs"]["path"].as_str().unwrap_or("").to_owned();
            let data = if path == "/usb" {
                listing.clone()
            } else {
                json!({"path": path, "type": "PRINT_FILE", "read_only": false, "size": 1})
            };
            let event =
                json!({"event": "FILE_INFO", "command_id": id, "state": state, "data": data});
            call(app, send("/p/events", event.to_string())).await;
        }
        panic!("only reads of the stick came");
    }

    /// Deleting on a MINI's stick as Buddy answers it (8.0.2: "File is being transferred",
    /// `marlin_printer.cpp:622`): not while a file is still
    /// arriving, shown as being deleted until FILE_CHANGED (which settles the command, as
    /// Buddy sends no FINISHED for it), then gone from the listing; a folder is read once
    /// however often the page asks meanwhile.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn deleting_on_the_stick(pool: sqlx::PgPool) {
        let store = crate::store::Store::for_test(&pool).await;
        let app = crate::auth::signed_in_app(store.clone()).await;
        let (space, mini, token) = store
            .add_test_machine("prusa/mini", Some("prusa-connect"))
            .await;
        crate::auth::tester_may_operate(&store, &mini).await;
        let report = || {
            Request::post("/p/telemetry")
                .header("Token", &token)
                .body(Body::from(r#"{"state":"IDLE"}"#))
                .unwrap()
        };
        let event = |body: Value| {
            Request::post("/p/events")
                .header("Token", &token)
                .body(Body::from(body.to_string()))
                .unwrap()
        };
        let look = |app: Router| {
            let mini = mini.clone();
            async move {
                let (_, _, body) = call(
                    &app,
                    Request::get(format!("/api/machines/{mini}/usb?path=/usb"))
                        .body(Body::empty())
                        .unwrap(),
                )
                .await;
                serde_json::from_slice::<Value>(&body).unwrap()
            }
        };
        let delete = |path: &str| {
            Request::post(format!("/machines/{mini}/usb/delete"))
                .header("content-type", "application/x-www-form-urlencoded")
                .header("x-requested-with", "fetch")
                .body(Body::from(format!("path={path}")))
                .unwrap()
        };
        let reads = |s: &Legacy| {
            s.open_path_commands(&mini)
                .iter()
                .filter(|(p, c)| p == "/usb" && c == "SEND_FILE_INFO")
                .count()
        };
        call(&app, report()).await;

        // Asked for the folder twice before it answers: one read queued.
        look(app.clone()).await;
        sqlx::query("UPDATE printer_files SET asked_at = at_unix(0)")
            .execute(&pool)
            .await
            .unwrap();
        look(app.clone()).await;
        assert_eq!(reads(&store.lock().unwrap()), 1, "read once");
        let (_, headers, _) = call(&app, report()).await;
        let read: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
        call(&app, event(json!({"event": "FILE_INFO", "command_id": read, "state": "IDLE", "data": {
            "path": "/usb", "type": "FOLDER", "file_count": 2, "children": [
                {"name": "BENCHY~1.BGC", "display_name": "Benchy.bgcode", "size": 812345, "m_timestamp": 0, "read_only": false, "type": "PRINT_FILE"},
                {"name": "BOX~1.BGC", "display_name": "Box.bgcode", "size": 1000, "m_timestamp": 0, "read_only": true, "type": "PRINT_FILE"}
            ]}})))
        .await;

        // Still arriving: refused here, before the printer is asked.
        let (status, _, body) = call(&app, delete("/usb/BOX~1.BGC")).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert!(String::from_utf8_lossy(&body).contains("still arriving"));

        // Deleted: shown as being deleted, and not asked twice.
        assert_eq!(
            call(&app, delete("/usb/BENCHY~1.BGC")).await.0,
            StatusCode::NO_CONTENT
        );
        let listed = look(app.clone()).await;
        assert_eq!(listed["data"]["children"][0]["deleting"], true);
        assert_eq!(
            call(&app, delete("/usb/BENCHY~1.BGC")).await.0,
            StatusCode::CONFLICT
        );
        let (_, headers, body) = call(&app, report()).await;
        assert_eq!(
            serde_json::from_slice::<Value>(&body).unwrap(),
            json!({"command": "DELETE_FILE", "kwargs": {"path": "/usb/BENCHY~1.BGC"}})
        );
        let id: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();

        // Buddy answers with FILE_CHANGED only: the command is done and the file is gone.
        call(
            &app,
            event(
                json!({"event": "FILE_CHANGED", "command_id": id, "state": "IDLE",
            "data": {"free_space": 1, "old_path": "/usb/BENCHY~1.BGC", "file": {}}}),
            ),
        )
        .await;
        {
            let m = store.machine(space, &mini).await.unwrap().unwrap();
            let done = m.commands.iter().find(|c| c.id == id as u32).unwrap();
            assert_eq!(done.state, crate::store::CommandState::Finished);
        }
        let listed = look(app.clone()).await;
        let names: Vec<&str> = listed["data"]["children"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|c| c["name"].as_str())
            .collect();
        assert_eq!(names, vec!["BOX~1.BGC"]);
        // And the next command goes at once, not two minutes later.
        let (status, headers, _) = call(&app, report()).await;
        assert_eq!(status, StatusCode::OK, "the folder read follows");
        let read: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
        call(
            &app,
            event(
                json!({"event": "FILE_INFO", "command_id": read, "state": "IDLE", "data": {
            "path": "/usb", "type": "FOLDER", "file_count": 0, "children": []}}),
            ),
        )
        .await;

        // A command the printer is still carrying out (its id in the telemetry) is taken on,
        // not given up on, and nothing else is sent meanwhile.
        let link = store.link_of(space, &mini).await.unwrap();
        let busy = store
            .lock()
            .unwrap()
            .queue_connect_command(
                link.as_deref(),
                &mini,
                "Home",
                &json!({"command": "SEND_INFO"}),
                false,
            )
            .unwrap();
        let (_, headers, _) = call(&app, report()).await;
        assert_eq!(headers["command-id"].to_str().unwrap(), busy.to_string());
        let running = Request::post("/p/telemetry")
            .header("Token", &token)
            .body(Body::from(format!(
                r#"{{"state":"BUSY","command_id":{busy}}}"#
            )))
            .unwrap();
        assert_eq!(call(&app, running).await.0, StatusCode::NO_CONTENT);
        let m = store.machine(space, &mini).await.unwrap().unwrap();
        let c = m.commands.iter().find(|c| c.id == busy).unwrap();
        assert_eq!(c.state, crate::store::CommandState::Accepted);
    }

    /// A cutter on the agent (part 13): it registers as `silhouette.cutter`, a cutting plotter; a cut
    /// job (`.json`) goes to the agent's `cuts` storage as a Marlin's file does, then `START_PRINT`,
    /// and `FINISHED` ends the job done. A `.json` that is no cut job is not kept.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_cutter_on_the_agent_cuts_from_its_storage(pool: sqlx::PgPool) {
        let store = crate::store::Store::for_test(&pool).await;
        let app = crate::auth::signed_in_app(store.clone()).await;
        let (_, headers, _) = call(
            &app,
            Request::post("/p/register")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"sn":"MC00112233445566CC","fingerprint":"fp","printer_type":"silhouette.cutter","firmware":"0.3.0"}"#,
                ))
                .unwrap(),
        )
        .await;
        let code = headers["code"].to_str().unwrap().to_owned();
        let space = store.default_space().await.unwrap().0;
        assert!(store.pair(space, &code).await.unwrap().is_some());
        let (_, headers, _) = call(
            &app,
            Request::get("/p/register")
                .header("Code", &code)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        let token = headers["token"].to_str().unwrap().to_owned();
        let cutter = store.machines(space).await.unwrap()[0].clone();
        assert_eq!(
            (cutter.name.as_str(), cutter.kind),
            (
                "Silhouette cutter 66CC",
                maker_connect_protocol::MachineKind::Cutter
            )
        );
        let id = cutter.id.clone();
        crate::auth::tester_may_operate(&store, &id).await;
        let report = |state: &str| {
            Request::post("/p/telemetry")
                .header("Token", &token)
                .body(Body::from(format!(r#"{{"state":"{state}"}}"#)))
                .unwrap()
        };
        let event = |body: Value| {
            Request::post("/p/events")
                .header("Token", &token)
                .body(Body::from(body.to_string()))
                .unwrap()
        };
        call(&app, report("IDLE")).await;
        // Its INFO names the type (`type`, as the SDK's `get_info`), and the model (part 13).
        call(&app, event(json!({"event": "INFO", "state": "IDLE", "data": {"type": "silhouette.cutter", "sn": "MC00112233445566CC", "firmware": "0.3.0", "firmware_info": {"MODEL": "Silhouette_Portrait4"}}}))).await;
        assert!(crate::prusa_connect::cutter_agent(
            &store.machine(space, &id).await.unwrap().unwrap()
        ));

        let (status, _, _) = call(
            &app,
            Request::post("/api/files?name=other.json")
                .body(Body::from(r#"{"a": 1}"#))
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        // As our Inkscape extension sends it (`crates/silhouette/inkscape`, `send_to_hub`): an API
        // token of the space, the job into Files, then onto the cutter.
        let tester = crate::auth::TESTER.with(|t| t.get());
        let api = store
            .create_token(space, tester, "Inkscape", crate::access::Role::Member)
            .await
            .unwrap();
        let bearer = format!("Bearer {api}");
        let by_token = crate::app(store.clone());
        let job_file = br#"{"setup": {"media": 300}, "plot": {"pathlist": []}}"#.to_vec();
        let (status, _, body) = call(
            &by_token,
            Request::post("/api/files?name=Sticker.json")
                .header("authorization", &bearer)
                .header("content-type", "application/json")
                .body(Body::from(job_file.clone()))
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        let file = serde_json::from_slice::<Value>(&body).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let (status, _, body) = call(
            &by_token,
            Request::post(format!("/files/{file}/print"))
                .header("authorization", &bearer)
                .header("content-type", "application/x-www-form-urlencoded")
                .header("x-requested-with", "inkscape")
                .body(Body::from(format!("machine={id}")))
                .unwrap(),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::NO_CONTENT,
            "{}",
            String::from_utf8_lossy(&body)
        );
        let (_, headers, body) = call(&app, report("IDLE")).await;
        assert_eq!(
            serde_json::from_slice::<Value>(&body).unwrap(),
            json!({"command": "START_CONNECT_DOWNLOAD", "kwargs": {
                "path": "/cuts/Sticker.json", "team_id": space, "hash": file, "printing": false,
            }})
        );
        let download_id: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
        let (status, _, bytes) = call(
            &app,
            Request::get(format!("/p/teams/{space}/files/{file}/raw"))
                .header("Token", &token)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!((status, bytes), (StatusCode::OK, job_file));
        call(&app, event(json!({"event": "TRANSFER_FINISHED", "state": "IDLE", "data": {"start_cmd_id": download_id}}))).await;
        let (_, headers, body) = call(&app, report("IDLE")).await;
        assert_eq!(
            serde_json::from_slice::<Value>(&body).unwrap(),
            json!({"command": "START_PRINT", "kwargs": {"path": "/cuts/Sticker.json"}})
        );
        let cut_id: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
        call(
            &app,
            event(json!({"event": "FINISHED", "state": "PRINTING", "command_id": cut_id})),
        )
        .await;
        let job = || async { store.machine(space, &id).await.unwrap().unwrap().job };
        let job_id = job().await.unwrap().id;
        call(&app, report("PRINTING")).await;
        call(&app, report("FINISHED")).await;
        assert!(job().await.is_none(), "ended");
        assert_eq!(
            store.job(space, job_id).await.unwrap().unwrap().state,
            JobState::Finished
        );
    }

    /// A Marlin printer on the agent (`docs/design/prusa-sdk-extension.md`, part 9): it registers
    /// as `marlin.fdm`, is named a Marlin printer with no profile, and a job's file goes to the
    /// agent's `gcodes` storage by the SDK's `START_CONNECT_DOWNLOAD` (`printing` off), fetched
    /// with its token; then `START_PRINT`, and the job follows the printer's state.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_marlin_on_the_agent_prints_from_its_storage(pool: sqlx::PgPool) {
        let store = crate::store::Store::for_test(&pool).await;
        let app = crate::auth::signed_in_app(store.clone()).await;
        let (status, headers, _) = call(
            &app,
            Request::post("/p/register")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"sn":"MC00112233445566AA","fingerprint":"fp","printer_type":"marlin.fdm","firmware":"0.3.0"}"#,
                ))
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let code = headers["code"].to_str().unwrap().to_owned();
        let space = store.default_space().await.unwrap().0;
        assert!(store.pair(space, &code).await.unwrap().is_some());
        let (_, headers, _) = call(
            &app,
            Request::get("/p/register")
                .header("Code", &code)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        let token = headers["token"].to_str().unwrap().to_owned();
        let printer = store.machines(space).await.unwrap()[0].clone();
        assert_eq!(
            (
                printer.name.as_str(),
                printer.kind,
                printer.profile.as_deref()
            ),
            (
                "Marlin printer 66AA",
                maker_connect_protocol::MachineKind::Fdm,
                None
            )
        );
        assert!(printer.agent_version.starts_with("Maker Connect agent"));
        assert!(crate::prusa_connect::marlin_agent(&printer));
        let id = printer.id.clone();
        crate::auth::tester_may_operate(&store, &id).await;
        let report = |state: &str| {
            Request::post("/p/telemetry")
                .header("Token", &token)
                .body(Body::from(format!(r#"{{"state":"{state}"}}"#)))
                .unwrap()
        };
        let event = |body: Value| {
            Request::post("/p/events")
                .header("Token", &token)
                .body(Body::from(body.to_string()))
                .unwrap()
        };
        call(
            &app,
            Request::post("/p/telemetry")
                .header("Token", &token)
                .header("User-Agent-Version", "v0.3.0")
                .body(Body::from(r#"{"state":"IDLE"}"#))
                .unwrap(),
        )
        .await;
        // The version it sends is the agent's, not a Prusa firmware's.
        assert_eq!(
            store
                .machine(space, &id)
                .await
                .unwrap()
                .unwrap()
                .telemetry
                .and_then(|t| t.firmware)
                .as_deref(),
            Some("Maker Connect agent v0.3.0")
        );
        // Its INFO names the type as the SDK's `get_info` does (`type`): still a Marlin.
        call(&app, event(json!({"event": "INFO", "state": "IDLE", "data": {"type": "marlin.fdm", "sn": "MC00112233445566AA", "firmware": "0.3.0"}}))).await;
        assert!(crate::prusa_connect::marlin_agent(
            &store.machine(space, &id).await.unwrap().unwrap()
        ));

        let gcode = b"G28\nG1 X10 Y10\n".to_vec();
        let (status, _, body) = call(
            &app,
            Request::post("/api/files?name=Big%20part.gcode")
                .body(Body::from(gcode.clone()))
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        let file = serde_json::from_slice::<Value>(&body).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let (status, _, body) = call(
            &app,
            Request::post(format!("/files/{file}/print"))
                .header("content-type", "application/x-www-form-urlencoded")
                .header("x-requested-with", "fetch")
                .body(Body::from(format!("machine={id}")))
                .unwrap(),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::NO_CONTENT,
            "{}",
            String::from_utf8_lossy(&body)
        );
        let (_, headers, body) = call(&app, report("IDLE")).await;
        assert_eq!(
            serde_json::from_slice::<Value>(&body).unwrap(),
            json!({"command": "START_CONNECT_DOWNLOAD", "kwargs": {
                "path": "/gcodes/Big_part.gcode", "team_id": space, "hash": file, "printing": false,
            }})
        );
        let download_id: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
        // Fetched as the SDK fetches it, with the printer's token.
        let (status, _, bytes) = call(
            &app,
            Request::get(format!("/p/teams/{space}/files/{file}/raw"))
                .header("Token", &token)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!((status, bytes), (StatusCode::OK, gcode));

        call(&app, event(json!({"event": "TRANSFER_FINISHED", "state": "IDLE", "data": {"start_cmd_id": download_id}}))).await;
        let (_, headers, body) = call(&app, report("IDLE")).await;
        assert_eq!(
            serde_json::from_slice::<Value>(&body).unwrap(),
            json!({"command": "START_PRINT", "kwargs": {"path": "/gcodes/Big_part.gcode"}})
        );
        let print_id: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
        call(
            &app,
            event(json!({"event": "FINISHED", "state": "PRINTING", "command_id": print_id})),
        )
        .await;
        let job = || async { store.machine(space, &id).await.unwrap().unwrap().job };
        let job_id = job().await.unwrap().id;
        call(&app, report("PRINTING")).await;
        assert_eq!(job().await.unwrap().state, JobState::Printing);
        call(&app, report("FINISHED")).await;
        assert!(job().await.is_none(), "ended");
        assert_eq!(
            store.job(space, job_id).await.unwrap().unwrap().state,
            JobState::Finished
        );

        // Its page (docs/design/ui.md, "A Marlin printer on the agent"): through the agent,
        // its storage in Files, Mesh bed leveling in Controls.
        let (status, _, page) = call(
            &app,
            Request::get(format!("/machines/{id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        let page = String::from_utf8_lossy(&page);
        assert_eq!(status, StatusCode::OK);
        for shown in [
            "Maker Connect agent",
            r#"data-usb-root="/gcodes""#,
            "agent's storage",
            crate::devices::legacy_gcode::MESH_BED_LEVELING.0,
        ] {
            assert!(page.contains(shown), "{shown}");
        }
        for not in [
            "Built-in Prusa Connect",
            "Its own firmware",
            "data-usb-crumbs>USB stick",
        ] {
            assert!(!page.contains(not), "{not}");
        }

        // Speed, flow and the targets as the SDK's SET_VALUE, not G-code.
        for (form, kwargs) in [
            ("action=set-speed&speed=150", json!({"speed": 150})),
            ("action=set-flow&flow=95", json!({"flow": 95})),
            (
                "action=set-nozzle&nozzle=212.6",
                json!({"nozzle_temperature": 213}),
            ),
            ("action=set-bed&bed=0", json!({"bed_temperature": 0})),
        ] {
            let (status, _, body) = call(
                &app,
                Request::post(format!("/machines/{id}/command"))
                    .header("content-type", "application/x-www-form-urlencoded")
                    .header("x-requested-with", "fetch")
                    .body(Body::from(form))
                    .unwrap(),
            )
            .await;
            assert_eq!(
                status,
                StatusCode::NO_CONTENT,
                "{form}: {}",
                String::from_utf8_lossy(&body)
            );
            let (_, headers, body) = call(&app, report("IDLE")).await;
            assert_eq!(
                serde_json::from_slice::<Value>(&body).unwrap(),
                json!({"command": "SET_VALUE", "kwargs": kwargs}),
                "{form}"
            );
            let cmd: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
            call(
                &app,
                event(json!({"event": "FINISHED", "state": "IDLE", "command_id": cmd})),
            )
            .await;
        }

        // Its model by its M115 name in INFO (extension part 9, `firmware_info`): a custom
        // build (the owner's Crearibo) and an old Creality's (OctoPrint's test, comm.rs) find
        // none; a model's own name finds its profile; a profile the space chose stays.
        let info = |name: &str| {
            event(json!({"event": "INFO", "state": "IDLE", "data": {
                "type": "marlin.fdm", "sn": "MC00112233445566AA", "firmware_info": {"MACHINE_TYPE": name}}}))
        };
        let profile = || async { store.machine(space, &id).await.unwrap().unwrap().profile };
        for none in ["Crearibo CR10", "www.cxsw3d.com"] {
            call(&app, info(none)).await;
            assert_eq!(profile().await, None, "{none}");
        }
        call(&app, info("Ender-5 Pro")).await;
        assert_eq!(profile().await.as_deref(), Some("creality/ender-5-pro"));
        assert!(
            store
                .set_profile(space, &id, Some("creality/cr-10"))
                .await
                .unwrap()
        );
        call(&app, info("Ender-5 Pro")).await;
        assert_eq!(profile().await.as_deref(), Some("creality/cr-10"));

        // Its Cap lines (part 9, `firmware_capabilities`): the bed mesh and Probe bed only when
        // it says it keeps a mesh and measures (ui.md "Bed level").
        let machine = || async { store.machine(space, &id).await.unwrap().unwrap() };
        let page = |m: &crate::store::Machine| crate::pages::machine_page::settings(m, &[], false);
        assert!(crate::probe_gcode(&machine().await).is_err());
        // Its caps not told yet: no "Last read" (nothing says it does not report).
        assert!(!crate::pages::machine_page::reads_position(
            &machine().await
        ));
        assert!(!crate::pages::machine_page::shows_bed_mesh(
            &machine().await
        ));
        call(&app, event(json!({"event": "INFO", "state": "IDLE", "data": {
            "type": "marlin.fdm", "sn": "MC00112233445566AA", "firmware": "Marlin 2.0.9.3",
            "firmware_info": {"MACHINE_TYPE": "AtomX MK3", "EXTRUDER_COUNT": "1"},
            "firmware_capabilities": {"AUTOLEVEL": true, "LEVELING_DATA": true, "AUTOREPORT_POS": false, "EEPROM": false}}})))
        .await;
        let m = machine().await;
        assert!(crate::pages::machine_page::shows_bed_mesh(&m));
        // Built without AUTO_REPORT_POSITION: X, Y and Z are its last M114's, read on a press.
        assert!(crate::pages::machine_page::reads_position(&m));
        assert_eq!(
            crate::devices::legacy_gcode::action("read-position"),
            Some(("Read position", "M114"))
        );
        assert_eq!(
            crate::probe_gcode(&m).map(|(_, gcode)| gcode),
            Ok("G28\nG29\nM420 V")
        );
        let page = page(&m);
        assert!(!page.contains("<dt>Serial number</dt>"), "{page}");
        for told in [
            "<dt>Firmware</dt><dd>Marlin 2.0.9.3</dd>",
            "<dt>MACHINE_TYPE</dt><dd>AtomX MK3</dd>",
            "<dt>Supports</dt><dd>AUTOLEVEL, LEVELING_DATA</dd>",
            "<dt>Does not support</dt><dd>AUTOREPORT_POS, EEPROM</dd>",
            // the agent's `sn` with the connection, not as the printer's
            "<dt>Serial (made by the agent)</dt><dd>MC00112233445566AA</dd>",
        ] {
            assert!(page.contains(told), "{told}");
        }
        // No profile of that name (the space chose none): one from its firmware, as a laser's
        // from its controller; no `area:` line, so no bed size.
        assert!(store.set_profile(space, &id, None).await.unwrap());
        let m = machine().await;
        assert_eq!(m.profile, None);
        let page = crate::pages::machine_page::settings(&m, &[], false);
        for shown in [
            "<b> AtomX MK3</b>",
            "From its firmware (M115)",
            "<dt>Extruders</dt><dd>1</dd>",
        ] {
            assert!(page.contains(shown), "{shown}: {page}");
        }
        assert!(!page.contains("0 × 0"));
        assert!(page.contains(r#"action="{id}/bed""#.replace("{id}", &m.id).as_str()));
        // #152: built with M115_GEOMETRY_REPORT, its `area:` line says the bed (`work`).
        call(&app, event(json!({"event": "INFO", "state": "IDLE", "data": {
            "type": "marlin.fdm", "sn": "MC00112233445566AA", "firmware": "Marlin 2.0.9.3",
            "firmware_info": {"MACHINE_TYPE": "AtomX MK3", "EXTRUDER_COUNT": "1"},
            "firmware_area": {"full": {"min": {"x": -4.0, "y": -26.0, "z": 0.0}, "max": {"x": 112.0, "y": 112.0, "z": 180.0}},
                              "work": {"min": {"x": 0.0, "y": 0.0, "z": 0.0}, "max": {"x": 110.0, "y": 110.0, "z": 180.0}}}}})))
        .await;
        let page = crate::pages::machine_page::settings(&machine().await, &[], false);
        assert!(page.contains("110 × 110 × 180 mm"), "{page}");
        // Its bed as the space says it: the profile from its firmware has it then, whatever M115 said.
        assert!(
            store
                .set_bed_mm(space, &id, Some([235.0, 235.0, 250.0]))
                .await
                .unwrap()
        );
        let page = crate::pages::machine_page::settings(&machine().await, &[], false);
        assert!(page.contains("235 × 235 × 250 mm"), "{page}");
    }

    /// #153 (seen on .67, 2026-11-21): the agent took START_PRINT, its port then refused the
    /// file, and the printer stayed IDLE with the transfer at `starting`. Stop then: the job
    /// ends as Stopped and holds the machine no longer.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_stop_before_the_print_started_ends_the_job(pool: sqlx::PgPool) {
        let store = crate::store::Store::for_test(&pool).await;
        let app = crate::auth::signed_in_app(store.clone()).await;
        let (_, headers, _) = call(
            &app,
            Request::post("/p/register")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"sn":"MC00112233445566AA","fingerprint":"fp","printer_type":"marlin.fdm","firmware":"0.3.0"}"#,
                ))
                .unwrap(),
        )
        .await;
        let code = headers["code"].to_str().unwrap().to_owned();
        let space = store.default_space().await.unwrap().0;
        store.pair(space, &code).await.unwrap();
        let (_, headers, _) = call(
            &app,
            Request::get("/p/register")
                .header("Code", &code)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        let token = headers["token"].to_str().unwrap().to_owned();
        let id = store.machines(space).await.unwrap()[0].id.clone();
        crate::auth::tester_may_operate(&store, &id).await;
        let report = |state: &str| {
            Request::post("/p/telemetry")
                .header("Token", &token)
                .body(Body::from(format!(r#"{{"state":"{state}"}}"#)))
                .unwrap()
        };
        let form = |path: String, body: String| {
            Request::post(path)
                .header("content-type", "application/x-www-form-urlencoded")
                .header("x-requested-with", "fetch")
                .body(Body::from(body))
                .unwrap()
        };
        call(&app, report("IDLE")).await;
        let (status, _, body) = call(
            &app,
            Request::post("/api/files?name=part.gcode")
                .body(Body::from("G28\n"))
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        let file = serde_json::from_slice::<Value>(&body).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let (status, _, _) = call(
            &app,
            form(format!("/files/{file}/print"), format!("machine={id}")),
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let (_, headers, _) = call(&app, report("IDLE")).await;
        let download: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
        call(
            &app,
            Request::post("/p/events")
                .header("Token", &token)
                .body(Body::from(
                    json!({"event": "TRANSFER_FINISHED", "state": "IDLE", "data": {"start_cmd_id": download}})
                        .to_string(),
                ))
                .unwrap(),
        )
        .await;
        let (_, _, body) = call(&app, report("IDLE")).await;
        assert_eq!(
            serde_json::from_slice::<Value>(&body).unwrap()["command"],
            json!("START_PRINT")
        );
        let job = || async { store.machine(space, &id).await.unwrap().unwrap().job };
        let job_id = job().await.unwrap().id;
        // The agent answered FINISHED, the printer stays IDLE: still waiting for it to start.
        call(&app, report("IDLE")).await;
        assert_eq!(job().await.unwrap().state, JobState::Printing);
        let (status, _, _) = call(
            &app,
            form(format!("/machines/{id}/job"), "action=stop".into()),
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        call(&app, report("IDLE")).await;
        assert_eq!(
            store.job(space, job_id).await.unwrap().unwrap().state,
            JobState::Stopped
        );
        assert!(job().await.is_none(), "it holds the machine no longer");
    }

    /// #153: a printer that refuses the print it was told to start (REJECTED to START_PRINT, the
    /// transfer at `starting`): the job fails with the printer's reason, the machine holds no job.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_rejected_start_print_fails_its_job(pool: sqlx::PgPool) {
        let store = crate::store::Store::for_test(&pool).await;
        let app = crate::auth::signed_in_app(store.clone()).await;
        let (_, headers, _) = call(
            &app,
            Request::post("/p/register")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"sn":"MC00112233445566AB","fingerprint":"fp","printer_type":"marlin.fdm","firmware":"0.3.0"}"#,
                ))
                .unwrap(),
        )
        .await;
        let code = headers["code"].to_str().unwrap().to_owned();
        let space = store.default_space().await.unwrap().0;
        store.pair(space, &code).await.unwrap();
        let (_, headers, _) = call(
            &app,
            Request::get("/p/register")
                .header("Code", &code)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        let token = headers["token"].to_str().unwrap().to_owned();
        let id = store.machines(space).await.unwrap()[0].id.clone();
        crate::auth::tester_may_operate(&store, &id).await;
        let report = |state: &str| {
            Request::post("/p/telemetry")
                .header("Token", &token)
                .body(Body::from(format!(r#"{{"state":"{state}"}}"#)))
                .unwrap()
        };
        let form = |path: String, body: String| {
            Request::post(path)
                .header("content-type", "application/x-www-form-urlencoded")
                .header("x-requested-with", "fetch")
                .body(Body::from(body))
                .unwrap()
        };
        call(&app, report("IDLE")).await;
        let (status, _, body) = call(
            &app,
            Request::post("/api/files?name=part.gcode")
                .body(Body::from("G28\n"))
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        let file = serde_json::from_slice::<Value>(&body).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let (status, _, _) = call(
            &app,
            form(format!("/files/{file}/print"), format!("machine={id}")),
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let (_, headers, _) = call(&app, report("IDLE")).await;
        let download: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
        call(
            &app,
            Request::post("/p/events")
                .header("Token", &token)
                .body(Body::from(
                    json!({"event": "TRANSFER_FINISHED", "state": "IDLE", "data": {"start_cmd_id": download}})
                        .to_string(),
                ))
                .unwrap(),
        )
        .await;
        let (_, headers, body) = call(&app, report("IDLE")).await;
        assert_eq!(
            serde_json::from_slice::<Value>(&body).unwrap()["command"],
            json!("START_PRINT")
        );
        let start: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
        // The printer refuses to start the print: its job fails, with the printer's reason.
        call(
            &app,
            Request::post("/p/events")
                .header("Token", &token)
                .body(Body::from(
                    json!({"event": "REJECTED", "command_id": start, "reason": "No file", "state": "IDLE"})
                        .to_string(),
                ))
                .unwrap(),
        )
        .await;
        let job: (String, Option<String>) =
            sqlx::query_as("SELECT state, reason FROM jobs WHERE file_id = $1")
                .bind(&file)
                .fetch_one(store.pg().admin_in_tests())
                .await
                .unwrap();
        assert_eq!(job, ("failed".to_owned(), Some("No file".to_owned())));
        let job = store.machine(space, &id).await.unwrap().unwrap().job;
        assert!(job.is_none(), "it holds the machine no longer");
    }

    /// A Marlin printer's SD card (#274): the storage the SDK's MEDIUM_INSERTED carries is
    /// one more on its Files tab, read only (listed, nothing made, sent or deleted there), and
    /// gone with MEDIUM_EJECTED (`files.py:398-419`).
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_marlin_sd_card_is_a_storage_of_its_own(pool: sqlx::PgPool) {
        let store = crate::store::Store::for_test(&pool).await;
        let app = crate::auth::signed_in_app(store.clone()).await;
        let (_, headers, _) = call(
            &app,
            Request::post("/p/register")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"sn":"MC00112233445566AA","fingerprint":"fp","printer_type":"marlin.fdm","firmware":"0.3.0"}"#,
                ))
                .unwrap(),
        )
        .await;
        let code = headers["code"].to_str().unwrap().to_owned();
        let space = store.default_space().await.unwrap().0;
        store.pair(space, &code).await.unwrap();
        let (_, headers, _) = call(
            &app,
            Request::get("/p/register")
                .header("Code", &code)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        let token = headers["token"].to_str().unwrap().to_owned();
        let id = store.machines(space).await.unwrap()[0].id.clone();
        crate::auth::tester_may_operate(&store, &id).await;
        let event = |body: Value| {
            Request::post("/p/events")
                .header("Token", &token)
                .body(Body::from(body.to_string()))
                .unwrap()
        };
        let local = json!({"mountpoint": "/gcodes", "name": "gcodes", "type": "LOCAL",
            "read_only": false, "free_space": 1000});
        // As the SDK sends PrusaLink's card: no `read_only` (no path on the disk,
        // `files.py:322-323`); its tree's root says it.
        let sd = json!({"mountpoint": "/SD Card", "name": "SD Card", "type": "SD_CARD",
            "is_sfn": false});
        // Its INFO, sent before the card was there: only its own storage.
        let (status, _, _) = call(
            &app,
            event(json!({"event": "INFO", "state": "IDLE", "data": {
            "type": "marlin.fdm", "sn": "MC00112233445566AA", "storages": [local]}})),
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let storages = || async { storages_of(&store.machine(space, &id).await.unwrap().unwrap()) };
        let gcodes = Root {
            path: "/gcodes".into(),
            read_only: false,
        };
        let card = Root {
            path: "/SD Card".into(),
            read_only: false,
        };
        assert_eq!(storages().await, vec![gcodes.clone()]);

        let (status, _, _) = call(
            &app,
            event(json!({"event": "MEDIUM_INSERTED", "state": "IDLE", "data": sd})),
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert_eq!(storages().await, vec![gcodes.clone(), card.clone()]);
        // Inserted again (comm mounts it again): still one.
        call(
            &app,
            event(json!({"event": "MEDIUM_INSERTED", "state": "IDLE", "data": sd})),
        )
        .await;
        assert_eq!(storages().await, vec![gcodes.clone(), card.clone()]);

        // The card's root as the agent lists it (`sd_card.rs` `get_root`): read only.
        let (status, _, _) = call(
            &app,
            event(json!({"event": "FILE_INFO", "state": "IDLE", "data": {
                "path": "/SD Card", "type": "FOLDER", "read_only": true, "children": []}})),
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        // The tab: both storages, the card's folder read only.
        let (status, _, body) = call(
            &app,
            Request::get(format!("/api/machines/{id}/usb?path=%2FSD%20Card%2FPARTS"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
        let look = serde_json::from_slice::<Value>(&body).unwrap();
        assert_eq!(look["path"], "/SD Card/PARTS");
        assert_eq!(look["read_only"], true);
        assert_eq!(
            look["storages"],
            json!([{"path": "/gcodes", "read_only": false}, {"path": "/SD Card", "read_only": false}])
        );
        // Nothing deleted, made or sent there.
        for (what, form) in [
            ("delete", "path=%2FSD%20Card%2FA.GCO"),
            ("folder", "path=%2FSD%20Card&name=New"),
        ] {
            let (status, _, body) = call(
                &app,
                Request::post(format!("/machines/{id}/usb/{what}"))
                    .header("content-type", "application/x-www-form-urlencoded")
                    .header("x-requested-with", "fetch")
                    .body(Body::from(form))
                    .unwrap(),
            )
            .await;
            assert_eq!(
                (status, String::from_utf8_lossy(&body).as_ref()),
                (StatusCode::CONFLICT, "SD Card is read only"),
                "{what}"
            );
        }
        // Its own storage as before.
        let (status, _, body) = call(
            &app,
            Request::get(format!("/api/machines/{id}/usb"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let look = serde_json::from_slice::<Value>(&body).unwrap();
        assert_eq!(
            (look["path"].as_str(), look["read_only"].as_bool()),
            (Some("/gcodes"), Some(false))
        );

        // Taken out.
        let (status, _, _) = call(
            &app,
            event(json!({"event": "MEDIUM_EJECTED", "state": "IDLE",
                "data": {"mountpoint": "/SD Card"}})),
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert_eq!(storages().await, vec![gcodes]);
    }

    /// What a Marlin printer answered a G-code reaches the terminal: `gcode_output` in its
    /// `FINISHED` (extension part 9, `gcode.output`) is the command's output.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_marlin_answer_reaches_the_terminal(pool: sqlx::PgPool) {
        let store = crate::store::Store::for_test(&pool).await;
        let app = crate::auth::signed_in_app(store.clone()).await;
        let (_, headers, _) = call(
            &app,
            Request::post("/p/register")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"sn":"MC00112233445566AA","fingerprint":"fp","printer_type":"marlin.fdm","firmware":"0.3.0"}"#,
                ))
                .unwrap(),
        )
        .await;
        let code = headers["code"].to_str().unwrap().to_owned();
        let space = store.default_space().await.unwrap().0;
        store.pair(space, &code).await.unwrap();
        let (_, headers, _) = call(
            &app,
            Request::get("/p/register")
                .header("Code", &code)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        let token = headers["token"].to_str().unwrap().to_owned();
        let id = store.machines(space).await.unwrap()[0].id.clone();
        let link = store.link_of(space, &id).await.unwrap();
        let command = store
            .lock()
            .unwrap()
            .queue_command(link.as_deref(), &id, "Terminal", "M115")
            .unwrap();
        let (_, headers, _) = call(
            &app,
            Request::post("/p/telemetry")
                .header("Token", &token)
                .body(Body::from(r#"{"state":"IDLE"}"#))
                .unwrap(),
        )
        .await;
        assert_eq!(headers["command-id"], command.to_string().as_str());
        let answer = [
            "FIRMWARE_NAME:Marlin 2.0.9.3 (Nov 21 2026) MACHINE_TYPE:AtomX MK3",
            "Cap:EEPROM:1",
            "ok",
        ];
        let finished = Request::post("/p/events")
            .header("Token", &token)
            .body(Body::from(
                json!({"event": "FINISHED", "command_id": command, "state": "IDLE",
                    "data": {"gcode_output": answer}})
                .to_string(),
            ))
            .unwrap();
        assert_eq!(call(&app, finished).await.0, StatusCode::NO_CONTENT);
        let machine = store.machine(space, &id).await.unwrap().unwrap();
        let done = machine.commands.iter().find(|c| c.id == command).unwrap();
        assert_eq!(done.state, crate::store::CommandState::Finished);
        assert_eq!(done.output, answer);
        // A G-code's answer fills no mesh (a `M420 V` typed in the terminal neither, as in
        // OctoPrint); Probe bed's does: its lines through BedLevelVisualizer (#107).
        assert!(machine.mesh.is_none());
        let probe = store
            .lock()
            .unwrap()
            .queue_command(
                link.as_deref(),
                &id,
                crate::devices::legacy_gcode::PROBE_LABEL,
                "G28\nG29\nM420 V",
            )
            .unwrap();
        let (_, headers, _) = call(
            &app,
            Request::post("/p/telemetry")
                .header("Token", &token)
                .body(Body::from(r#"{"state":"IDLE"}"#))
                .unwrap(),
        )
        .await;
        assert_eq!(headers["command-id"], probe.to_string().as_str());
        let answer = [
            "ok",
            "Bilinear Leveling Grid:",
            "      0      1      2      3",
            " 0 +0.648 +0.151 +0.232 +0.080",
            " 1 +0.629 +0.210 +0.250 +0.131",
            " 2 +0.631 +0.184 +0.142 -0.049",
            " 3 +0.725 +0.085 -0.133 -0.336",
            "ok",
            "echo:Bed Leveling ON",
            "ok",
        ];
        let finished = Request::post("/p/events")
            .header("Token", &token)
            .body(Body::from(
                json!({"event": "FINISHED", "command_id": probe, "state": "IDLE",
                    "data": {"gcode_output": answer}})
                .to_string(),
            ))
            .unwrap();
        assert_eq!(call(&app, finished).await.0, StatusCode::NO_CONTENT);
        let mesh = store
            .machine(space, &id)
            .await
            .unwrap()
            .unwrap()
            .mesh
            .unwrap();
        assert_eq!(
            mesh.rows,
            vec![
                vec![Some(0.648), Some(0.151), Some(0.232), Some(0.080)],
                vec![Some(0.629), Some(0.210), Some(0.250), Some(0.131)],
                vec![Some(0.631), Some(0.184), Some(0.142), Some(-0.049)],
                vec![Some(0.725), Some(0.085), Some(-0.133), Some(-0.336)],
            ]
        );
    }

    /// A MINI, as it talks: its stick looked through (with a file's picture), a file
    /// printed from it, and a file of the space sent to it (its two segments served by
    /// `segment`, called directly), printed, and its job followed to the end.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_mini_and_its_usb_stick(pool: sqlx::PgPool) {
        let store = crate::store::Store::for_test(&pool).await;
        let app = crate::auth::signed_in_app(store.clone()).await;
        // A MINI registered and in the space.
        let (space, mini, token) = store
            .add_test_machine("prusa/mini", Some("prusa-connect"))
            .await;
        crate::auth::tester_may_operate(&store, &mini).await;
        let report = |state: &str| {
            Request::post("/p/telemetry")
                .header("Token", &token)
                .body(Body::from(format!(r#"{{"state":"{state}"}}"#)))
                .unwrap()
        };
        let event = |body: Value| {
            Request::post("/p/events")
                .header("Token", &token)
                .body(Body::from(body.to_string()))
                .unwrap()
        };
        let get = |path: String| Request::get(path).body(Body::empty()).unwrap();
        let post = |path: String, form: String| {
            Request::post(path)
                .header("content-type", "application/x-www-form-urlencoded")
                .header("x-requested-with", "fetch")
                .body(Body::from(form))
                .unwrap()
        };
        call(&app, report("IDLE")).await;

        // Looking at the stick asks the printer; its answer comes as the next telemetry's.
        let (_, _, body) = call(&app, get(format!("/api/machines/{mini}/usb?path=/usb"))).await;
        let look: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            (look["asking"].as_bool(), look["data"].is_null()),
            (Some(true), true)
        );
        let (status, headers, body) = call(&app, report("IDLE")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(headers["content-type"], "application/json");
        let command: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            command,
            json!({"command": "SEND_FILE_INFO", "kwargs": {"path": "/usb"}})
        );
        let id: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
        // Not again while the answer is on its way.
        call(&app, get(format!("/api/machines/{mini}/usb?path=/usb"))).await;
        assert_eq!(call(&app, report("IDLE")).await.0, StatusCode::NO_CONTENT);
        let listing = json!({"event": "FILE_INFO", "command_id": id, "state": "IDLE", "data": {
        "path": "/usb", "type": "FOLDER", "read_only": false, "display_name": "usb", "file_count": 2,
        "children": [
            {"name": "BENCHY~1.BGC", "display_name": "Benchy 0.2mm PLA.bgcode", "size": 812345, "m_timestamp": 1730000000, "read_only": false, "type": "PRINT_FILE"},
            {"name": "PARTS", "display_name": "parts", "size": 0, "m_timestamp": 0, "read_only": false, "type": "FOLDER"}
        ]}});
        assert_eq!(call(&app, event(listing)).await.0, StatusCode::NO_CONTENT);
        // Its printable file is read ahead, in the background (not listed with someone's commands).
        {
            let m = store.machine(space, &mini).await.unwrap().unwrap();
            assert!(
                m.commands.iter().all(|c| !c.label.contains("BENCHY")),
                "background: not listed"
            );
            let (_, asked) = store
                .printer_file(space, &mini, "/usb/BENCHY~1.BGC")
                .await
                .unwrap();
            assert!(asked.is_some(), "asked ahead");
        }
        let (_, _, body) = call(&app, get(format!("/api/machines/{mini}/usb?path=/usb"))).await;
        let look: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            look["data"]["children"][0]["display_name"],
            "Benchy 0.2mm PLA.bgcode"
        );
        // A listed file's time as the printer gave it (render.cpp:1235), for the page to show
        // (machine.js: `date(c.m_timestamp)`).
        assert_eq!(look["data"]["children"][0]["m_timestamp"], 1730000000);
        assert_eq!(look["asking"], false, "fresh: not asked again");
        // A file's picture.
        let png = {
            let mut l = maker_connect_label::Label::blank(20, 20);
            l.set(1, 1, true);
            l.to_png()
        };
        let file_info = json!({"event": "FILE_INFO", "state": "IDLE", "data": {
            "path": "/usb/BENCHY~1.BGC", "preview": base64::engine::general_purpose::STANDARD.encode(&png),
            "filament_type": "PLA", "estimated printing time (normal mode)": "1h 12m 3s",
            "layer_height": 0.2,
            "size": 812345, "type": "PRINT_FILE", "display_name": "Benchy 0.2mm PLA.bgcode"}});
        call(&app, event(file_info)).await;
        let (_, _, body) = call(
            &app,
            get(format!("/api/machines/{mini}/usb?path=/usb/BENCHY~1.BGC")),
        )
        .await;
        let look: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            (
                look["data"]["picture"].as_bool(),
                look["data"]["material"].as_str()
            ),
            (Some(true), Some("PLA"))
        );
        assert_eq!(look["data"]["time"], "1h 12m 3s");
        // The layer height from the G-code metadata (`render.cpp:910`), shown by the hub (D8).
        assert_eq!(look["data"]["layer_mm"], "0.2");
        // The folder's listing carries it too, and nothing is still to come.
        let (_, _, body) = call(&app, get(format!("/api/machines/{mini}/usb?path=/usb"))).await;
        let folder: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(folder["data"]["children"][0]["details"]["picture"], true);
        assert_eq!(folder["pending"], 0);
        assert!(
            look["data"].get("preview").is_none(),
            "the picture comes on its own"
        );
        let (status, _, picture) = call(
            &app,
            get(format!(
                "/machines/{mini}/usb/preview?path=/usb/BENCHY~1.BGC"
            )),
        )
        .await;
        assert_eq!((status, &picture[..4]), (StatusCode::OK, &b"\x89PNG"[..]));

        // Printed from the stick.
        assert_eq!(
            call(
                &app,
                post(
                    format!("/machines/{mini}/usb/print"),
                    "path=/usb/BENCHY~1.BGC".into()
                )
            )
            .await
            .0,
            StatusCode::NO_CONTENT
        );
        let (_, headers, body) = call(&app, report("IDLE")).await;
        assert_eq!(
            serde_json::from_slice::<Value>(&body).unwrap(),
            json!({"command": "START_PRINT", "kwargs": {"path": "/usb/BENCHY~1.BGC"}})
        );
        // (It says no: the stick was taken out meanwhile. One command at a time, so it answers.)
        let print_id: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
        call(&app, event(json!({"event": "REJECTED", "command_id": print_id, "reason": "File not found", "state": "IDLE"}))).await;
        // Nothing outside the stick.
        assert_eq!(
            call(
                &app,
                post(
                    format!("/machines/{mini}/usb/delete"),
                    "path=/usb/../etc".into()
                )
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );

        // A file of the space, printed on it: to the stick first.
        let gcode: Vec<u8> = (0..1000u32)
            .flat_map(|i| format!("G1 X{} Y{}\n", i % 180, i % 170).into_bytes())
            .collect();
        let (status, _, body) = call(
            &app,
            Request::post("/api/files?name=Big%20part.gcode")
                .body(Body::from(gcode.clone()))
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        let file = serde_json::from_slice::<Value>(&body).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let (status, _, body) = call(
            &app,
            post(format!("/files/{file}/print"), format!("machine={mini}")),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::NO_CONTENT,
            "{}",
            String::from_utf8_lossy(&body)
        );
        // The stick looked at first (B5): listed without the file.
        let empty = json!({"path": "/usb", "type": "FOLDER", "read_only": false, "children": []});
        let (status, headers, body) = past_the_look(&app, &token, "IDLE", &empty).await;
        assert_eq!(status, StatusCode::OK);
        let download: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            download,
            json!({"command": "START_CONNECT_DOWNLOAD", "kwargs": {"path": "/usb/Big_part.gcode",
                "orig_size": gcode.len(), "team_id": space, "hash": file}})
        );
        let download_id: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
        // The segments as Buddy asks for them (`segment` called directly, not through the
        // socket): the first names the file, the next only its file_id; each comes back as
        // T frames of the chunk it asked for.
        use crate::devices::inline_download::Request as Segment;
        let mut downloads = Default::default();
        let first = crate::prusa_connect::segment(
            &store,
            &token,
            &mut downloads,
            Ok(Segment {
                file_id: 9,
                start: 0,
                end: 9999,
                chunk: 4096,
                first: Some((file.clone(), space)),
            }),
        )
        .await;
        assert_eq!(
            first.iter().map(Vec::len).collect::<Vec<_>>(),
            [4105, 4105, 1817]
        );
        assert!(first.iter().all(|f| f.starts_with(b"T00000009")));
        let rest = crate::prusa_connect::segment(
            &store,
            &token,
            &mut downloads,
            Ok(Segment {
                file_id: 9,
                start: 10000,
                end: gcode.len() as u64 - 1,
                chunk: 4096,
                first: None,
            }),
        )
        .await;
        let fetched: Vec<u8> = first
            .iter()
            .chain(&rest)
            .flat_map(|f| f[9..].to_vec())
            .collect();
        assert_eq!(fetched, gcode, "the file, byte for byte");
        let other = crate::prusa_connect::segment(
            &store,
            &token,
            &mut downloads,
            Ok(Segment {
                file_id: 9,
                start: 0,
                end: 9,
                chunk: 4096,
                first: Some((file.clone(), space + 1)),
            }),
        )
        .await;
        assert_eq!(other, [b"T00000009".to_vec()], "another space's: failed");
        // On the stick: printed, and the job follows the printer.
        call(&app, event(json!({"event": "TRANSFER_FINISHED", "state": "IDLE", "data": {"start_cmd_id": download_id}}))).await;
        let (_, first_start, body) = call(&app, report("IDLE")).await;
        assert_eq!(
            serde_json::from_slice::<Value>(&body).unwrap(),
            json!({"command": "START_PRINT", "kwargs": {"path": "/usb/Big_part.gcode"}})
        );
        let job = || async { store.machine(space, &mini).await.unwrap().unwrap().job };
        let job_id = job().await.unwrap().id;
        assert_eq!(job().await.unwrap().state, JobState::Printing);
        call(&app, report("PRINTING")).await;
        assert_eq!(job().await.unwrap().state, JobState::Printing);
        call(&app, report("FINISHED")).await;
        assert!(job().await.is_none(), "ended");
        let ended = store.job(space, job_id).await.unwrap().unwrap();
        assert_eq!(ended.state, JobState::Finished);

        // The printer said it started that print (as a real one does).
        let first_start: u64 = first_start["command-id"].to_str().unwrap().parse().unwrap();
        call(
            &app,
            event(json!({"event": "FINISHED", "command_id": first_start, "state": "IDLE"})),
        )
        .await;
        // Printed again: the hub's own copy. The stick is looked at first (B5; the finished
        // download made its listing old); listed with the same size, it is printed, no download.
        call(&app, post(format!("/machines/{mini}/taken"), String::new())).await;
        let (status, _, body) = call(
            &app,
            post(format!("/files/{file}/print"), format!("machine={mini}")),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::NO_CONTENT,
            "{}",
            String::from_utf8_lossy(&body)
        );
        // The command goes out with the printer's next report, after the Set ready that
        // "taken" sent, as Prusa Connect sends it (owner, 2026-11-30).
        let mut answer = call(&app, report("IDLE")).await;
        for _ in 0..10 {
            if !answer.2.is_empty()
                && serde_json::from_slice::<Value>(&answer.2).unwrap()
                    != json!({"command": "SET_PRINTER_READY"})
            {
                break;
            }
            // Buddy answers SET_PRINTER_READY with STATE_CHANGED (`planner.cpp:770-774`).
            if let Some(id) = answer.1.get("command-id") {
                let id: u64 = id.to_str().unwrap().parse().unwrap();
                call(
                    &app,
                    event(json!({"event": "STATE_CHANGED", "command_id": id, "state": "READY"})),
                )
                .await;
            }
            answer = call(&app, report("IDLE")).await;
        }
        assert_eq!(
            serde_json::from_slice::<Value>(&answer.2).unwrap(),
            json!({"command": "SEND_FILE_INFO", "kwargs": {"path": "/usb"}}),
            "the stick looked at first"
        );
        let read: u64 = answer.1["command-id"].to_str().unwrap().parse().unwrap();
        call(
            &app,
            event(
                json!({"event": "FILE_INFO", "command_id": read, "state": "IDLE", "data": {
            "path": "/usb", "type": "FOLDER", "read_only": false, "children": [
                {"name": "BIG_PA~1.GCO", "display_name": "Big_part.gcode", "size": gcode.len(),
                 "m_timestamp": 1730000000, "read_only": false, "type": "PRINT_FILE"}]}}),
            ),
        )
        .await;
        let mut answer = call(&app, report("IDLE")).await;
        while serde_json::from_slice::<Value>(&answer.2)
            .ok()
            .is_some_and(|c| c["command"] == "SEND_FILE_INFO")
        {
            // The hub reading the listed file ahead (`prefetch`), answered as Buddy does.
            let id: u64 = answer.1["command-id"].to_str().unwrap().parse().unwrap();
            call(&app, event(json!({"event": "FILE_INFO", "command_id": id, "state": "IDLE",
                "data": {"path": "/usb/BIG_PA~1.GCO", "type": "PRINT_FILE", "size": gcode.len(),
                    "m_timestamp": 1730000000, "read_only": false, "display_name": "Big_part.gcode"}}))).await;
            answer = call(&app, report("IDLE")).await;
        }
        let (_, headers, body) = answer;
        assert_eq!(
            serde_json::from_slice::<Value>(&body).unwrap(),
            json!({"command": "START_PRINT", "kwargs": {"path": "/usb/Big_part.gcode"}}),
            "the copy on the stick"
        );
        let start_id: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
        // The printer starts it.
        call(
            &app,
            event(json!({"event": "FINISHED", "command_id": start_id, "state": "IDLE"})),
        )
        .await;
        // It asks something on its screen: shown as it says it, until it no longer asks.
        call(&app, event(json!({"event": "STATE_CHANGED", "state": "ATTENTION", "dialog_id": 7, "data": {
            "code": "17630", "title": "Sliced for another printer", "text": "The G-code was sliced for MINIIS.", "buttons": ["Continue", "Abort"]
        }}))).await;
        // Its buttons, pressed from the website: DIALOG_ACTION with the dialog and the name.
        let buttons = store.machine(space, &mini).await.unwrap().unwrap().buttons;
        assert_eq!(buttons, ["Continue", "Abort"]);
        let (status, _, _) = call(
            &app,
            post(format!("/machines/{mini}/answer"), "button=1".into()),
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let (_, _, body) = call(&app, report("ATTENTION")).await;
        assert_eq!(
            serde_json::from_slice::<Value>(&body).unwrap(),
            json!({"command": "DIALOG_ACTION", "kwargs": {"dialog_id": 7, "button": "Abort"}})
        );
        let (status, _, _) = call(
            &app,
            post(format!("/machines/{mini}/answer"), "button=5".into()),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "no such button");
        let asking = || async { store.machine(space, &mini).await.unwrap().unwrap().asking };
        assert_eq!(
            asking().await,
            Some((
                "Sliced for another printer".to_owned(),
                "The G-code was sliced for MINIIS. (#17630, prusa.io/17630)".to_owned()
            ))
        );
        call(&app, report("PRINTING")).await;
        assert_eq!(asking().await, None, "answered on the printer");
        let _ = now();
    }

    /// A file by that name on the MINI's stick (owner, 2026-11-24, #212 c, B5): the stick is
    /// looked at first; a name that is there waits for the user, who replaces it (DELETE_FILE,
    /// then the download); Buddy's FILE_EXISTS on a download (`planner.cpp:813-814`) waits the
    /// same way, and so does its job (A).
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_name_on_the_stick_waits_until_it_is_replaced(pool: sqlx::PgPool) {
        let store = crate::store::Store::for_test(&pool).await;
        let app = crate::auth::signed_in_app(store.clone()).await;
        let (space, mini, token) = store
            .add_test_machine("prusa/mini", Some("prusa-connect"))
            .await;
        crate::auth::tester_may_operate(&store, &mini).await;
        let report = || {
            Request::post("/p/telemetry")
                .header("Token", &token)
                .body(Body::from(r#"{"state":"IDLE"}"#))
                .unwrap()
        };
        let event = |body: Value| {
            Request::post("/p/events")
                .header("Token", &token)
                .body(Body::from(body.to_string()))
                .unwrap()
        };
        let post = |path: String, form: String| {
            Request::post(path)
                .header("content-type", "application/x-www-form-urlencoded")
                .header("x-requested-with", "fetch")
                .body(Body::from(form))
                .unwrap()
        };
        let upload = |name: &str, body: &'static str| {
            Request::post(format!("/api/files?name={name}"))
                .body(Body::from(body))
                .unwrap()
        };
        let id_of = |body: &[u8]| {
            serde_json::from_slice::<Value>(body).unwrap()["id"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        // The next command, past the hub's own reading ahead of a listed file (`prefetch`),
        // which is answered as Buddy answers it.
        let next = || async {
            let mut tries = 0;
            loop {
                let (_, headers, body) = call(&app, report()).await;
                // Nothing to give yet: the next report.
                if body.is_empty() {
                    tries += 1;
                    assert!(tries < 10, "no command came");
                    continue;
                }
                let id: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
                let command = serde_json::from_slice::<Value>(&body).unwrap();
                let path = command["kwargs"]["path"].as_str().unwrap_or("").to_owned();
                if command["command"] == "SEND_FILE_INFO" && path != "/usb" {
                    call(&app, event(json!({"event": "FILE_INFO", "command_id": id, "state": "IDLE",
                        "data": {"path": path, "type": "PRINT_FILE", "size": 900, "m_timestamp": 1730000000,
                            "read_only": false, "display_name": "cube.gcode"}}))).await;
                    continue;
                }
                return (id, command);
            }
        };
        call(&app, report()).await;

        // Sent by hand: the stick is not known yet, so it is looked at first.
        let cube = id_of(&call(&app, upload("cube.gcode", "G28\n")).await.2);
        let (status, _, body) = call(
            &app,
            post(
                format!("/machines/{mini}/usb/send"),
                format!("file={cube}&folder=/usb"),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            serde_json::from_slice::<Value>(&body).unwrap(),
            json!({"path": "/usb/cube.gcode", "looking": true})
        );
        let (read, command) = next().await;
        assert_eq!(
            command,
            json!({"command": "SEND_FILE_INFO", "kwargs": {"path": "/usb"}})
        );
        // A cube.gcode of someone else's is there: nothing is sent, the user is asked.
        call(&app, event(json!({"event": "FILE_INFO", "command_id": read, "state": "IDLE", "data": {
            "path": "/usb", "type": "FOLDER", "read_only": false, "children": [
                {"name": "CUBE~1.GCO", "display_name": "cube.gcode", "size": 900, "m_timestamp": 1730000000, "read_only": false, "type": "PRINT_FILE"}]}}))).await;
        let taken = || async {
            store
                .machine(space, &mini)
                .await
                .unwrap()
                .unwrap()
                .name_taken
        };
        let waiting = taken().await;
        assert_eq!(
            waiting
                .iter()
                .map(|t| (t.path.as_str(), t.file_name.as_str()))
                .collect::<Vec<_>>(),
            [("/usb/cube.gcode", "cube.gcode")]
        );
        // Replaced: deleted first, then the download once Buddy says it is gone (FILE_CHANGED
        // with the delete's id, `planner.cpp:894-897`).
        let form = format!("transfer={}", waiting[0].transfer);
        let (status, _, _) = call(&app, post(format!("/machines/{mini}/usb/replace"), form)).await;
        assert_eq!(status, StatusCode::OK);
        let (delete, command) = next().await;
        assert_eq!(
            command,
            json!({"command": "DELETE_FILE", "kwargs": {"path": "/usb/cube.gcode"}})
        );
        assert!(taken().await.is_empty(), "no longer waiting");
        call(
            &app,
            event(
                json!({"event": "FILE_CHANGED", "command_id": delete, "state": "IDLE",
            "data": {"old_path": "/usb/cube.gcode"}}),
            ),
        )
        .await;
        // Gone from the stick's listing too, by its long name.
        let listed = listed_in(&store, space, &mini, "/usb").await.unwrap();
        assert!(
            !listed
                .iter()
                .any(|n| n == "cube.gcode" || n == "CUBE~1.GCO"),
            "{listed:?}"
        );
        let (download, command) = next().await;
        assert_eq!(command["command"], "START_CONNECT_DOWNLOAD");
        assert_eq!(command["kwargs"]["path"], "/usb/cube.gcode");
        call(
            &app,
            event(
                json!({"event": "TRANSFER_INFO", "command_id": download, "state": "BUSY",
            "data": {"start_cmd_id": download}}),
            ),
        )
        .await;

        // A job: the stick was listed just now, so its download goes at once; Buddy refuses
        // it (a file by that name after all), and the job waits for the user.
        let boxed = id_of(&call(&app, upload("box.gcode", "G28\nG1 X1\n")).await.2);
        let (status, _, _) = call(
            &app,
            post(format!("/files/{boxed}/print"), format!("machine={mini}")),
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let (download, command) = next().await;
        assert_eq!(command["kwargs"]["path"], "/usb/box.gcode");
        call(
            &app,
            event(
                json!({"event": "REJECTED", "command_id": download, "state": "IDLE",
            "reason": "File already exists", "machine_reason": "FILE_EXISTS"}),
            ),
        )
        .await;
        assert_eq!(
            taken()
                .await
                .iter()
                .map(|t| t.path.as_str())
                .collect::<Vec<_>>(),
            ["/usb/box.gcode"]
        );
        let job = || async { store.machine(space, &mini).await.unwrap().unwrap().job };
        assert_eq!(
            job().await.map(|j| j.state),
            Some(JobState::Queued),
            "it waits"
        );
        // Replaced: the job goes on with the download.
        let form = format!("transfer={}", taken().await[0].transfer);
        let (status, _, _) = call(&app, post(format!("/machines/{mini}/usb/replace"), form)).await;
        assert_eq!(status, StatusCode::OK);
        let (delete, command) = next().await;
        assert_eq!(command["command"], "DELETE_FILE");
        call(
            &app,
            event(
                json!({"event": "FILE_CHANGED", "command_id": delete, "state": "IDLE",
            "data": {"old_path": "/usb/box.gcode"}}),
            ),
        )
        .await;
        let (download, command) = next().await;
        assert_eq!(command["kwargs"]["path"], "/usb/box.gcode");
        assert_eq!(job().await.map(|j| j.state), Some(JobState::Printing));
        call(&app, event(json!({"event": "TRANSFER_FINISHED", "state": "IDLE", "data": {"start_cmd_id": download}}))).await;
        let (print, command) = next().await;
        assert_eq!(
            command,
            json!({"command": "START_PRINT", "kwargs": {"path": "/usb/box.gcode"}})
        );
        call(
            &app,
            event(json!({"event": "FINISHED", "state": "PRINTING", "command_id": print})),
        )
        .await;
        store
            .set_job(space, job().await.unwrap().id, JobState::Stopped, None)
            .await
            .unwrap();
        store.print_taken(space, &mini).await.unwrap();

        // A file of the OctoPrint upload overwrites without asking, as OctoPrint does
        // (`files.py:701`; owner, 2026-11-30): Buddy's FILE_EXISTS, then DELETE_FILE at once.
        let tube = id_of(&call(&app, upload("tube.gcode", "G28\nG1 X2\n")).await.2);
        store.file_overwrites(space, &tube).await.unwrap();
        let (status, _, _) = call(
            &app,
            post(format!("/files/{tube}/print"), format!("machine={mini}")),
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        // The stick's listing is old by now: looked at again, and tube.gcode is not listed.
        let (read, command) = next().await;
        if command == json!({"command": "SEND_FILE_INFO", "kwargs": {"path": "/usb"}}) {
            call(
                &app,
                event(
                    json!({"event": "FILE_INFO", "command_id": read, "state": "IDLE", "data": {
                "path": "/usb", "type": "FOLDER", "read_only": false, "children": []}}),
                ),
            )
            .await;
        }
        let (download, command) = next().await;
        assert_eq!(command["kwargs"]["path"], "/usb/tube.gcode");
        call(
            &app,
            event(
                json!({"event": "REJECTED", "command_id": download, "state": "IDLE",
            "reason": "File already exists", "machine_reason": "FILE_EXISTS"}),
            ),
        )
        .await;
        assert!(taken().await.is_empty(), "nobody is asked");
        let (_, command) = next().await;
        assert_eq!(
            command,
            json!({"command": "DELETE_FILE", "kwargs": {"path": "/usb/tube.gcode"}})
        );
    }

    /// No stick in the MINI: its INFO lists no storage (`render.cpp:399-413`), so the Files tab
    /// says so and nothing is asked; a stick put in sends INFO again with `/usb`
    /// (`connect/printer.cpp:255`, `planner.cpp:423-427`), and the stick is read.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn no_stick_in_the_mini_is_said_on_its_files_tab(pool: sqlx::PgPool) {
        let store = crate::store::Store::for_test(&pool).await;
        let app = crate::auth::signed_in_app(store.clone()).await;
        let (_, mini, token) = store
            .add_test_machine("prusa/mini", Some("prusa-connect"))
            .await;
        crate::auth::tester_may_operate(&store, &mini).await;
        let report = || {
            Request::post("/p/telemetry")
                .header("Token", &token)
                .body(Body::from(r#"{"state":"IDLE"}"#))
                .unwrap()
        };
        let info = |storages: Value| {
            Request::post("/p/events")
                .header("Token", &token)
                .body(Body::from(
                    json!({"event": "INFO", "state": "IDLE", "data": {"firmware": "8.0.2+0.LOCAL",
                        "printer_type": "2.1.0", "sn": "CZPX1234X017XC12345", "appendix": false,
                        "fingerprint": "f", "transfer_paused": false, "storages": storages,
                        "network_info": {"hostname": "mini"}, "tools": {}, "tool_count": 1}})
                    .to_string(),
                ))
                .unwrap()
        };
        let look = || {
            Request::get(format!("/api/machines/{mini}/usb?path=/usb"))
                .body(Body::empty())
                .unwrap()
        };
        call(&app, report()).await;
        assert_eq!(call(&app, info(json!([]))).await.0, StatusCode::NO_CONTENT);
        let (_, _, body) = call(&app, look()).await;
        let answer: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(answer["no_stick"], true);
        assert_eq!(
            call(&app, report()).await.0,
            StatusCode::NO_CONTENT,
            "nothing asked"
        );
        // The stick put in.
        let usb = json!([{"mountpoint": "/usb", "type": "USB", "read_only": false,
            "free_space": 1000, "is_sfn": true}]);
        assert_eq!(call(&app, info(usb)).await.0, StatusCode::NO_CONTENT);
        let (_, _, body) = call(&app, look()).await;
        let answer: Value = serde_json::from_slice(&body).unwrap();
        assert!(answer.get("no_stick").is_none());
        let (_, _, body) = call(&app, report()).await;
        assert_eq!(
            serde_json::from_slice::<Value>(&body).unwrap(),
            json!({"command": "SEND_FILE_INFO", "kwargs": {"path": "/usb"}})
        );
    }

    /// The stick's answers settle a file that waits (owner, 2026-11-24, points 3 and 4): a
    /// folder Buddy cannot read (REJECTED "File not found", `render.cpp:349-352`) fails the
    /// transfer; a Replace whose DELETE_FILE finds nothing there (`planner.cpp:888-889`) tries the
    /// download, and Buddy decides.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn the_sticks_answers_settle_a_waiting_file(pool: sqlx::PgPool) {
        let store = crate::store::Store::for_test(&pool).await;
        let app = crate::auth::signed_in_app(store.clone()).await;
        let (space, mini, token) = store
            .add_test_machine("prusa/mini", Some("prusa-connect"))
            .await;
        crate::auth::tester_may_operate(&store, &mini).await;
        let report = || {
            Request::post("/p/telemetry")
                .header("Token", &token)
                .body(Body::from(r#"{"state":"IDLE"}"#))
                .unwrap()
        };
        let event = |body: Value| {
            Request::post("/p/events")
                .header("Token", &token)
                .body(Body::from(body.to_string()))
                .unwrap()
        };
        let post = |path: String, form: String| {
            Request::post(path)
                .header("content-type", "application/x-www-form-urlencoded")
                .header("x-requested-with", "fetch")
                .body(Body::from(form))
                .unwrap()
        };
        let send = |name: &'static str| {
            let app = app.clone();
            let mini = mini.clone();
            async move {
                let (_, _, body) = call(
                    &app,
                    Request::post(format!("/api/files?name={name}"))
                        .body(Body::from("G28\n"))
                        .unwrap(),
                )
                .await;
                let file = serde_json::from_slice::<Value>(&body).unwrap()["id"]
                    .as_str()
                    .unwrap()
                    .to_owned();
                let (status, _, _) = call(
                    &app,
                    Request::post(format!("/machines/{mini}/usb/send"))
                        .header("content-type", "application/x-www-form-urlencoded")
                        .header("x-requested-with", "fetch")
                        .body(Body::from(format!("file={file}&folder=/usb")))
                        .unwrap(),
                )
                .await;
                assert_eq!(status, StatusCode::OK);
            }
        };
        // The next command, past the hub's own reading ahead of a listed file (`prefetch`).
        let next = || async {
            let mut tries = 0;
            loop {
                let (_, headers, body) = call(&app, report()).await;
                // Nothing to give yet: the next report.
                if body.is_empty() {
                    tries += 1;
                    assert!(tries < 10, "no command came");
                    continue;
                }
                let id: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
                let command = serde_json::from_slice::<Value>(&body).unwrap();
                let path = command["kwargs"]["path"].as_str().unwrap_or("").to_owned();
                if command["command"] == "SEND_FILE_INFO" && path != "/usb" {
                    call(&app, event(json!({"event": "FILE_INFO", "command_id": id, "state": "IDLE",
                        "data": {"path": path, "type": "PRINT_FILE", "size": 999, "m_timestamp": 1730000000,
                            "read_only": false, "display_name": "b.gcode"}}))).await;
                    continue;
                }
                return (id, command);
            }
        };
        let state_of = |path: &'static str| {
            let pool = store.pg().admin_in_tests().clone();
            async move {
                sqlx::query_scalar::<_, String>(
                    "SELECT state FROM printer_transfers WHERE path = $1",
                )
                .bind(path)
                .fetch_one(&pool)
                .await
                .unwrap()
            }
        };
        call(&app, report()).await;

        // No stick: the folder cannot be read, and the file waits no longer.
        send("a.gcode").await;
        let (read, command) = next().await;
        assert_eq!(
            command,
            json!({"command": "SEND_FILE_INFO", "kwargs": {"path": "/usb"}})
        );
        call(
            &app,
            event(
                json!({"event": "REJECTED", "command_id": read, "state": "IDLE",
            "reason": "File not found"}),
            ),
        )
        .await;
        assert_eq!(state_of("/usb/a.gcode").await, "failed");

        // A name taken, and gone by the time it is replaced: the download is tried.
        send("b.gcode").await;
        let (read, command) = next().await;
        assert_eq!(command["command"], "SEND_FILE_INFO");
        call(&app, event(json!({"event": "FILE_INFO", "command_id": read, "state": "IDLE", "data": {
            "path": "/usb", "type": "FOLDER", "read_only": false, "children": [
                {"name": "B~1.GCO", "display_name": "b.gcode", "size": 999, "m_timestamp": 1730000000,
                 "read_only": false, "type": "PRINT_FILE"}]}}))).await;
        assert_eq!(state_of("/usb/b.gcode").await, "taken");
        let waiting = store
            .machine(space, &mini)
            .await
            .unwrap()
            .unwrap()
            .name_taken;
        let form = format!("transfer={}", waiting[0].transfer);
        let (status, _, _) = call(&app, post(format!("/machines/{mini}/usb/replace"), form)).await;
        assert_eq!(status, StatusCode::OK);
        let (delete, command) = next().await;
        assert_eq!(command["command"], "DELETE_FILE");
        call(
            &app,
            event(
                json!({"event": "REJECTED", "command_id": delete, "state": "IDLE",
            "reason": "File not found"}),
            ),
        )
        .await;
        let (_, command) = next().await;
        assert_eq!(command["command"], "START_CONNECT_DOWNLOAD");
        assert_eq!(command["kwargs"]["path"], "/usb/b.gcode");
    }

    /// A MINI on Buddy 8.0.2 over its socket, as Buddy links (`connect.cpp:160-173`: `/p/ws`
    /// with `Fingerprint`, `Token` and the `prusa-connect` protocol): its report and events go
    /// as text frames, a command comes as a `J` frame, and a file it is sent comes in `T`
    /// frames for each segment it asks for (`render.cpp:103-121`, `connect.cpp:515-516`).
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_mini_fetches_a_file_over_its_socket(pool: sqlx::PgPool) {
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::{Message as Ws, client::IntoClientRequest};
        let store = crate::store::Store::for_test(&pool).await;
        let app = crate::auth::signed_in_app(store.clone()).await;
        let (space, mini, token) = store
            .add_test_machine("prusa/mini", Some("prusa-connect"))
            .await;
        crate::auth::tester_may_operate(&store, &mini).await;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let served = app.clone();
        tokio::spawn(async move {
            axum::serve(
                listener,
                served.into_make_service_with_connect_info::<std::net::SocketAddr>(),
            )
            .await
            .unwrap();
        });
        let mut request = format!("ws://{addr}/p/ws").into_client_request().unwrap();
        let h = request.headers_mut();
        h.insert("Fingerprint", "f".parse().unwrap());
        h.insert("Token", token.parse().unwrap());
        h.insert("Sec-WebSocket-Protocol", "prusa-connect".parse().unwrap());
        let (mut ws, answer) = tokio_tungstenite::connect_async(request).await.unwrap();
        assert_eq!(answer.headers()["sec-websocket-protocol"], "prusa-connect");
        let say = |v: Value| Ws::Text(v.to_string().into());
        // The next command: `J`, its id in 8 hex digits, the body (`connect.cpp:362-365`).
        async fn command(
            ws: &mut (impl StreamExt<Item = Result<Ws, tokio_tungstenite::tungstenite::Error>> + Unpin),
        ) -> (u64, Value) {
            loop {
                let message = tokio::time::timeout(std::time::Duration::from_secs(30), ws.next())
                    .await
                    .expect("in time")
                    .unwrap()
                    .unwrap();
                if let Ws::Text(text) = message
                    && let Some(rest) = text.as_str().strip_prefix('J')
                {
                    let id = u64::from_str_radix(&rest[..8], 16).unwrap();
                    return (id, serde_json::from_str(&rest[8..]).unwrap());
                }
            }
        }
        ws.send(say(json!({"state": "IDLE"}))).await.unwrap();
        // Online once the link has taken it (`Attached`).
        let mut online = false;
        for _ in 0..50 {
            if store.machine(space, &mini).await.unwrap().unwrap().online {
                online = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        assert!(online, "linked");
        // Asked for its INFO first, as Connect asks a printer that connects (`link.go:153-162`).
        let (info, asked) = command(&mut ws).await;
        assert_eq!(asked["command"], "SEND_INFO");
        ws.send(say(
            json!({"event": "INFO", "command_id": info, "state": "IDLE", "data": {}}),
        ))
        .await
        .unwrap();

        let gcode = "G1 X1\n".repeat(2000);
        let (_, _, body) = call(
            &app,
            Request::post("/api/files?name=part.gcode")
                .body(Body::from(gcode.clone()))
                .unwrap(),
        )
        .await;
        let file = serde_json::from_slice::<Value>(&body).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let (status, _, _) = call(
            &app,
            Request::post(format!("/machines/{mini}/usb/send"))
                .header("content-type", "application/x-www-form-urlencoded")
                .header("x-requested-with", "fetch")
                .body(Body::from(format!("file={file}&folder=/usb")))
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        // The stick looked at first (B5), answered as an event frame.
        let (read, asked) = command(&mut ws).await;
        assert_eq!(asked["command"], "SEND_FILE_INFO");
        ws.send(say(
            json!({"event": "FILE_INFO", "command_id": read, "state": "IDLE",
            "data": {"path": "/usb", "type": "FOLDER", "read_only": false, "children": []}}),
        ))
        .await
        .unwrap();
        let (download, asked) = command(&mut ws).await;
        assert_eq!(
            asked,
            json!({"command": "START_CONNECT_DOWNLOAD", "kwargs": {"path": "/usb/part.gcode",
                "orig_size": gcode.len(), "team_id": space, "hash": file}})
        );
        ws.send(say(
            json!({"event": "TRANSFER_INFO", "command_id": download, "state": "BUSY",
            "transfer_id": 5, "data": {"start_cmd_id": download}}),
        ))
        .await
        .unwrap();
        // Two segments, the first with the file's details (`download.cpp:567-574`).
        let mut fetched = Vec::new();
        for (start, end, first) in [(0, 9999, true), (10000, gcode.len() - 1, false)] {
            let mut ask = json!({"transfer": "inline", "chunk": 4096, "file_id": 3_000_000_000u32,
                "start": start, "end": end});
            if first {
                ask["hash"] = json!(file);
                ask["team_id"] = json!(space);
                ask["transfer_id"] = json!(5);
            }
            ws.send(say(ask)).await.unwrap();
            let mut got = 0;
            while got < end - start + 1 {
                let message = tokio::time::timeout(std::time::Duration::from_secs(30), ws.next())
                    .await
                    .expect("in time")
                    .unwrap()
                    .unwrap();
                let Ws::Binary(frame) = message else { continue };
                assert_eq!(&frame[..9], b"Tb2d05e00", "T and the file_id in hex");
                assert!(frame.len() - 9 <= 4096 && frame.len() > 9);
                got += frame.len() - 9;
                fetched.extend_from_slice(&frame[9..]);
            }
            assert_eq!(got, end - start + 1, "no byte past `end`");
        }
        assert_eq!(fetched, gcode.as_bytes(), "the file, byte for byte");
        ws.send(say(
            json!({"event": "TRANSFER_FINISHED", "state": "IDLE", "transfer_id": 5,
            "data": {"start_cmd_id": download}}),
        ))
        .await
        .unwrap();
        let mut finished = false;
        for _ in 0..50 {
            let state: Option<String> = sqlx::query_scalar("SELECT state FROM printer_transfers")
                .fetch_optional(store.pg().admin_in_tests())
                .await
                .unwrap();
            if state.as_deref() == Some("finished") {
                finished = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        assert!(finished, "the transfer is on the stick");
    }

    /// A MINI that links again while its old socket is still open (gone without closing it):
    /// the new socket ends the old one, which takes no command (owner, 2026-11-24: "ja, nieuwe
    /// verbinding sluit de oude"; Buddy keeps one socket, `connect.cpp:560-570`).
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_new_socket_of_the_mini_ends_its_old_one(pool: sqlx::PgPool) {
        use futures_util::StreamExt;
        use tokio_tungstenite::tungstenite::{Message as Ws, client::IntoClientRequest};
        let store = crate::store::Store::for_test(&pool).await;
        let app = crate::auth::signed_in_app(store.clone()).await;
        let (space, mini, token) = store
            .add_test_machine("prusa/mini", Some("prusa-connect"))
            .await;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(
                listener,
                app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
            )
            .await
            .unwrap();
        });
        let link = || {
            let mut request = format!("ws://{addr}/p/ws").into_client_request().unwrap();
            let h = request.headers_mut();
            h.insert("Fingerprint", "f".parse().unwrap());
            h.insert("Token", token.parse().unwrap());
            h.insert("Sec-WebSocket-Protocol", "prusa-connect".parse().unwrap());
            tokio_tungstenite::connect_async(request)
        };
        // The next text frame on a socket.
        async fn text(
            ws: &mut (impl StreamExt<Item = Result<Ws, tokio_tungstenite::tungstenite::Error>> + Unpin),
        ) -> String {
            tokio::time::timeout(std::time::Duration::from_secs(10), async {
                loop {
                    if let Some(Ok(Ws::Text(text))) = ws.next().await {
                        return text.to_string();
                    }
                }
            })
            .await
            .expect("a frame in time")
        }
        let (mut old, _) = link().await.unwrap();
        // A command goes into the old socket, and no answer comes (the socket died).
        let path = store.link_of(space, &mini).await.unwrap();
        let fan = store
            .lock()
            .unwrap()
            .queue_command(path.as_deref(), &mini, "Fan", "M106 S255")
            .unwrap();
        let lost = text(&mut old).await;
        assert!(
            lost.starts_with('G') && lost.ends_with("M106 S255"),
            "{lost}"
        );
        // The printer links again: the unanswered command goes again, with the same id, on the
        // new socket only (owner, 2026-11-24: "ja, opnieuw sturen met hetzelfde nummer").
        let (mut new, _) = link().await.unwrap();
        let again = text(&mut new).await;
        assert_eq!(again, lost, "the same command, the same id");
        assert_eq!(&again[1..9], format!("{fan:08x}"));
        // The old socket is closed by the hub: it ends (or says Close), and no command comes.
        let ended = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            loop {
                match old.next().await {
                    None | Some(Err(_)) | Some(Ok(Ws::Close(_))) => return true,
                    Some(Ok(Ws::Text(text))) => panic!("a command on the old socket: {text}"),
                    Some(Ok(_)) => continue,
                }
            }
        })
        .await;
        assert_eq!(ended, Ok(true), "the old socket ends");
    }

    /// A download Buddy stops or aborts (`planner.cpp:458-476`): TRANSFER_STOPPED or
    /// TRANSFER_ABORTED, the command only in `data.start_cmd_id` (`render.cpp:714-719`), an
    /// abort's `machine_reason` at the top (`render.cpp:378`, set at `planner.cpp:464-471`). The transfer fails, and its job
    /// with it, worded by the reason.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_download_buddy_stops_or_aborts_fails_its_job(pool: sqlx::PgPool) {
        let store = crate::store::Store::for_test(&pool).await;
        let app = crate::auth::signed_in_app(store.clone()).await;
        for (name, reason, why) in [
            (
                "TRANSFER_STOPPED",
                None,
                "the printer stopped the download (TRANSFER_STOPPED)",
            ),
            (
                "TRANSFER_ABORTED",
                Some("STORAGE_FAILURE"),
                "the printer stopped the download (TRANSFER_ABORTED): it could not write to its USB stick",
            ),
            (
                "TRANSFER_ABORTED",
                Some("NETWORK_FAILURE"),
                "the printer stopped the download (TRANSFER_ABORTED): it could not reach the hub",
            ),
            // `ErrorOther`: aborted without a machine reason (`planner.cpp:472-473`).
            (
                "TRANSFER_ABORTED",
                None,
                "the printer stopped the download (TRANSFER_ABORTED)",
            ),
        ] {
            // A MINI of its own each time: a failed job holds the next one back until cleared.
            let (_, mini, token) = store
                .add_test_machine("prusa/mini", Some("prusa-connect"))
                .await;
            crate::auth::tester_may_operate(&store, &mini).await;
            let report = || {
                Request::post("/p/telemetry")
                    .header("Token", &token)
                    .body(Body::from(r#"{"state":"IDLE"}"#))
                    .unwrap()
            };
            let event = |body: Value| {
                Request::post("/p/events")
                    .header("Token", &token)
                    .body(Body::from(body.to_string()))
                    .unwrap()
            };
            call(&app, report()).await;
            let (_, _, body) = call(
                &app,
                Request::post(format!("/api/files?name={}.gcode", why.len()))
                    .body(Body::from("G28\n"))
                    .unwrap(),
            )
            .await;
            let file = serde_json::from_slice::<Value>(&body).unwrap()["id"]
                .as_str()
                .unwrap()
                .to_owned();
            let (status, _, _) = call(
                &app,
                Request::post(format!("/files/{file}/print"))
                    .header("content-type", "application/x-www-form-urlencoded")
                    .header("x-requested-with", "fetch")
                    .body(Body::from(format!("machine={mini}")))
                    .unwrap(),
            )
            .await;
            assert_eq!(status, StatusCode::NO_CONTENT);
            // The stick looked at, then the download.
            let mut download = None;
            for _ in 0..4 {
                let (_, headers, body) = call(&app, report()).await;
                if body.is_empty() {
                    continue;
                }
                let id: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
                let command: Value = serde_json::from_slice(&body).unwrap();
                if command["command"] == "SEND_FILE_INFO" {
                    call(&app, event(json!({"event": "FILE_INFO", "command_id": id, "state": "IDLE",
                        "data": {"path": "/usb", "type": "FOLDER", "read_only": false, "children": []}}))).await;
                } else {
                    assert_eq!(command["command"], "START_CONNECT_DOWNLOAD");
                    download = Some(id);
                    break;
                }
            }
            let download = download.expect("the download went out");
            call(
                &app,
                event(
                    json!({"event": "TRANSFER_INFO", "command_id": download, "state": "BUSY",
                "data": {"start_cmd_id": download}}),
                ),
            )
            .await;
            let mut end = json!({"event": name, "state": "IDLE", "transfer_id": 5,
                "data": {"start_cmd_id": download}});
            if let Some(reason) = reason {
                end["machine_reason"] = json!(reason);
            }
            call(&app, event(end)).await;
            let job: (String, Option<String>) =
                sqlx::query_as("SELECT state, reason FROM jobs WHERE file_id = $1")
                    .bind(&file)
                    .fetch_one(store.pg().admin_in_tests())
                    .await
                    .unwrap();
            assert_eq!(
                job,
                ("failed".to_owned(), Some(why.to_owned())),
                "{name} {reason:?}"
            );
        }
    }

    /// A print the MINI runs itself (from its stick, or its screen) is recorded as a job when
    /// it ends, as it says; what is left on its bed then holds a queued job back until it is
    /// taken off. Seen missing on the MINI (2026-11-08): a stopped Benchy was not known to be
    /// on the bed, so a queued job could have started on top of it.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_print_the_mini_runs_itself_holds_the_queue_when_it_ends(pool: sqlx::PgPool) {
        let store = crate::store::Store::for_test(&pool).await;
        let app = crate::auth::signed_in_app(store.clone()).await;
        let (space, mini, token) = store
            .add_test_machine("prusa/mini", Some("prusa-connect"))
            .await;
        crate::auth::tester_may_operate(&store, &mini).await;
        let report = |body: &str| {
            Request::post("/p/telemetry")
                .header("Token", &token)
                .body(Body::from(body.to_owned()))
                .unwrap()
        };
        let jobs = async || -> (i64, Option<String>, Option<String>) {
            sqlx::query_as(
                "SELECT COUNT(*), MAX(state), MAX(file_name) FROM jobs WHERE machine_id = $1",
            )
            .bind(&mini)
            .fetch_one(store.pg().admin_in_tests())
            .await
            .unwrap()
        };
        // What `files::fit` holds a job back by: a finished print on the bed, or the last job
        // stopped or failed and not said to be cleared.
        let held = || async {
            let machine = store.machine(space, &mini).await.unwrap().unwrap();
            (machine.on_bed.is_some(), machine.queue_held.clone())
        };
        call(&app, report(r#"{"state":"IDLE"}"#)).await;
        // Its own print, its file said by JOB_INFO: no job while it runs.
        store
            .lock()
            .unwrap()
            .printing_file
            .insert(token.clone(), (Some(29), "Benchy.bgcode".into()));
        call(
            &app,
            report(r#"{"state":"PRINTING","job_id":29,"progress":40,"time_printing":600}"#),
        )
        .await;
        call(&app, report(r#"{"state":"ATTENTION","job_id":29}"#)).await;
        assert_eq!(jobs().await.0, 0, "a question on its screen is no end");
        call(
            &app,
            report(r#"{"state":"PRINTING","job_id":29,"progress":45,"time_printing":700}"#),
        )
        .await;
        // Stopped on the printer: a stopped job, and the queue waits until the bed is clear.
        call(&app, report(r#"{"state":"STOPPED"}"#)).await;
        assert_eq!(
            jobs().await,
            (1, Some("stopped".into()), Some("Benchy.bgcode".into()))
        );
        assert_eq!(held().await, (false, Some("stopped".into())));
        call(&app, report(r#"{"state":"IDLE"}"#)).await;
        assert_eq!(jobs().await.0, 1, "recorded once");
        store.print_taken(space, &mini).await.unwrap();
        assert_eq!(held().await, (false, None), "taken off: free again");
        // Finished on the printer: on its bed until taken.
        call(
            &app,
            report(r#"{"state":"PRINTING","job_id":30,"progress":99,"time_printing":60}"#),
        )
        .await;
        call(&app, report(r#"{"state":"FINISHED"}"#)).await;
        assert_eq!(jobs().await.0, 2);
        assert!(held().await.0, "a finished print on its bed");
    }

    /// From this computer (D-J #225), as Prusa Connect Local keeps such a file (`incoming.go`): a
    /// temporary copy, never in Files; gone once stopped or sent (`sendSettled`); one whose send
    /// failed stays until the sweep after an hour (`incomingKeep`), and the copies left from before
    /// go at start.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_file_from_this_computer_is_a_temporary_copy(pool: sqlx::PgPool) {
        let store = crate::store::Store::for_test(&pool).await;
        let app = crate::auth::signed_in_app(store.clone()).await;
        let (_, mini, token) = store
            .add_test_machine("prusa/mini", Some("prusa-connect"))
            .await;
        crate::auth::tester_may_operate(&store, &mini).await;
        let space = store.default_space().await.unwrap().0;
        let event = |body: Value| {
            Request::post("/p/events")
                .header("Token", &token)
                .body(Body::from(body.to_string()))
                .unwrap()
        };
        // Uploads a file from "this computer" and lets the printer take the download.
        let upload = async |name: &str| {
            let (status, _, body) = call(
                &app,
                Request::post(format!(
                    "/machines/{mini}/usb/upload?name={name}&folder=/usb"
                ))
                .header("x-requested-with", "fetch")
                .body(Body::from(format!("G28 ; {name}\n")))
                .unwrap(),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
            let empty =
                json!({"path": "/usb", "type": "FOLDER", "read_only": false, "children": []});
            let (_, headers, body) = past_the_look(&app, &token, "IDLE", &empty).await;
            let download: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(download["command"], "START_CONNECT_DOWNLOAD");
            let id: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
            call(&app, event(json!({"event": "TRANSFER_INFO", "command_id": id, "state": "IDLE", "data": {}}))).await;
            id
        };
        let copies = async || {
            let files = store.files(space).await.unwrap();
            let names: Vec<String> = files
                .iter()
                .filter(|f| f.incoming)
                .map(|f| f.name.clone())
                .collect();
            for f in files.iter().filter(|f| f.incoming) {
                assert!(store.file_path(&f.id).is_file(), "kept on disk");
            }
            names
        };
        let listed = async || {
            let (_, _, body) = call(
                &app,
                Request::get("/api/files").body(Body::empty()).unwrap(),
            )
            .await;
            serde_json::from_slice::<Value>(&body)
                .unwrap()
                .as_array()
                .unwrap()
                .len()
        };
        call(
            &app,
            Request::post("/p/telemetry")
                .header("Token", &token)
                .body(Body::from(r#"{"state":"IDLE"}"#))
                .unwrap(),
        )
        .await;

        // Never in Files, also while it is on its way; stopped by someone: gone.
        let id = upload("Cube.bgcode").await;
        assert_eq!(copies().await, ["Cube.bgcode"]);
        assert_eq!(listed().await, 0, "not one of the space's files");
        call(
            &app,
            event(
                json!({"event": "TRANSFER_STOPPED", "state": "IDLE", "data": {"start_cmd_id": id}}),
            ),
        )
        .await;
        assert!(copies().await.is_empty(), "stopped: gone");

        // Failed at the printer: kept an hour, then the sweep takes it; at start, at once.
        let id = upload("Box.bgcode").await;
        call(
            &app,
            event(
                json!({"event": "TRANSFER_ABORTED", "state": "IDLE", "data": {"start_cmd_id": id}}),
            ),
        )
        .await;
        assert_eq!(copies().await, ["Box.bgcode"], "failed: kept");
        assert_eq!(
            store.sweep_incoming(false).await.unwrap(),
            0,
            "not an hour old"
        );
        assert_eq!(
            store.sweep_incoming(true).await.unwrap(),
            1,
            "left from before"
        );
        assert!(copies().await.is_empty());

        // Sent: gone.
        let id = upload("Benchy.bgcode").await;
        call(&app, event(json!({"event": "TRANSFER_FINISHED", "state": "IDLE", "data": {"start_cmd_id": id}}))).await;
        assert!(copies().await.is_empty(), "sent: gone");
        assert_eq!(listed().await, 0);

        // Only G-code goes on the stick: refused before its bytes are kept.
        let (status, _, _) = call(
            &app,
            Request::post(format!(
                "/machines/{mini}/usb/upload?name=a.png&folder=/usb"
            ))
            .header("x-requested-with", "fetch")
            .body(Body::from("x"))
            .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(store.files(space).await.unwrap().is_empty());
    }

    /// Seen on the MINI (2026-11-08): a download only to the stick opens the file's print
    /// preview on the printer's screen, which keeps it read-only. The hub closes it with
    /// M604 (tried on the MINI), so nobody has to go to the printer; but only answering a
    /// report that says IDLE or READY with nothing before it: in a print M604 would stop it.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_download_only_to_the_stick_closes_its_preview(pool: sqlx::PgPool) {
        let store = crate::store::Store::for_test(&pool).await;
        let app = crate::auth::signed_in_app(store.clone()).await;
        let (_, mini, token) = store
            .add_test_machine("prusa/mini", Some("prusa-connect"))
            .await;
        crate::auth::tester_may_operate(&store, &mini).await;
        let report = |state: &str| {
            Request::post("/p/telemetry")
                .header("Token", &token)
                .body(Body::from(format!(r#"{{"state":"{state}"}}"#)))
                .unwrap()
        };
        let event = |body: Value| {
            Request::post("/p/events")
                .header("Token", &token)
                .body(Body::from(body.to_string()))
                .unwrap()
        };
        let form = |path: String, form: String| {
            Request::post(path)
                .header("content-type", "application/x-www-form-urlencoded")
                .header("x-requested-with", "fetch")
                .body(Body::from(form))
                .unwrap()
        };
        // What the printer gets with a report (answered at once, as it does), as text.
        let next = async |state: &str| {
            let (_, headers, body) = call(&app, report(state)).await;
            if let Some(id) = headers.get("command-id") {
                let id: u64 = id.to_str().unwrap().parse().unwrap();
                call(
                    &app,
                    event(json!({"event": "FINISHED", "command_id": id, "state": state})),
                )
                .await;
            }
            String::from_utf8(body).unwrap()
        };
        // Sends a file only to the stick and lets the printer fetch it to the end.
        let send = async |name: &str| {
            let (status, _, body) = call(
                &app,
                Request::post(format!("/api/files?name={name}"))
                    .body(Body::from(format!("G28 ; {name}\n")))
                    .unwrap(),
            )
            .await;
            assert_eq!(status, StatusCode::CREATED);
            let file = serde_json::from_slice::<Value>(&body).unwrap()["id"]
                .as_str()
                .unwrap()
                .to_owned();
            let (status, _, body) = call(
                &app,
                form(
                    format!("/machines/{mini}/usb/send"),
                    format!("file={file}&folder=/usb"),
                ),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
            // The stick looked at first (B5): listed without the file.
            let empty =
                json!({"path": "/usb", "type": "FOLDER", "read_only": false, "children": []});
            let (_, headers, body) = past_the_look(&app, &token, "IDLE", &empty).await;
            let download: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(download["command"], "START_CONNECT_DOWNLOAD");
            let id: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
            call(&app, event(json!({"event": "TRANSFER_INFO", "command_id": id, "state": "IDLE", "data": {}}))).await;
            call(&app, event(json!({"event": "TRANSFER_FINISHED", "state": "IDLE", "data": {"start_cmd_id": id}}))).await;
        };
        call(&app, report("IDLE")).await;

        // Done and idle: the preview is closed.
        send("Benchy.bgcode").await;
        assert_eq!(next("IDLE").await, "M604");
        assert_eq!(next("IDLE").await, "", "once");

        // Someone pressed Print on the printer meanwhile: no M604, not even once idle again.
        send("Cube.bgcode").await;
        assert_eq!(next("PRINTING").await, "");
        assert_eq!(next("IDLE").await, "");

        // A command of someone's waits: it goes first, then the M604 (never one before it).
        send("Box.bgcode").await;
        let space = store.default_space().await.unwrap().0;
        let link = store.link_of(space, &mini).await.unwrap();
        let queued =
            store
                .lock()
                .unwrap()
                .queue_command(link.as_deref(), &mini, "Fan", "M106 S255");
        assert!(queued.is_some());
        assert_eq!(next("IDLE").await, "M106 S255");
        assert_eq!(next("IDLE").await, "M604");

        // READY (the bed said clear) closes it too (owner, 2026-11-30: "ja, M604 ook in READY").
        send("Tube.bgcode").await;
        assert_eq!(next("READY").await, "M604");

        // Kept in the store, not in the hub's memory: a second hub on the same database (a
        // restart between the download and the report) still closes it.
        send("Cone.bgcode").await;
        let space = store.default_space().await.unwrap().0;
        assert!(
            crate::store::Store::for_test(&pool)
                .await
                .close_preview(space, &mini, None)
                .await
                .unwrap(),
            "in the store"
        );
        assert_eq!(next("IDLE").await, "M604");
        assert!(!store.close_preview(space, &mini, None).await.unwrap());

        // Nothing sent: nothing to close.
        assert_eq!(next("IDLE").await, "");

        // A print the printer runs itself (started from its stick): its file asked once
        // (SEND_JOB_INFO), and Stop reaches it.
        let printing = || {
            Request::post("/p/telemetry")
                .header("Token", &token)
                .body(Body::from(
                    r#"{"state":"PRINTING","job_id":29,"progress":5,"time_printing":752,"time_remaining":3540}"#,
                ))
                .unwrap()
        };
        let (_, headers, body) = call(&app, printing()).await;
        assert_eq!(
            serde_json::from_slice::<Value>(&body).unwrap(),
            json!({"command": "SEND_JOB_INFO", "kwargs": {"job_id": 29}})
        );
        let asked: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
        call(&app, event(json!({"event": "JOB_INFO", "command_id": asked, "job_id": 29, "state": "PRINTING", "data": {
            "display_name": "Benchy.bgcode", "path": "/usb/BENCHY~1.BGC"
        }}))).await;
        call(
            &app,
            event(json!({"event": "FINISHED", "command_id": asked, "state": "PRINTING"})),
        )
        .await;
        let (_, _, body) = call(&app, printing()).await;
        assert!(
            body.is_empty(),
            "asked once: {}",
            String::from_utf8_lossy(&body)
        );
        {
            let space = store.default_space().await.unwrap().0;
            let m = store.machine(space, &mini).await.unwrap().unwrap();
            assert_eq!(m.telemetry.unwrap().job.unwrap().file, "Benchy.bgcode");
        }
        let (status, _, body) = call(
            &app,
            form(format!("/machines/{mini}/job"), "action=stop".into()),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::NO_CONTENT,
            "{}",
            String::from_utf8_lossy(&body)
        );
        let (_, _, body) = call(&app, report("PRINTING")).await;
        assert_eq!(
            serde_json::from_slice::<Value>(&body).unwrap(),
            json!({"command": "STOP_PRINT"})
        );
    }

    /// Seen on the MINI (2026-11-08): a Benchy sent by us, then deleted (the printer names
    /// it by its short name, `3DBENC~1.BGC`); Send here kept saying it was there already.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_file_deleted_from_the_stick_goes_again(pool: sqlx::PgPool) {
        let store = crate::store::Store::for_test(&pool).await;
        let (space, mini, _) = store.add_test_machine("prusa/mini", None).await;
        let path = "/usb/3dbenchy.bgcode";
        store
            .add_file(
                space,
                "file-1",
                "3dbenchy.bgcode",
                1000,
                &crate::gcode::FileMeta::default(),
            )
            .await
            .unwrap();
        let sent = store
            .create_transfer(space, &mini, "file-1", 1000, path, None)
            .await
            .unwrap();
        store
            .set_transfer(space, &sent.iv, "finished", None, None)
            .await
            .unwrap();
        sqlx::query(
            "UPDATE printer_transfers SET created_at = created_at - interval '100 seconds' WHERE iv = $1",
        )
        .bind(&sent.iv)
        .execute(&pool)
        .await
        .unwrap();
        let listing = |names: &[(&str, &str)]| {
            json!({"children": names.iter().map(|(short, long)| json!({
                "name": short, "display_name": long, "type": "PRINT_FILE", "read_only": false
            })).collect::<Vec<_>>()})
        };
        let back_dated = async |seconds: i64| {
            sqlx::query(
                "UPDATE printer_files SET at = at - make_interval(secs => $2)
                 WHERE machine_id = $1 AND path = '/usb'",
            )
            .bind(&mini)
            .bind(seconds as f64)
            .execute(&pool)
            .await
            .unwrap();
        };

        // A listing from before the transfer does not have it yet: still there.
        store
            .set_printer_file(space, &mini, "/usb", &listing(&[]))
            .await
            .unwrap();
        back_dated(200).await;
        assert_eq!(
            still_on_stick(&store, space, &mini, "file-1", 1000)
                .await
                .unwrap()
                .as_deref(),
            Some(path)
        );
        // Listed after it (by its long name): there.
        store
            .set_printer_file(
                space,
                &mini,
                "/usb",
                &listing(&[("3DBENC~1.BGC", "3dbenchy.bgcode")]),
            )
            .await
            .unwrap();
        assert_eq!(
            still_on_stick(&store, space, &mini, "file-1", 1000)
                .await
                .unwrap()
                .as_deref(),
            Some(path)
        );
        // Gone from the next listing: not there, and the transfer no longer says so.
        store
            .set_printer_file(space, &mini, "/usb", &listing(&[]))
            .await
            .unwrap();
        assert_eq!(
            still_on_stick(&store, space, &mini, "file-1", 1000)
                .await
                .unwrap(),
            None
        );
        assert_eq!(
            store.on_stick(space, &mini, "file-1", 1000).await.unwrap(),
            None
        );
        assert!(
            store.sent_paths(space, &mini).await.unwrap().is_empty(),
            "its name is free again"
        );
    }
}
