use super::pg::Bypass;
use super::*;

/// The machine asking with a token, as its commands need it (read from Postgres before the lock).
#[derive(Debug, Clone)]
pub struct Caller {
    pub id: String,
    pub link: String,
    pub seen_seconds_ago: Option<i64>,
}

impl Store {
    /// The machine behind this token, if the token is known (a `Caller`).
    pub async fn caller(&self, token: &str) -> sqlx::Result<Option<Caller>> {
        Ok(self.machine_by_token(token).await?.map(|(m, _)| Caller {
            seen_seconds_ago: m.seen_seconds_ago,
            id: m.id,
            link: m.link,
        }))
    }

    /// How a machine of the space is reached (its `link`), or None when it is not in the space:
    /// what queueing a command for it needs.
    pub async fn link_of(&self, space: i64, machine: &str) -> sqlx::Result<Option<String>> {
        let mut tx = self.pg().space(space).await?;
        let link = sqlx::query_scalar!(
            "SELECT link FROM machines WHERE id = $1 AND space_id = $2",
            machine,
            space
        )
        .fetch_optional(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(link)
    }
}

/// A Marlin printer's settings kept as a backup (#150): what it answered `M503`, the lines as the
/// command's record holds them (not parsed, not changed).
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct SettingsBackup {
    /// The `M503` command's id.
    pub id: i64,
    /// When it was asked for (unix seconds).
    pub at: i64,
    pub by: String,
    pub lines: Vec<String>,
}

impl Store {
    /// The command `id` (an `M503` just queued) is a settings backup of the machine, asked for by
    /// `by` (#150).
    pub async fn mark_settings_backup(
        &self,
        space: i64,
        machine: &str,
        id: u32,
        by: &str,
    ) -> sqlx::Result<()> {
        let mut tx = self.pg().space(space).await?;
        sqlx::query(
            "INSERT INTO settings_backups (command_id, space_id, machine_id, requested_by)
             VALUES ($1, $2, $3, $4)",
        )
        .bind(i64::from(id))
        .bind(space)
        .bind(machine)
        .bind(by)
        .execute(&mut *tx)
        .await?;
        tx.commit().await
    }

    /// A machine's settings backups, newest first: only those whose command finished with an
    /// answer (one still waiting, refused or unanswered is none).
    pub async fn settings_backups(
        &self,
        space: i64,
        machine: &str,
    ) -> sqlx::Result<Vec<SettingsBackup>> {
        let mut tx = self.pg().space(space).await?;
        let rows = sqlx::query_as(
            "SELECT b.command_id AS id, unix_seconds(b.requested_at) AS at, b.requested_by AS by,
                    c.output AS lines
               FROM settings_backups b
               JOIN commands c ON c.id = b.command_id AND c.space_id = b.space_id
              WHERE b.space_id = $1 AND b.machine_id = $2 AND c.machine_id = b.machine_id
                AND c.state = 'finished' AND cardinality(c.output) > 0
              ORDER BY b.command_id DESC",
        )
        .bind(space)
        .bind(machine)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(rows)
    }

    /// One settings backup of the machine (its command's id), if it is one.
    pub async fn settings_backup(
        &self,
        space: i64,
        machine: &str,
        id: i64,
    ) -> sqlx::Result<Option<SettingsBackup>> {
        Ok(self
            .settings_backups(space, machine)
            .await?
            .into_iter()
            .find(|b| b.id == id))
    }

    /// Removes a settings backup: the mark only; the command's record stays. False when the
    /// machine has no such backup.
    pub async fn remove_settings_backup(
        &self,
        space: i64,
        machine: &str,
        id: i64,
    ) -> sqlx::Result<bool> {
        let mut tx = self.pg().space(space).await?;
        let removed = sqlx::query(
            "DELETE FROM settings_backups WHERE command_id = $1 AND space_id = $2 AND machine_id = $3",
        )
        .bind(id)
        .bind(space)
        .bind(machine)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        tx.commit().await?;
        Ok(removed > 0)
    }
}

/// What goes to the command records' writer ([`write_records`]), in order.
#[derive(Debug)]
pub(crate) enum Record {
    /// A command as it is now, of this machine.
    Write(String, Command),
    /// Answered once everything before it is stored ([`Store::commands_stored`]).
    Stored(tokio::sync::oneshot::Sender<()>),
}

/// Why a command open when the hub started is `Unknown` (our page's text).
pub const HUB_RESTARTED: &str =
    "the hub restarted before the machine answered: it was not sent again";

impl Store {
    /// Waits until every change of a command so far is in the database: a command is a row before
    /// it is sent (docs/archive/plans/hub-core-v2.md §2.5). What goes out does not change, only when.
    pub async fn commands_stored(&self) {
        let records = self.lock().unwrap().records.clone();
        let (done, stored) = tokio::sync::oneshot::channel();
        if records.is_some_and(|r| r.send(Record::Stored(done)).is_ok()) {
            let _ = stored.await;
        }
    }

    /// At start, before any machine is served (design processes.md, "Command sweep"; database.md
    /// allowlist #4): every command still open becomes `Unknown` and is never sent again; each
    /// machine's newest records are listed again; new ids go on above every stored one.
    pub async fn settle_open_commands(&self) -> sqlx::Result<u64> {
        let admin = self.pg().admin(Bypass::Writer);
        let settled = sqlx::query(
            "UPDATE commands SET state = 'unknown', reason = $1, changed_at = now(), settled_at = now()
              WHERE settled_at IS NULL",
        )
        .bind(HUB_RESTARTED)
        .execute(admin)
        .await?
        .rows_affected();
        let rows = self.records_to_list().await?;
        let mut legacy = self.lock().unwrap();
        for (machine, command) in rows {
            legacy.next_command = legacy.next_command.max(command.id);
            legacy.commands.entry(machine).or_default().push(command);
        }
        legacy.changed();
        Ok(settled)
    }

    /// Each machine's newest records, in the space it is in now (one moved leaves the old space's
    /// behind, as [`Legacy::moved_away`] does), oldest first.
    async fn records_to_list(&self) -> sqlx::Result<Vec<(String, Command)>> {
        let rows: Vec<RecordRow> = sqlx::query_as(
            "SELECT id, machine_id, label, body, json, background, requested_by, state, reason, output,
                    unix_seconds(changed_at) AS at, late_state, late_reason,
                    unix_seconds(late_at) AS late_at
               FROM (SELECT c.*, row_number() OVER (PARTITION BY c.machine_id ORDER BY c.id DESC) AS n
                       FROM commands c
                       JOIN machines m ON m.id = c.machine_id AND m.space_id = c.space_id) r
              WHERE n <= $1 ORDER BY id",
        )
        .bind(COMMANDS_KEPT as i64)
        .fetch_all(self.pg().admin(Bypass::Writer))
        .await?;
        Ok(rows.into_iter().map(RecordRow::into_command).collect())
    }
}

#[derive(sqlx::FromRow)]
struct RecordRow {
    id: i64,
    machine_id: String,
    label: String,
    body: String,
    json: bool,
    background: bool,
    requested_by: Option<String>,
    state: String,
    reason: Option<String>,
    output: Vec<String>,
    at: i64,
    late_state: Option<String>,
    late_reason: Option<String>,
    late_at: Option<i64>,
}

impl RecordRow {
    fn into_command(self) -> (String, Command) {
        let late = match (self.late_state.as_deref().and_then(state_of), self.late_at) {
            (Some(state), Some(at)) => Some((state, self.late_reason, at)),
            _ => None,
        };
        (
            self.machine_id,
            Command {
                id: self.id as u32,
                label: self.label,
                gcode: self.body,
                json: self.json,
                background: self.background,
                output: self.output,
                state: state_of(&self.state).unwrap_or(CommandState::Unknown),
                reason: self.reason,
                at: self.at,
                by: self.requested_by,
                late,
            },
        )
    }
}

const STATES: [CommandState; 6] = [
    CommandState::Queued,
    CommandState::Sent,
    CommandState::Accepted,
    CommandState::Finished,
    CommandState::Rejected,
    CommandState::Unknown,
];

fn state_name(state: CommandState) -> &'static str {
    match state {
        CommandState::Queued => "queued",
        CommandState::Sent => "sent",
        CommandState::Accepted => "accepted",
        CommandState::Finished => "finished",
        CommandState::Rejected => "rejected",
        CommandState::Unknown => "unknown",
    }
}

fn state_of(name: &str) -> Option<CommandState> {
    STATES.into_iter().find(|s| state_name(*s) == name)
}

/// The command records' writer: each change in its machine's space, in the order they came (the
/// machine's space found on the admin pool, allowlist #4). One that fails is logged; the hub goes on.
pub(crate) async fn write_records(
    pg: pg::Pg,
    mut records: tokio::sync::mpsc::UnboundedReceiver<Record>,
) {
    while let Some(record) = records.recv().await {
        match record {
            Record::Stored(done) => {
                let _ = done.send(());
            }
            Record::Write(machine, command) => {
                if let Err(error) = write_record(&pg, &machine, &command).await {
                    eprintln!("command {} on {machine} not stored: {error}", command.id);
                }
            }
        }
    }
}

async fn write_record(pg: &pg::Pg, machine: &str, c: &Command) -> sqlx::Result<()> {
    let space: Option<Option<i64>> =
        sqlx::query_scalar("SELECT space_id FROM machines WHERE id = $1")
            .bind(machine)
            .fetch_optional(pg.admin(Bypass::Writer))
            .await?;
    let Some(space) = space.flatten() else {
        return Ok(());
    };
    let settled = matches!(
        c.state,
        CommandState::Finished | CommandState::Rejected | CommandState::Unknown
    );
    let mut tx = pg.space(space).await?;
    sqlx::query(
        "INSERT INTO commands (id, space_id, machine_id, label, body, json, background, requested_by,
                               state, reason, output, changed_at, settled_at,
                               late_state, late_reason, late_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, at_unix($12),
                 CASE WHEN $13 THEN at_unix($12) END, $14, $15, at_unix($16))
         ON CONFLICT (id) DO UPDATE SET requested_by = EXCLUDED.requested_by,
             state = EXCLUDED.state, reason = EXCLUDED.reason, output = EXCLUDED.output,
             changed_at = EXCLUDED.changed_at,
             settled_at = COALESCE(commands.settled_at, EXCLUDED.settled_at),
             late_state = EXCLUDED.late_state, late_reason = EXCLUDED.late_reason,
             late_at = EXCLUDED.late_at",
    )
    .bind(i64::from(c.id))
    .bind(space)
    .bind(machine)
    .bind(&c.label)
    .bind(&c.gcode)
    .bind(c.json)
    .bind(c.background)
    .bind(&c.by)
    .bind(state_name(c.state))
    .bind(&c.reason)
    .bind(&c.output)
    .bind(c.at)
    .bind(settled)
    .bind(c.late.as_ref().map(|l| state_name(l.0)))
    .bind(c.late.as_ref().and_then(|l| l.1.clone()))
    .bind(c.late.as_ref().map(|l| l.2))
    .execute(&mut *tx)
    .await?;
    tx.commit().await
}

impl Legacy {
    /// A command as it is now goes to be stored ([`write_records`]).
    fn record(&self, machine: &str, command: &Command) {
        if let Some(records) = &self.records {
            let _ = records.send(Record::Write(machine.to_owned(), command.clone()));
        }
    }

    /// The owner gives a machine a command: its id, or None when the machine is not in
    /// the space (`link` None, [`Store::link_of`]) or cannot take commands (yet: only printers on
    /// built-in Prusa Connect).
    pub fn queue_command(
        &mut self,
        link: Option<&str>,
        machine: &str,
        label: &str,
        gcode: &str,
    ) -> Option<u32> {
        if link.is_none_or(|link| !takes_commands(link)) {
            return None;
        }
        self.next_command = self.next_command.wrapping_add(1);
        let id = self.next_command;
        let commands = self.commands.entry(machine.to_owned()).or_default();
        commands.push(Command {
            id,
            label: label.to_owned(),
            gcode: gcode.to_owned(),
            json: false,
            background: false,
            output: Vec::new(),
            state: CommandState::Queued,
            reason: None,
            at: now(),
            by: None,
            late: None,
        });
        let pushed = commands.last().cloned().expect("just pushed");
        trim(commands);
        self.record(machine, &pushed);
        self.changed();
        Some(id)
    }

    /// The next command for the machine asking ([`Store::caller`]), once the one before is
    /// done: one at a time, as a printer takes them.
    pub fn next_command(&mut self, caller: Option<&Caller>) -> Option<(u32, String)> {
        self.next_command_of_any_kind(caller)
            .map(|(id, body, _)| (id, body))
    }

    /// A command of Prusa Connect's for a printer on its built-in Connect (its id): queued
    /// like G-code, sent as JSON (`SEND_FILE_INFO`, `START_PRINT`, `START_CONNECT_DOWNLOAD`).
    pub fn queue_connect_command(
        &mut self,
        link: Option<&str>,
        machine: &str,
        label: &str,
        command: &serde_json::Value,
        background: bool,
    ) -> Option<u32> {
        if link != Some("prusa-connect") {
            return None;
        }
        let body = command.to_string();
        // The hub's own reading (a folder, a file's picture) once: asked again while the
        // same is still waiting or on its way, it is not queued twice.
        if background
            && let Some(same) = self.commands.get(machine).and_then(|commands| {
                commands.iter().find(|c| {
                    c.gcode == body
                        && matches!(
                            c.state,
                            CommandState::Queued | CommandState::Sent | CommandState::Accepted
                        )
                })
            })
        {
            return Some(same.id);
        }
        self.next_command = self.next_command.wrapping_add(1);
        let id = self.next_command;
        let commands = self.commands.entry(machine.to_owned()).or_default();
        commands.push(Command {
            id,
            label: label.to_owned(),
            gcode: body,
            json: true,
            background,
            output: Vec::new(),
            state: CommandState::Queued,
            reason: None,
            at: now(),
            by: None,
            late: None,
        });
        let pushed = commands.last().cloned().expect("just pushed");
        trim(commands);
        self.record(machine, &pushed);
        self.changed();
        Some(id)
    }

    /// Notes who asked for a command (shown with it on the Access tab).
    pub fn command_by(&mut self, machine: &str, id: u32, by: &str) {
        if let Some(command) = self
            .commands
            .get_mut(machine)
            .and_then(|commands| commands.iter_mut().find(|c| c.id == id))
        {
            command.by = Some(by.to_owned());
            let command = command.clone();
            self.record(machine, &command);
        }
    }

    /// The commands of a machine still open (waiting, sent or taken on): what they send.
    pub fn open_commands(&self, machine: &str) -> Vec<String> {
        self.commands
            .get(machine)
            .into_iter()
            .flatten()
            .filter(|c| {
                matches!(
                    c.state,
                    CommandState::Queued | CommandState::Sent | CommandState::Accepted
                )
            })
            .map(|c| c.gcode.clone())
            .collect()
    }

    /// A command given to the machine asking, by its id: what it sent (G-code or Connect's JSON).
    pub fn command_text(&self, caller: Option<&Caller>, id: u32) -> Option<String> {
        let caller = caller?;
        self.commands
            .get(&caller.id)
            .and_then(|commands| commands.iter().find(|c| c.id == id))
            .map(|c| c.gcode.clone())
    }

    /// The paths on a printer's stick with a Connect command for them still open (waiting,
    /// sent or taken on), with the command's name (`DELETE_FILE`, ...).
    pub fn open_path_commands(&self, machine: &str) -> Vec<(String, String)> {
        self.commands
            .get(machine)
            .into_iter()
            .flatten()
            .filter(|c| {
                c.json
                    && matches!(
                        c.state,
                        CommandState::Queued | CommandState::Sent | CommandState::Accepted
                    )
            })
            .filter_map(|c| {
                let body: serde_json::Value = serde_json::from_str(&c.gcode).ok()?;
                Some((
                    body["kwargs"]["path"].as_str()?.to_owned(),
                    body["command"].as_str()?.to_owned(),
                ))
            })
            .collect()
    }

    /// A test says when the machine's commands last changed.
    #[cfg(test)]
    pub fn set_commands_at(&mut self, machine: &str, at: i64) {
        for c in self.commands.get_mut(machine).unwrap() {
            c.at = at;
        }
    }

    /// Part 7 (ours): a door controller's socket went, so its `OPEN_LOCK`s still waiting leave the
    /// queue; they must not open a lock on the next attach, when nobody may stand there.
    pub(crate) fn drop_waiting_open_locks(&mut self, machine: &str) {
        let mut any = false;
        for c in self
            .commands
            .entry(machine.to_owned())
            .or_default()
            .iter_mut()
        {
            let open_lock = c.json
                && serde_json::from_str::<serde_json::Value>(&c.gcode)
                    .is_ok_and(|v| v["command"] == "OPEN_LOCK");
            if open_lock && c.state == CommandState::Queued {
                c.state = CommandState::Rejected;
                c.reason = Some(LINK_GONE.to_owned());
                c.at = now();
                any = true;
                if let Some(records) = &self.records {
                    let _ = records.send(Record::Write(machine.to_owned(), c.clone()));
                }
            }
        }
        if any {
            self.changed();
        }
    }

    /// K18 (b) for a printer on the built-in Prusa Connect (link `prusa-connect`), which has no
    /// 120 s: a command stays pending until Buddy answers it. Not seen for longer than
    /// `ONLINE_SECONDS`: its Sent and Accepted commands fail with "the printer was gone" (ours).
    pub fn fail_commands_of_gone_printer(&mut self, caller: Option<&Caller>) {
        let Some(caller) = caller.filter(|c| c.link == "prusa-connect") else {
            return;
        };
        self.fail_pending_of_gone(caller, PRINTER_GONE)
    }

    fn fail_pending_of_gone(&mut self, caller: &Caller, reason: &str) {
        if self.attached.contains_key(&caller.id)
            || caller.seen_seconds_ago.is_none_or(|s| s <= ONLINE_SECONDS)
        {
            return;
        }
        let mut any = false;
        for c in self
            .commands
            .entry(caller.id.clone())
            .or_default()
            .iter_mut()
            .filter(|c| matches!(c.state, CommandState::Sent | CommandState::Accepted))
        {
            c.state = CommandState::Rejected;
            c.reason = Some(reason.to_owned());
            c.at = now();
            any = true;
            if let Some(records) = &self.records {
                let _ = records.send(Record::Write(caller.id.clone(), c.clone()));
            }
        }
        if any {
            self.changed();
        }
    }

    /// The next command, with whether it is a Connect (JSON) command.
    /// A printer on Prusa Connect linked again over a new socket: a command it was sent and
    /// never answered goes again, with the same id (owner, 2026-11-24: "ja, opnieuw sturen met
    /// hetzelfde nummer"). Buddy is made for that (`planner.cpp:1093-1111`): the command it is
    /// still carrying out it accepts again, the last one it carried out it refuses ("Won't execute
    /// the same command multiple times"), one it never got it carries out. A command it accepted
    /// stays as it is: it got there.
    pub(crate) fn send_unanswered_again(&mut self, machine: &str) {
        let mut again = false;
        for c in self.commands.get_mut(machine).into_iter().flatten() {
            if c.state == CommandState::Sent {
                c.state = CommandState::Queued;
                again = true;
                if let Some(records) = &self.records {
                    let _ = records.send(Record::Write(machine.to_owned(), c.clone()));
                }
            }
        }
        if again {
            self.changed();
        }
    }

    pub fn next_command_of_any_kind(
        &mut self,
        caller: Option<&Caller>,
    ) -> Option<(u32, String, bool)> {
        let caller = caller?;
        let prusa_connect = caller.link == "prusa-connect";
        let commands = self.commands.get_mut(&caller.id)?;
        let now = now();
        for busy in commands
            .iter_mut()
            .filter(|c| matches!(c.state, CommandState::Sent | CommandState::Accepted))
        {
            // Buddy has no time for a command: it stays pending until it answers
            // (Buddy has no time limit for a command; while one runs it answers the next with REJECTED "Processing other command", planner.cpp:661-663); only the printer being gone ends it (`fail_commands_of_gone_printer`).
            if prusa_connect || now - busy.at < COMMAND_SECONDS {
                return None;
            }
            busy.state = CommandState::Rejected;
            busy.reason = Some("no answer from the machine".to_owned());
            if let Some(records) = &self.records {
                let _ = records.send(Record::Write(caller.id.clone(), busy.clone()));
            }
        }
        // Someone's commands before the hub's own (reading a USB stick in the background).
        let at = commands
            .iter()
            .position(|c| c.state == CommandState::Queued && !c.background)
            .or_else(|| {
                commands
                    .iter()
                    .position(|c| c.state == CommandState::Queued)
            });
        let next = at.map(|i| &mut commands[i]).map(|c| {
            c.state = CommandState::Sent;
            c.at = now;
            if let Some(records) = &self.records {
                let _ = records.send(Record::Write(caller.id.clone(), c.clone()));
            }
            (c.id, c.gcode.clone(), c.json)
        });
        if next.is_some() {
            self.changed();
        }
        next
    }

    /// The printer says in its telemetry it is still carrying out this command (Buddy sends
    /// the `command_id` of G-code running in the background): not "no answer" while it does.
    pub fn command_still_running(&mut self, caller: Option<&Caller>, id: u32) {
        let Some(caller) = caller else {
            return;
        };
        if let Some(command) = self.commands.get_mut(&caller.id).and_then(|commands| {
            commands.iter_mut().find(|c| {
                c.id == id && matches!(c.state, CommandState::Sent | CommandState::Accepted)
            })
        }) {
            let changed = command.state != CommandState::Accepted;
            command.state = CommandState::Accepted;
            command.at = now();
            // Stored when its state changes, not on each report that names it.
            if changed && let Some(records) = &self.records {
                let _ = records.send(Record::Write(caller.id.clone(), command.clone()));
            }
        }
    }

    /// The machine tells how a command went.
    pub fn command_went(
        &mut self,
        caller: Option<&Caller>,
        id: u32,
        state: CommandState,
        reason: Option<String>,
        output: Vec<String>,
    ) {
        let Some(caller) = caller else {
            return;
        };
        let machine = caller.id.clone();
        if let Some(command) = self
            .commands
            .get_mut(&machine)
            .and_then(|commands| commands.iter_mut().find(|c| c.id == id))
        {
            // Open when the hub restarted: what comes now is kept as a late result, shown and
            // never acted on; the record stays `Unknown` (design flows.md §2).
            if command.state == CommandState::Unknown {
                println!("command {} on {machine}: late {state:?}", command.label);
                command.late = Some((state, reason, now()));
                if let Some(records) = &self.records {
                    let _ = records.send(Record::Write(machine.clone(), command.clone()));
                }
                self.changed();
                return;
            }
            // In the hub's log: how each command ended (the reason a machine gave).
            println!(
                "command {} on {machine}: {state:?}{}",
                command.label,
                reason
                    .as_deref()
                    .map(|r| format!(" ({r})"))
                    .unwrap_or_default()
            );
            command.state = state;
            command.reason = reason;
            command.output.extend(output);
            let excess = command.output.len().saturating_sub(OUTPUT_KEPT);
            command.output.drain(..excess);
            command.at = now();
            if let Some(records) = &self.records {
                let _ = records.send(Record::Write(machine.clone(), command.clone()));
            }
            self.changed();
        }
    }

    /// A machine's command's state, while it is listed.
    pub(crate) fn command_state(&self, machine: &str, id: u32) -> Option<CommandState> {
        self.commands
            .get(machine)?
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.state)
    }

    /// What a machine's command was asked as ("Probe the bed"), while it is listed; none once it is
    /// `Unknown` (a late answer is not acted on).
    pub(crate) fn command_label(&self, machine: &str, id: u32) -> Option<&str> {
        self.commands
            .get(machine)?
            .iter()
            .find(|c| c.id == id && c.state != CommandState::Unknown)
            .map(|c| c.label.as_str())
    }

    /// HS7b: the file a laser last framed completely, since its last Set origin (none after one).
    pub fn laser_framed_file(&self, machine: &str) -> Option<&str> {
        self.laser_framed.get(machine).map(String::as_str)
    }

    /// HS7b: whether a Set origin was done on this laser since the hub started (its place on the
    /// bed is then not known to the hub: Start burn asks the person to confirm, as LaserFoundry does).
    pub fn laser_origin_was_set(&self, machine: &str) -> bool {
        self.laser_origin_set.contains(machine)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #17's restart test: a command still open when the hub restarts becomes outcome unknown and
    /// is not sent again; one that finished stays finished; an answer that comes later is kept as
    /// late and changes nothing.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn an_open_command_is_unknown_after_a_restart_and_not_sent_again(pool: sqlx::PgPool) {
        let before = Store::for_test(&pool).await;
        let space = before.default_space().await.unwrap().0;
        let machine = before
            .add_virtual(space, crate::profiles::find("prusa/mk3s").unwrap())
            .await
            .unwrap();
        let caller = Caller {
            id: machine.clone(),
            link: "virtual".to_owned(),
            seen_seconds_ago: Some(0),
        };
        let (done, open) = {
            let mut legacy = before.lock().unwrap();
            let done = legacy
                .queue_command(Some("virtual"), &machine, "Home", "G28")
                .unwrap();
            let open = legacy
                .queue_command(Some("virtual"), &machine, "Fan", "M106 S255")
                .unwrap();
            assert_eq!(legacy.next_command(Some(&caller)).unwrap().0, done);
            legacy.command_went(
                Some(&caller),
                done,
                CommandState::Finished,
                None,
                Vec::new(),
            );
            assert_eq!(legacy.next_command(Some(&caller)).unwrap().0, open);
            (done, open)
        };
        before.commands_stored().await;
        drop(before);

        // The hub starts again on the same database.
        let after = Store::for_test(&pool).await;
        assert_eq!(after.settle_open_commands().await.unwrap(), 1);
        let admin = after.pg().admin_in_tests().clone();
        let row = |id: u32| {
            let admin = admin.clone();
            async move {
                sqlx::query_as::<_, (String, bool, Option<String>)>(
                    "SELECT state, settled_at IS NOT NULL, late_state FROM commands WHERE id = $1",
                )
                .bind(i64::from(id))
                .fetch_one(&admin)
                .await
                .unwrap()
            }
        };
        assert_eq!(row(open).await, ("unknown".to_owned(), true, None));
        assert_eq!(row(done).await, ("finished".to_owned(), true, None));
        assert_eq!(
            after.lock().unwrap().next_command(Some(&caller)),
            None,
            "nothing is sent again"
        );
        let listed = after.machines(space).await.unwrap()[0].commands.clone();
        assert_eq!(
            listed.iter().map(|c| (c.id, c.state)).collect::<Vec<_>>(),
            [
                (open, CommandState::Unknown),
                (done, CommandState::Finished)
            ]
        );

        // The machine answers the open one after all: kept as late, still unknown, not acted on.
        after.lock().unwrap().command_went(
            Some(&caller),
            open,
            CommandState::Finished,
            None,
            Vec::new(),
        );
        after.commands_stored().await;
        assert_eq!(
            row(open).await,
            ("unknown".to_owned(), true, Some("finished".to_owned()))
        );
        // A new command gets an id above every stored one.
        let next = after
            .lock()
            .unwrap()
            .queue_command(Some("virtual"), &machine, "Home", "G28")
            .unwrap();
        assert!(next > open);
    }

    /// #150: a finished `M503` marked a backup is listed with its lines as the printer said them;
    /// another command, and a marked one that did not finish, are not; removing one leaves the
    /// command's record.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_finished_m503_is_a_settings_backup_and_other_commands_are_not(pool: sqlx::PgPool) {
        let store = Store::for_test(&pool).await;
        let (space, machine, _) = store.add_test_machine("prusa/mk3s", None).await;
        let caller = Caller {
            id: machine.clone(),
            link: "virtual".to_owned(),
            seen_seconds_ago: Some(0),
        };
        let said = vec![
            "echo:; Steps per unit:".to_owned(),
            "echo: M92 X80.00 Y80.00 Z400.00 E415.00".to_owned(),
            "ok".to_owned(),
        ];
        let (backup, other, refused) = {
            let mut legacy = store.lock().unwrap();
            let mut queue = |label: &str, gcode: &str| {
                legacy
                    .queue_command(Some("virtual"), &machine, label, gcode)
                    .unwrap()
            };
            let ids = (
                queue("M503", "M503"),
                queue("M115", "M115"),
                queue("M503", "M503"),
            );
            let went = |legacy: &mut Legacy, id, state| {
                assert_eq!(legacy.next_command(Some(&caller)).unwrap().0, id);
                legacy.command_went(Some(&caller), id, state, None, said.clone());
            };
            went(&mut legacy, ids.0, CommandState::Finished);
            went(&mut legacy, ids.1, CommandState::Finished);
            went(&mut legacy, ids.2, CommandState::Rejected);
            ids
        };
        store
            .mark_settings_backup(space, &machine, backup, "ada")
            .await
            .unwrap();
        store
            .mark_settings_backup(space, &machine, refused, "ada")
            .await
            .unwrap();
        store.commands_stored().await;

        let listed = store.settings_backups(space, &machine).await.unwrap();
        assert_eq!(
            listed
                .iter()
                .map(|b| (b.id, b.by.as_str(), b.lines.clone()))
                .collect::<Vec<_>>(),
            [(i64::from(backup), "ada", said.clone())]
        );
        assert_eq!(
            store
                .settings_backup(space, &machine, i64::from(other))
                .await
                .unwrap(),
            None,
            "another command is no backup"
        );

        assert!(
            store
                .remove_settings_backup(space, &machine, i64::from(backup))
                .await
                .unwrap()
        );
        assert!(
            store
                .settings_backups(space, &machine)
                .await
                .unwrap()
                .is_empty()
        );
        let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM commands WHERE id = $1")
            .bind(i64::from(backup))
            .fetch_one(store.pg().admin_in_tests())
            .await
            .unwrap();
        assert_eq!(kept, 1, "the command's record stays");
    }
}
