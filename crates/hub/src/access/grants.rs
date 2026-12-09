//! Permissions on machines, on Postgres (`access/migrations/`): grants per machine, machine groups with
//! their machines and grants, and requests for permission. Moved from crate::access's SQLite queries (#15,
//! lane 2); each runs in its space's transaction ([`crate::store::pg::Pg::space`]).
//!
//! Where a list shows a machine's name or needs it to be of the space, the space's machines are read with
//! it ([`Store::machine_modes`]); rows whose machine is not in the space are left out, as the joins on
//! SQLite left them out.

use super::actions::{Actions, DAMAGING, grant_level, level_actions};
use super::{AskedFor, Grant, Group, Level};
use crate::store::{BoxError, Store, now};
use std::collections::HashMap;

/// A person's device actions in one space, by machine, from `device_access` (docs/design/authz.md, "The
/// materialised table"). Read before the SQLite lock ([`Store::grants_of`]) and handed to
/// [`crate::store::Legacy::may`] and [`crate::store::Legacy::machine_level`].
///
/// With them, the space's machines and who may use each (`MachineMode`): a machine not among them is not
/// of the space.
#[derive(Debug, Clone, Default)]
pub struct Grants {
    actions: HashMap<String, super::actions::Actions>,
    modes: HashMap<String, MachineMode>,
    /// The room cameras the person holds `device.view` on by a grant (OQ-17 (b)).
    #[cfg_attr(not(feature = "cameras"), allow(dead_code))]
    cameras: std::collections::HashSet<i64>,
}

impl Grants {
    /// Whether a live grant gives the person `device.view` on this camera.
    #[cfg_attr(not(feature = "cameras"), allow(dead_code))]
    pub(crate) fn sees_camera(&self, camera: i64) -> bool {
        self.cameras.contains(&camera)
    }

    /// The person's device actions on a machine; none when they hold none there.
    pub(crate) fn actions(&self, machine: &str) -> super::actions::Actions {
        self.actions.get(machine).copied().unwrap_or(0)
    }

    /// The ids of the space's machines.
    pub(crate) fn machine_ids(&self) -> impl Iterator<Item = &String> {
        self.modes.keys()
    }

    /// A machine of the space: its name, kind and who may use it.
    pub(crate) fn machine(&self, machine: &str) -> Option<&MachineMode> {
        self.modes.get(machine)
    }
}

/// A machine of a space as the access rules read it: its name, kind (as kept: JSON, `"fdm"`) and who may
/// use it (`induction_required` 0: every member; 1: with permission; 2: with training).
#[derive(Debug, Clone)]
pub struct MachineMode {
    pub name: String,
    pub kind: String,
    pub induction_required: i32,
}

/// A permission as the Members tab's window sets it: given (level, until, note) or taken away (`None`).
pub type Given = Option<(Level, Option<i64>, String)>;

/// SQLite's `COLLATE NOCASE` order: ASCII letters folded, bytes compared.
fn nocase(text: &str) -> Vec<u8> {
    text.as_bytes().to_ascii_lowercase()
}

impl Store {
    /// Someone's device actions on the machines of their space (see [`Grants`]); the space's rows are
    /// rebuilt first when a grant expired since their last rebuild (`device_access_fresh`).
    pub async fn grants_of(&self, access: &super::Access) -> sqlx::Result<Grants> {
        let modes = self.machine_modes(access.space).await?;
        let mut tx = self.pg().space(access.space).await?;
        sqlx::query("SELECT device_access_fresh()")
            .execute(&mut *tx)
            .await?;
        let rows: Vec<(String, i64)> = sqlx::query_as(
            "SELECT machine_id, actions FROM device_access WHERE space_id = $1 AND user_id = $2",
        )
        .bind(access.space)
        .bind(access.user_id)
        .fetch_all(&mut *tx)
        .await?;
        let cameras = sqlx::query_scalar!(
            r#"SELECT camera_id AS "camera_id!" FROM action_grants
               WHERE space_id = $1 AND user_id = $2 AND camera_id IS NOT NULL AND actions & $3 <> 0
                 AND (expires_at IS NULL OR expires_at > now())"#,
            access.space,
            access.user_id,
            super::actions::DEVICE_VIEW
        )
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Grants {
            actions: rows.into_iter().collect(),
            modes,
            cameras: cameras.into_iter().collect(),
        })
    }

    /// [`Store::grants_of`]: every level reads `device_access`.
    pub async fn grants_for(&self, access: &super::Access, _need: Level) -> sqlx::Result<Grants> {
        self.grants_of(access).await
    }

    /// The machines of a space, by id, as the access rules read them.
    pub async fn machine_modes(&self, space: i64) -> sqlx::Result<HashMap<String, MachineMode>> {
        let mut tx = self.pg().space(space).await?;
        let rows = sqlx::query!(
            "SELECT id, name, kind, induction_required FROM machines WHERE space_id = $1",
            space
        )
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(rows
            .into_iter()
            .map(|r| {
                (
                    r.id,
                    MachineMode {
                        name: r.name,
                        kind: r.kind,
                        induction_required: r.induction_required,
                    },
                )
            })
            .collect())
    }

    /// A machine's name in the space (the audit log's names).
    pub(crate) async fn machine_name(
        &self,
        space: i64,
        machine: &str,
    ) -> sqlx::Result<Option<String>> {
        let mut tx = self.pg().space(space).await?;
        let name = sqlx::query_scalar!("SELECT name FROM machines WHERE id = $1", machine)
            .fetch_optional(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(name)
    }

    /// Who has permission on a machine of the space, by name.
    pub async fn grants(&self, space: i64, machine: &str) -> sqlx::Result<Vec<Grant>> {
        let mut tx = self.pg().space(space).await?;
        let rows = sqlx::query!(
            r#"SELECT g.user_id, u.display_name, g.actions, b.display_name AS "by?",
                   unix_seconds(g.granted_at) AS "granted_at!", unix_seconds(g.expires_at) AS expires_at, g.note
               FROM action_grants g JOIN users u ON u.id = g.user_id
               LEFT JOIN users b ON b.id = g.granted_by
               WHERE g.space_id = $1 AND g.machine_id = $2"#,
            space,
            machine
        )
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        let mut grants: Vec<Grant> = rows
            .into_iter()
            .map(|r| Grant {
                user_id: r.user_id,
                display_name: r.display_name,
                level: grant_level(r.actions),
                actions: r.actions,
                by: r.by,
                granted_at: r.granted_at,
                expires_at: r.expires_at,
                note: r.note,
            })
            .collect();
        // `ORDER BY u.display_name COLLATE NOCASE`; ties by user (the primary key's order).
        grants.sort_by_key(|g| (nocase(&g.display_name), g.user_id));
        Ok(grants)
    }

    /// Gives a member of the space permission on a machine of it (or changes it).
    pub async fn set_grant(
        &self,
        space: i64,
        machine: &str,
        user: i64,
        level: Level,
        by: i64,
        expires_at: Option<i64>,
    ) -> sqlx::Result<()> {
        let mut tx = self.pg().space(space).await?;
        Self::set_grant_in(&mut tx, space, machine, user, level, by, expires_at, None).await?;
        tx.commit().await
    }

    /// `note`: `None` keeps the grant's note, an empty one clears it.
    #[allow(clippy::too_many_arguments)]
    async fn set_grant_in(
        tx: &mut sqlx::Transaction<'static, sqlx::Postgres>,
        space: i64,
        machine: &str,
        user: i64,
        level: Level,
        by: i64,
        expires_at: Option<i64>,
        note: Option<&str>,
    ) -> sqlx::Result<()> {
        sqlx::query!(
            "INSERT INTO action_grants (space_id, machine_id, user_id, actions, granted_by, granted_at, expires_at, note)
             VALUES ($1, $2, $3, $4, $5, at_unix($6), at_unix($7), NULLIF($8, ''))
             ON CONFLICT (machine_id, user_id) WHERE machine_id IS NOT NULL DO UPDATE
                 SET actions = excluded.actions | (action_grants.actions & $9), granted_by = excluded.granted_by, granted_at = excluded.granted_at,
                 expires_at = excluded.expires_at,
                 note = CASE WHEN $8::text IS NULL THEN action_grants.note ELSE excluded.note END",
            space,
            machine,
            user,
            level_actions(level),
            by,
            now(),
            expires_at,
            note,
            DAMAGING
        )
        .execute(&mut **tx)
        .await?;
        Ok(())
    }

    /// The damaging actions given by name to `user` (#314), per machine: each machine's set replaces the
    /// one it had; the rest of a grant stays, and a grant left with nothing goes.
    async fn set_by_name_in(
        tx: &mut sqlx::Transaction<'static, sqlx::Postgres>,
        space: i64,
        user: i64,
        by: i64,
        named: &[(String, Actions)],
    ) -> sqlx::Result<()> {
        for (machine, bits) in named {
            sqlx::query!(
                "INSERT INTO action_grants (space_id, machine_id, user_id, actions, granted_by, granted_at)
                 VALUES ($1, $2, $3, $4, $5, at_unix($6))
                 ON CONFLICT (machine_id, user_id) WHERE machine_id IS NOT NULL DO UPDATE
                     SET actions = (action_grants.actions & ~$7::bigint) | excluded.actions",
                space,
                machine,
                user,
                bits & DAMAGING,
                by,
                now(),
                DAMAGING
            )
            .execute(&mut **tx)
            .await?;
        }
        sqlx::query!(
            "DELETE FROM action_grants WHERE space_id = $1 AND user_id = $2 AND actions = 0",
            space,
            user
        )
        .execute(&mut **tx)
        .await?;
        Ok(())
    }

    pub async fn remove_grant(&self, space: i64, machine: &str, user: i64) -> sqlx::Result<bool> {
        let mut tx = self.pg().space(space).await?;
        let n = Self::remove_grant_in(&mut tx, space, machine, user).await?;
        tx.commit().await?;
        Ok(n)
    }

    async fn remove_grant_in(
        tx: &mut sqlx::Transaction<'static, sqlx::Postgres>,
        space: i64,
        machine: &str,
        user: i64,
    ) -> sqlx::Result<bool> {
        // What was given by name stays (#314); a grant left with nothing goes.
        let kept = sqlx::query!(
            "UPDATE action_grants SET actions = actions & $4
              WHERE space_id = $1 AND machine_id = $2 AND user_id = $3 AND actions & $4 <> 0
                AND actions & ~$4::bigint <> 0",
            space,
            machine,
            user,
            DAMAGING
        )
        .execute(&mut **tx)
        .await?
        .rows_affected();
        let gone = sqlx::query!(
            "DELETE FROM action_grants WHERE space_id = $1 AND machine_id = $2 AND user_id = $3
                AND actions & $4 = 0",
            space,
            machine,
            user,
            DAMAGING
        )
        .execute(&mut **tx)
        .await?
        .rows_affected();
        Ok(kept + gone > 0)
    }

    /// Someone's permissions at once (the Members tab's window): per group and per machine, `Some((level,
    /// until))` given, `None` taken away; then the damaging actions given by name, per machine (`named`);
    /// in one transaction.
    pub async fn set_permissions(
        &self,
        space: i64,
        user: i64,
        by: i64,
        groups: &[(i64, Given)],
        machines: &[(String, Given)],
        named: &[(String, Actions)],
    ) -> sqlx::Result<()> {
        let mut tx = self.pg().space(space).await?;
        for (group, given) in groups {
            match given {
                Some((level, until, note)) => {
                    Self::set_group_grant_in(
                        &mut tx,
                        space,
                        *group,
                        user,
                        *level,
                        by,
                        *until,
                        Some(note),
                    )
                    .await?
                }
                None => {
                    Self::remove_group_grant_in(&mut tx, space, *group, user).await?;
                }
            }
        }
        for (machine, given) in machines {
            match given {
                Some((level, until, note)) => {
                    Self::set_grant_in(
                        &mut tx,
                        space,
                        machine,
                        user,
                        *level,
                        by,
                        *until,
                        Some(note),
                    )
                    .await?
                }
                None => {
                    Self::remove_grant_in(&mut tx, space, machine, user).await?;
                }
            }
        }
        Self::set_by_name_in(&mut tx, space, user, by, named).await?;
        tx.commit().await
    }

    /// Someone's permissions in these spaces go (they left them); in the caller's transaction.
    pub(crate) async fn remove_grants_of_in(
        tx: &mut sqlx::Transaction<'static, sqlx::Postgres>,
        user: i64,
        spaces: &[i64],
    ) -> sqlx::Result<()> {
        sqlx::query!(
            "DELETE FROM action_grants WHERE space_id = ANY($1) AND user_id = $2",
            spaces,
            user
        )
        .execute(&mut **tx)
        .await?;
        Ok(())
    }

    // ---- machine groups ----------------------------------------------------------------------------

    /// The machine groups of a space, with their machines and who has permission on them.
    pub async fn groups(&self, space: i64) -> Result<Vec<Group>, BoxError> {
        let mut tx = self.pg().space(space).await?;
        let heads = sqlx::query!(
            "SELECT id, name FROM machine_groups WHERE space_id = $1",
            space
        )
        .fetch_all(&mut *tx)
        .await?;
        let members = sqlx::query!(
            "SELECT group_id, machine_id FROM machine_group_members WHERE space_id = $1",
            space
        )
        .fetch_all(&mut *tx)
        .await?;
        let grants = sqlx::query!(
            r#"SELECT g.group_id AS "group_id!", g.user_id, u.display_name, g.actions, b.display_name AS "by?",
                   unix_seconds(g.granted_at) AS "granted_at!", unix_seconds(g.expires_at) AS expires_at, g.note
               FROM action_grants g JOIN users u ON u.id = g.user_id
               LEFT JOIN users b ON b.id = g.granted_by
               WHERE g.space_id = $1 AND g.group_id IS NOT NULL"#,
            space
        )
        .fetch_all(&mut *tx)
        .await?;
        let locks: Vec<(i64, String, i32)> = sqlx::query_as(
            "SELECT group_id, machine_id, lock_no FROM group_locks WHERE space_id = $1",
        )
        .bind(space)
        .fetch_all(&mut *tx)
        .await?;
        // Item 5 (docs/notes/hub-extras.md): the groups whose jobs need approval.
        let approval: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM machine_groups WHERE space_id = $1 AND jobs_need_approval",
        )
        .bind(space)
        .fetch_all(&mut *tx)
        .await?;
        // Item 6 (crate::quota): hours per week per member.
        let hours: HashMap<i64, f64> = sqlx::query_as::<_, (i64, f64)>(
            "SELECT id, hours_per_week FROM machine_groups WHERE space_id = $1 AND hours_per_week IS NOT NULL",
        )
        .bind(space)
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .collect();
        tx.commit().await?;
        // The door controllers of the space, for their locks' names.
        let boards = self.door_controllers(space).await?;
        let names: HashMap<String, String> = self
            .machines(space)
            .await?
            .into_iter()
            .map(|m| (m.id, m.name))
            .collect();
        let mut groups: Vec<Group> = heads
            .into_iter()
            .map(|h| {
                let mut machines: Vec<(String, String)> = members
                    .iter()
                    .filter(|m| m.group_id == h.id)
                    .filter_map(|m| {
                        names
                            .get(&m.machine_id)
                            .map(|n| (m.machine_id.clone(), n.clone()))
                    })
                    .collect();
                // `ORDER BY m.name COLLATE NOCASE`; ties by id (the members' primary key order).
                machines.sort_by(|a, b| (nocase(&a.1), &a.0).cmp(&(nocase(&b.1), &b.0)));
                let mut grants: Vec<Grant> = grants
                    .iter()
                    .filter(|g| g.group_id == h.id)
                    .map(|g| Grant {
                        user_id: g.user_id,
                        display_name: g.display_name.clone(),
                        level: grant_level(g.actions),
                        actions: g.actions,
                        by: g.by.clone(),
                        granted_at: g.granted_at,
                        expires_at: g.expires_at,
                        note: g.note.clone(),
                    })
                    .collect();
                grants.sort_by_key(|g| (nocase(&g.display_name), g.user_id));
                // Its locks, by name; one of a board no longer in the space is left out.
                let mut locks: Vec<(String, u32, String)> = locks
                    .iter()
                    .filter(|(g, ..)| *g == h.id)
                    .filter_map(|(_, machine, lock)| {
                        let lock = u32::try_from(*lock).ok()?;
                        let board = boards.iter().find(|b| &b.id == machine)?;
                        Some((
                            machine.clone(),
                            lock,
                            crate::access_page::lock_name(board, lock),
                        ))
                    })
                    .collect();
                locks.sort_by(|a, b| (nocase(&a.2), &a.0, a.1).cmp(&(nocase(&b.2), &b.0, b.1)));
                Group {
                    id: h.id,
                    name: h.name,
                    machines,
                    locks,
                    grants,
                    jobs_need_approval: approval.contains(&h.id),
                    hours_per_week: hours.get(&h.id).copied(),
                }
            })
            .collect();
        // `ORDER BY name COLLATE NOCASE`; ties by id (the order they were made).
        groups.sort_by_key(|g| (nocase(&g.name), g.id));
        Ok(groups)
    }

    /// A new group of machines; `kind` fills it with the space's machines of that kind (fdm, laser,
    /// label), or with all of them (`all`).
    pub async fn create_group(
        &self,
        space: i64,
        name: &str,
        kind: Option<&str>,
    ) -> Result<i64, BoxError> {
        let machines = match kind {
            None => Vec::new(),
            // The kind is kept as JSON: "fdm", with its quotes.
            Some(kind) => self
                .machine_modes(space)
                .await?
                .into_iter()
                .filter(|(_, m)| kind == "all" || m.kind == format!("\"{kind}\""))
                .map(|(id, _)| id)
                .collect(),
        };
        let mut tx = self.pg().space(space).await?;
        let id = sqlx::query_scalar!(
            "INSERT INTO machine_groups (space_id, name, created_at) VALUES ($1, $2, at_unix($3)) RETURNING id",
            space,
            name,
            now()
        )
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query!(
            "INSERT INTO machine_group_members (space_id, group_id, machine_id)
             SELECT $1, $2, unnest($3::text[]) ON CONFLICT DO NOTHING",
            space,
            id,
            &machines
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(id)
    }

    /// A group's name, when it is of the space.
    pub async fn group_name(&self, space: i64, group: i64) -> sqlx::Result<Option<String>> {
        let mut tx = self.pg().space(space).await?;
        let name = sqlx::query_scalar!(
            "SELECT name FROM machine_groups WHERE id = $1 AND space_id = $2",
            group,
            space
        )
        .fetch_optional(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(name)
    }

    /// Whether jobs on a group's printers need approval (item 5); false: no such group.
    pub async fn set_group_approval(&self, space: i64, group: i64, on: bool) -> sqlx::Result<bool> {
        let mut tx = self.pg().space(space).await?;
        let n = sqlx::query(
            "UPDATE machine_groups SET jobs_need_approval = $3 WHERE id = $1 AND space_id = $2",
        )
        .bind(group)
        .bind(space)
        .bind(on)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        tx.commit().await?;
        Ok(n == 1)
    }

    pub async fn remove_group(&self, space: i64, group: i64) -> sqlx::Result<bool> {
        let mut tx = self.pg().space(space).await?;
        sqlx::query!(
            "DELETE FROM action_grants WHERE group_id = $1 AND space_id = $2",
            group,
            space
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query!(
            "DELETE FROM machine_group_members WHERE group_id = $1 AND space_id = $2",
            group,
            space
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query("DELETE FROM time_windows WHERE group_id = $1 AND space_id = $2")
            .bind(group)
            .bind(space)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM group_locks WHERE group_id = $1 AND space_id = $2")
            .bind(group)
            .bind(space)
            .execute(&mut *tx)
            .await?;
        let n = sqlx::query!(
            "DELETE FROM machine_groups WHERE id = $1 AND space_id = $2",
            group,
            space
        )
        .execute(&mut *tx)
        .await?
        .rows_affected();
        tx.commit().await?;
        Ok(n > 0)
    }

    /// Puts a machine of the space in a group of it, or takes it out.
    pub async fn set_group_machine(
        &self,
        space: i64,
        group: i64,
        machine: &str,
        member: bool,
    ) -> Result<bool, BoxError> {
        let machine_here = self.machine_modes(space).await?.contains_key(machine);
        if self.group_name(space, group).await?.is_none() || !machine_here {
            return Ok(false);
        }
        let mut tx = self.pg().space(space).await?;
        if member {
            sqlx::query!(
                "INSERT INTO machine_group_members (space_id, group_id, machine_id) VALUES ($1, $2, $3)
                 ON CONFLICT DO NOTHING",
                space,
                group,
                machine
            )
            .execute(&mut *tx)
            .await?;
        } else {
            sqlx::query!(
                "DELETE FROM machine_group_members WHERE space_id = $1 AND group_id = $2 AND machine_id = $3",
                space,
                group,
                machine
            )
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(true)
    }

    /// Puts a lock of a door controller of the space in a group of it, or takes it out.
    pub async fn set_group_lock(
        &self,
        space: i64,
        group: i64,
        machine: &str,
        lock: u32,
        member: bool,
    ) -> Result<bool, BoxError> {
        let board_here = self.door_controllers(space).await?.iter().any(|b| {
            b.id == machine
                && b.details
                    .as_ref()
                    .and_then(|d| d.lock_count)
                    .is_none_or(|n| lock < n)
        });
        if self.group_name(space, group).await?.is_none() || !board_here {
            return Ok(false);
        }
        let lock = i32::try_from(lock).unwrap_or(i32::MAX);
        let mut tx = self.pg().space(space).await?;
        let sql = if member {
            "INSERT INTO group_locks (space_id, group_id, machine_id, lock_no) VALUES ($1, $2, $3, $4)
             ON CONFLICT DO NOTHING"
        } else {
            "DELETE FROM group_locks WHERE space_id = $1 AND group_id = $2 AND machine_id = $3 AND lock_no = $4"
        };
        sqlx::query(sql)
            .bind(space)
            .bind(group)
            .bind(machine)
            .bind(lock)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(true)
    }

    /// Whether `access` may open lock `lock` of `board` (wiki Design: Devices and Rights, "A lock
    /// has no use or operate and no training: having the right means you may open it"): an owner
    /// or admin always; a guest never; a member when the lock is open to every member, or through
    /// a group that holds it and gives them its right, not expired.
    pub async fn may_open(
        &self,
        access: &super::Access,
        board: &crate::store::Machine,
        lock: u32,
    ) -> Result<bool, BoxError> {
        use super::Role;
        if access.role >= Role::Admin {
            return Ok(true);
        }
        if access.role < Role::Member {
            return Ok(false);
        }
        if board.locks_open.contains(&lock) {
            return Ok(true);
        }
        let mut tx = self.pg().space(access.space).await?;
        let given: Option<i32> = sqlx::query_scalar(
            "SELECT 1 FROM group_locks l JOIN action_grants g ON g.group_id = l.group_id
              WHERE l.space_id = $1 AND l.machine_id = $2 AND l.lock_no = $3 AND g.user_id = $4
                AND (g.expires_at IS NULL OR g.expires_at > at_unix($5))
              LIMIT 1",
        )
        .bind(access.space)
        .bind(&board.id)
        .bind(i32::try_from(lock).unwrap_or(i32::MAX))
        .bind(access.user_id)
        .bind(now())
        .fetch_optional(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(given.is_some())
    }

    /// Gives a member permission on every machine of a group of the space (or changes it).
    pub async fn set_group_grant(
        &self,
        space: i64,
        group: i64,
        user: i64,
        level: Level,
        by: i64,
        expires_at: Option<i64>,
    ) -> sqlx::Result<()> {
        let mut tx = self.pg().space(space).await?;
        Self::set_group_grant_in(&mut tx, space, group, user, level, by, expires_at, None).await?;
        tx.commit().await
    }

    /// `note`: `None` keeps the grant's note, an empty one clears it.
    #[allow(clippy::too_many_arguments)]
    async fn set_group_grant_in(
        tx: &mut sqlx::Transaction<'static, sqlx::Postgres>,
        space: i64,
        group: i64,
        user: i64,
        level: Level,
        by: i64,
        expires_at: Option<i64>,
        note: Option<&str>,
    ) -> sqlx::Result<()> {
        sqlx::query!(
            "INSERT INTO action_grants (space_id, group_id, user_id, actions, granted_by, granted_at, expires_at, note)
             VALUES ($1, $2, $3, $4, $5, at_unix($6), at_unix($7), NULLIF($8, ''))
             ON CONFLICT (group_id, user_id) WHERE group_id IS NOT NULL DO UPDATE SET actions = excluded.actions,
                 granted_by = excluded.granted_by, granted_at = excluded.granted_at,
                 expires_at = excluded.expires_at,
                 note = CASE WHEN $8::text IS NULL THEN action_grants.note ELSE excluded.note END",
            space,
            group,
            user,
            level_actions(level),
            by,
            now(),
            expires_at,
            note
        )
        .execute(&mut **tx)
        .await?;
        Ok(())
    }

    pub async fn remove_group_grant(
        &self,
        space: i64,
        group: i64,
        user: i64,
    ) -> sqlx::Result<bool> {
        let mut tx = self.pg().space(space).await?;
        let n = Self::remove_group_grant_in(&mut tx, space, group, user).await?;
        tx.commit().await?;
        Ok(n)
    }

    async fn remove_group_grant_in(
        tx: &mut sqlx::Transaction<'static, sqlx::Postgres>,
        space: i64,
        group: i64,
        user: i64,
    ) -> sqlx::Result<bool> {
        Ok(sqlx::query!(
            "DELETE FROM action_grants WHERE space_id = $1 AND group_id = $2 AND user_id = $3",
            space,
            group,
            user
        )
        .execute(&mut **tx)
        .await?
        .rows_affected()
            > 0)
    }

    // ---- requests ----------------------------------------------------------------------------------

    /// Someone asks the staff for `level` (use or operate) on a machine: false when they asked for
    /// it already and nobody answered yet.
    pub async fn ask_permission(
        &self,
        space: i64,
        user: i64,
        machine: &str,
        level: Level,
    ) -> sqlx::Result<bool> {
        if self.asked(space, user, machine, level).await?.is_some() {
            return Ok(false);
        }
        let mut tx = self.pg().space(space).await?;
        sqlx::query!(
            "INSERT INTO access_requests (space_id, user_id, machine_id, asked_at, level) VALUES ($1, $2, $3, at_unix($4), $5)",
            space,
            user,
            machine,
            now(),
            level.as_str()
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(true)
    }

    /// When someone asked for `level` on a machine of the space, while nobody answered.
    pub async fn asked(
        &self,
        space: i64,
        user: i64,
        machine: &str,
        level: Level,
    ) -> sqlx::Result<Option<i64>> {
        let mut tx = self.pg().space(space).await?;
        let at = sqlx::query_scalar!(
            r#"SELECT unix_seconds(asked_at) AS "at!" FROM access_requests
               WHERE user_id = $1 AND machine_id = $2 AND level = $3 AND state = 'open'
               ORDER BY id LIMIT 1"#,
            user,
            machine,
            level.as_str()
        )
        .fetch_optional(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(at)
    }

    /// A space's open requests, oldest first.
    pub async fn requests(&self, space: i64) -> Result<Vec<AskedFor>, BoxError> {
        let mut tx = self.pg().space(space).await?;
        let rows = sqlx::query!(
            r#"SELECT r.id, r.user_id, u.display_name, r.machine_id, r.level, unix_seconds(r.asked_at) AS "asked_at!"
               FROM access_requests r JOIN users u ON u.id = r.user_id
               WHERE r.space_id = $1 AND r.state = 'open' ORDER BY r.asked_at, r.id"#,
            space
        )
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        // The machine of the space, its name and whether it needs a training.
        let machines = self.machine_modes(space).await?;
        let mut out = Vec::new();
        for r in rows {
            let Some(machine) = machines.get(&r.machine_id) else {
                continue;
            };
            out.push(AskedFor {
                id: r.id,
                user_id: r.user_id,
                who: r.display_name,
                training: machine.induction_required == 2,
                machine: machine.name.clone(),
                machine_id: r.machine_id,
                level: Level::parse(&r.level).unwrap_or(Level::Use),
                asked_at: r.asked_at,
            });
        }
        Ok(out)
    }

    /// Answers a request: given (its level on the machine) or declined. The request, if it was open and of
    /// the space.
    pub async fn answer_request(
        &self,
        space: i64,
        id: i64,
        give: bool,
        by: i64,
    ) -> Result<Option<AskedFor>, BoxError> {
        let Some(request) = self.requests(space).await?.into_iter().find(|r| r.id == id) else {
            return Ok(None);
        };
        let mut tx = self.pg().space(space).await?;
        if give {
            Self::set_grant_in(
                &mut tx,
                space,
                &request.machine_id,
                request.user_id,
                request.level,
                by,
                None,
                None,
            )
            .await?;
        }
        sqlx::query!(
            "UPDATE access_requests SET state = $2, handled_by = $3, handled_at = at_unix($4) WHERE id = $1",
            id,
            if give { "given" } else { "declined" },
            by,
            now()
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Some(request))
    }
}

#[cfg(test)]
mod tests {
    use crate::access::{Access, Level, Role, actions};
    use crate::store::pg::{APP_ROLE, Pg};
    use sqlx::PgPool;

    /// `device_access` holds today's rule (crate::access's Legacy::may before it): per role, a machine
    /// with and without induction, a grant on the machine and on a group, an expired grant, an
    /// organisation role; every change rebuilds it in its own transaction and bumps `authz_epoch`.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn device_access_holds_todays_rule(pool: PgPool) {
        let store = crate::Store::for_test(&pool).await;
        let s = &store;
        let olga = s.create_user("olga", "Olga", "x", false).await.unwrap();
        let (org, space) = s
            .create_organisation("Fablab", "Werkplaats", olga)
            .await
            .unwrap();
        let mk3s = crate::profiles::find("prusa/mk3s").unwrap();
        let open = s.add_virtual(space, mk3s).await.unwrap();
        let closed = s.add_virtual(space, mk3s).await.unwrap();
        // A new machine needs permission; `open` is opened to members.
        s.set_induction_required(space, &open, false).await.unwrap();
        let mut people = Vec::new();
        for role in [Role::Guest, Role::Member, Role::Admin] {
            let user = s.create_user(role.as_str(), "x", "x", false).await.unwrap();
            s.set_membership(user, space, role.as_str()).await.unwrap();
            people.push((user, role));
        }
        people.push((olga, Role::Owner));
        let epoch = || async {
            sqlx::query_scalar::<_, i64>("SELECT epoch FROM authz_epoch WHERE space_id = $1")
                .bind(space)
                .fetch_one(&pool)
                .await
                .unwrap()
        };
        let of = |user: i64, role: Role| Access {
            user_id: user,
            actor: String::new(),
            space,
            role,
            token_id: None,
            session_id: None,
            instance_admin: false,
        };
        let (open, closed) = (&open, &closed);
        let levels = |user, role| async move {
            let grants = s.grants_of(&of(user, role)).await.unwrap();
            let l = s.lock().unwrap();
            [open, closed].map(|m| {
                (
                    l.machine_level(&of(user, role), m, &grants).unwrap(),
                    l.may(&of(user, role), m, Level::Manage, &grants).unwrap(),
                )
            })
        };
        for (user, role) in &people {
            let manage = *role >= Role::Admin;
            let want = match role {
                Role::Guest => [(Level::View, false); 2],
                _ => [(Level::Operate, manage), (Level::View, manage)],
            };
            assert_eq!(levels(*user, *role).await, want, "{role:?}");
        }
        let (member, _) = people[1];
        // A grant on the machine: use; on a group: operate (the highest counts); expired: gone.
        let before = epoch().await;
        s.set_grant(space, closed, member, Level::Use, olga, None)
            .await
            .unwrap();
        assert!(epoch().await > before);
        assert_eq!(levels(member, Role::Member).await[1].0, Level::Use);
        let group = s.create_group(space, "printers", None).await.unwrap();
        assert!(
            s.set_group_machine(space, group, closed, true)
                .await
                .unwrap()
        );
        s.set_group_grant(space, group, member, Level::Operate, olga, None)
            .await
            .unwrap();
        assert_eq!(levels(member, Role::Member).await[1].0, Level::Operate);
        let soon = crate::store::now() + 3; // now() is whole seconds: +1 can lapse before the next assert
        s.set_group_grant(space, group, member, Level::Operate, olga, Some(soon))
            .await
            .unwrap();
        assert_eq!(levels(member, Role::Member).await[1].0, Level::Operate);
        tokio::time::sleep(std::time::Duration::from_millis(4100)).await;
        assert_eq!(levels(member, Role::Member).await[1].0, Level::Use);
        // Operate includes today's G-code and Start burn; a guest's role caps a token.
        let grants = s.grants_of(&of(member, Role::Member)).await.unwrap();
        assert_eq!(grants.actions(open), actions::level_actions(Level::Operate));
        assert_eq!(
            levels(member, Role::Guest).await,
            [(Level::View, false); 2],
            "a guest token of a member"
        );
        // An organisation role counts in every space of the organisation; removed, its rows go.
        let ora = s.create_user("ora", "Ora", "x", false).await.unwrap();
        s.set_org_membership(ora, space, "admin").await.unwrap();
        assert_eq!(
            levels(ora, Role::Admin).await,
            [(Level::Operate, true), (Level::View, true)]
        );
        assert!(s.remove_member(space, ora, true).await.unwrap());
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM device_access WHERE user_id = $1")
            .bind(ora)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(n, 0);
        // A machine removed takes its rows along.
        assert!(s.remove_machine(space, open).await.unwrap());
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM device_access WHERE machine_id = $1")
            .bind(open)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(n, 0);
        let _ = org;
    }

    /// The machine list and its count join `device_access`, per role: every role in the space sees the
    /// space's machines (a guest views all, today's rule), none of another space's; a row without
    /// `device.view` leaves its machine out of both.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn lists_and_counts_join_device_access_per_role(pool: PgPool) {
        use axum::body::Body;
        use http_body_util::BodyExt;
        use tower::ServiceExt;
        let s = crate::Store::for_test(&pool).await;
        let app = crate::app(s.clone());
        let olga = s.create_user("olga", "Olga", "x", false).await.unwrap();
        let (_, space) = s
            .create_organisation("Fablab", "Werkplaats", olga)
            .await
            .unwrap();
        let (_, other) = s
            .create_organisation("Elders", "Elders", olga)
            .await
            .unwrap();
        let mk3s = crate::profiles::find("prusa/mk3s").unwrap();
        let a = s.add_virtual(space, mk3s).await.unwrap();
        let b = s.add_virtual(space, mk3s).await.unwrap();
        s.add_virtual(other, mk3s).await.unwrap();
        let list = |user: i64, role: Role| {
            let (s, app) = (s.clone(), app.clone());
            async move {
                let access = Access {
                    user_id: user,
                    actor: String::new(),
                    space,
                    role,
                    token_id: None,
                    session_id: None,
                    instance_admin: false,
                };
                let count = s.machines_seen_count(&access).await.unwrap();
                let session = s.create_session(user, Some(space), "", "").await.unwrap();
                let response = app
                    .oneshot(
                        axum::http::Request::get("/api/machines")
                            .header("cookie", format!("{}={session}", crate::auth::COOKIE))
                            .body(Body::empty())
                            .unwrap(),
                    )
                    .await
                    .unwrap();
                assert_eq!(response.status(), 200, "{role:?}");
                let body = response.into_body().collect().await.unwrap().to_bytes();
                let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
                let mut ids: Vec<String> = json
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|m| m["id"].as_str().unwrap().to_owned())
                    .collect();
                ids.sort();
                assert_eq!(ids.len() as i64, count, "{role:?}");
                ids
            }
        };
        let mut both = vec![a.clone(), b.clone()];
        both.sort();
        let mut people = vec![(olga, Role::Owner)];
        for role in [Role::Guest, Role::Member, Role::Admin] {
            let user = s.create_user(role.as_str(), "x", "x", false).await.unwrap();
            s.set_membership(user, space, role.as_str()).await.unwrap();
            people.push((user, role));
        }
        for (user, role) in &people {
            assert_eq!(list(*user, *role).await, both, "{role:?}");
        }
        // The join, not a filter after fetching: a row without device.view drops its machine.
        let (guest, _) = people[1];
        sqlx::query("UPDATE device_access SET actions = 0 WHERE user_id = $1 AND machine_id = $2")
            .bind(guest)
            .bind(&a)
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(list(guest, Role::Guest).await, vec![b.clone()]);
    }

    /// The bits the migration writes are the registry's.
    #[test]
    fn the_migrations_bits_are_the_registrys() {
        use actions::*;
        let sql = include_str!("migrations/20261206000200_device_access.sql");
        assert_eq!(VIEW, 1);
        assert_eq!(level_actions(Level::Use), 193);
        // Operate before #314, with G-code and Start burn.
        assert_eq!(OPERATE | DEVICE_GCODE | MC_LASER_START, 463);
        assert_eq!(DEVICE_MANAGE, 16);
        for n in ["THEN 1\n", "THEN 193\n", "ELSE 463\n", "THEN 16 ELSE 0"] {
            assert!(sql.contains(n), "{n}");
        }
        let sql = include_str!("migrations/20261206000300_action_grants.sql");
        for n in [
            "WHEN 'view' THEN 1 WHEN 'use' THEN 193 WHEN 'operate' THEN 463 WHEN 'manage' THEN 463",
            "THEN 1\n",
            "THEN 463\n",
            "THEN 16 ELSE 0",
        ] {
            assert!(sql.contains(n), "{n}");
        }
        let sql = include_str!("migrations/20261207000100_damaging_by_grant.sql");
        assert_eq!((level_actions(Level::Operate), DAMAGING), (199, 296));
        // #315: a host ranks with member (no device.manage), as role_device_cap has it.
        assert!(
            include_str!("migrations/20261207000200_host_role.sql")
                .contains("WHEN 'member' THEN 1 WHEN 'host' THEN 1 WHEN 'admin' THEN 2")
        );
        assert_eq!(role_device_cap(Role::Host) & DEVICE_MANAGE, 0);
        for n in [
            "actions & ~296 WHERE actions & 296 <> 0",
            "THEN 199 | ",
            "THEN 16 ELSE 0",
        ] {
            assert!(sql.contains(n), "{n}");
        }
    }

    /// #312: the migration to `action_grants` moves every grant as its level's preset, and the per-role
    /// snapshot of `device_access` is the same before and after: every role (and an organisation
    /// admin), machines open and needing permission, grants of every level on machines and on groups,
    /// expired ones, a grant to a guest and one on an open machine. #314 then takes the damaging actions
    /// out of every grant and every row (no carry-over, owner, journal:authz-313:0003) and keeps the rest.
    #[sqlx::test(migrations = false)]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn the_migration_to_action_grants_keeps_device_access(pool: PgPool) {
        const BEFORE: i64 = 20261206000200;
        let migrator = &*crate::store::pg::MIGRATOR;
        migrator.run_to(BEFORE, &pool).await.unwrap();
        // Space 1 of organisation 1 is the accounts seed's; users 1-6: owner, admin, member x2, guest,
        // organisation admin. Machine a is open, b and c need permission; group 1 holds b and c.
        sqlx::raw_sql(
            "INSERT INTO users (id, name, display_name, created_at)
                 SELECT n, 'u' || n, 'U' || n, now() FROM generate_series(1, 6) n;
             INSERT INTO memberships (user_id, space_id, role, created_at) VALUES
                 (1, 1, 'owner', now()), (2, 1, 'admin', now()), (3, 1, 'member', now()),
                 (4, 1, 'member', now()), (5, 1, 'guest', now());
             INSERT INTO org_memberships (user_id, organisation_id, role, created_at) VALUES (6, 1, 'admin', now());
             INSERT INTO machines (id, space_id, name, kind, agent_version, token, registered_at, link, induction_required)
                 VALUES ('a', 1, 'A', '\"fdm\"', '0.1.0', 'ta', now(), 'virtual', 0),
                        ('b', 1, 'B', '\"fdm\"', '0.1.0', 'tb', now(), 'virtual', 1),
                        ('c', 1, 'C', '\"laser\"', '0.1.0', 'tc', now(), 'virtual', 2);
             INSERT INTO machine_groups (id, space_id, name, created_at) VALUES (1, 1, 'G', now());
             INSERT INTO machine_group_members (space_id, group_id, machine_id) VALUES (1, 1, 'b'), (1, 1, 'c');
             INSERT INTO machine_grants (space_id, machine_id, user_id, level, granted_by, granted_at, expires_at) VALUES
                 (1, 'b', 3, 'use', 1, now(), NULL),
                 (1, 'c', 3, 'manage', 1, now(), now() + interval '1 day'),
                 (1, 'b', 4, 'operate', 1, now(), now() - interval '1 day'),
                 (1, 'c', 4, 'view', 1, now(), NULL),
                 (1, 'a', 4, 'use', 1, now(), NULL),
                 (1, 'b', 5, 'operate', 1, now(), NULL),
                 (1, 'b', 2, 'use', 1, now(), NULL);
             INSERT INTO group_grants (space_id, group_id, user_id, level, granted_by, granted_at, expires_at) VALUES
                 (1, 1, 3, 'operate', 2, now(), NULL),
                 (1, 1, 4, 'use', 2, now(), now() - interval '1 hour'),
                 (1, 1, 6, 'use', 2, now(), NULL);",
        )
        .execute(&pool)
        .await
        .unwrap();
        let snapshot = || async {
            sqlx::query_as::<_, (i64, String, i64)>(
                "SELECT user_id, machine_id, actions FROM device_access ORDER BY 1, 2",
            )
            .fetch_all(&pool)
            .await
            .unwrap()
        };
        let before = snapshot().await;
        assert_eq!(before.len(), 6 * 3, "{before:?}");
        // The migration rebuilds every space from action_grants.
        migrator.run_to(20261206000300, &pool).await.unwrap();
        assert_eq!(snapshot().await, before);
        // Every grant moved, as its level's preset, with its expiry and who gave it.
        type Row = (i64, Option<String>, Option<i64>, i64, bool);
        let moved: Vec<Row> = sqlx::query_as(
            "SELECT user_id, machine_id, group_id, actions, expires_at IS NOT NULL FROM action_grants
             ORDER BY user_id, machine_id NULLS LAST, group_id",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        let u = actions::level_actions(Level::Use);
        // Operate and Manage as they were before #314.
        let (o, op) = (463, 463);
        let m = |user, id: &str, a, exp| (user, Some(id.to_owned()), None, a, exp);
        assert_eq!(
            moved,
            vec![
                m(2, "b", u, false),
                m(3, "b", u, false),
                m(3, "c", o, true),
                (3, None, Some(1), op, false),
                m(4, "a", u, false),
                m(4, "b", op, true),
                m(4, "c", 1, false),
                (4, None, Some(1), u, true),
                m(5, "b", op, false),
                (6, None, Some(1), u, false),
            ]
        );
        let by: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM action_grants WHERE granted_by IS NULL")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(by, 0);
        // #314: every grant and every row as before, without the damaging actions.
        migrator.run_to(20261207000100, &pool).await.unwrap();
        let no_damage = |a: i64| a & !actions::DAMAGING;
        let after: Vec<Row> = sqlx::query_as(
            "SELECT user_id, machine_id, group_id, actions, expires_at IS NOT NULL FROM action_grants
             ORDER BY user_id, machine_id NULLS LAST, group_id",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        let kept: Vec<Row> = moved
            .into_iter()
            .map(|(u, m, g, a, e)| (u, m, g, no_damage(a), e))
            .collect();
        assert_eq!(after, kept);
        let rows: Vec<_> = before
            .into_iter()
            .map(|(u, m, a)| (u, m, no_damage(a)))
            .collect();
        assert_eq!(snapshot().await, rows);
        // Before, 463 for a member on an open machine; 199 now.
        assert!(rows.contains(&(3, "a".to_owned(), 199)), "{rows:?}");
        // #315: the host role keeps every grant, every row and every space as it was.
        let spaces = || async {
            sqlx::query_as::<_, (i64, String, bool)>(
                "SELECT id, name, ppe_checks FROM spaces ORDER BY id",
            )
            .fetch_all(&pool)
            .await
            .unwrap()
        };
        let before_host = spaces().await;
        migrator.run(&pool).await.unwrap();
        assert_eq!(spaces().await, before_host);
        let labels: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM spaces WHERE host_label IS NOT NULL")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(labels, 0);
        assert_eq!(snapshot().await, rows);
        let grants_after: Vec<Row> = sqlx::query_as(
            "SELECT user_id, machine_id, group_id, actions, expires_at IS NOT NULL FROM action_grants
             ORDER BY user_id, machine_id NULLS LAST, group_id",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(grants_after, after);
    }

    /// A grant's note is set, kept when a grant changes without one, and cleared; a grant on a machine
    /// and on a group lapses at its expiry.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_grant_keeps_its_note_and_lapses(pool: PgPool) {
        use crate::access::grants::Given;
        let s = crate::Store::for_test(&pool).await;
        let olga = s.create_user("olga", "Olga", "x", false).await.unwrap();
        let (_, space) = s
            .create_organisation("Fablab", "Werkplaats", olga)
            .await
            .unwrap();
        let mk3s = crate::profiles::find("prusa/mk3s").unwrap();
        let m = s.add_virtual(space, mk3s).await.unwrap();
        let mia = s.create_user("mia", "Mia", "x", false).await.unwrap();
        s.set_membership(mia, space, "member").await.unwrap();
        let group = s.create_group(space, "printers", None).await.unwrap();
        let given: Given = Some((Level::Use, None, "induction by Olga".to_owned()));
        s.set_permissions(
            space,
            mia,
            olga,
            &[(group, given.clone())],
            &[(m.clone(), given)],
            &[],
        )
        .await
        .unwrap();
        let notes = || async {
            let machine = s.grants(space, &m).await.unwrap()[0].note.clone();
            let group = s.groups(space).await.unwrap()[0].grants[0].note.clone();
            (machine, group)
        };
        let said = Some("induction by Olga".to_owned());
        assert_eq!(notes().await, (said.clone(), said.clone()));
        // Changed from the matrix or a request (no note): the note stays.
        s.set_grant(space, &m, mia, Level::Operate, olga, None)
            .await
            .unwrap();
        s.set_group_grant(space, group, mia, Level::Operate, olga, None)
            .await
            .unwrap();
        assert_eq!(notes().await, (said.clone(), said));
        assert_eq!(s.grants(space, &m).await.unwrap()[0].level, Level::Operate);
        let cleared: Given = Some((Level::Use, None, String::new()));
        s.set_permissions(
            space,
            mia,
            olga,
            &[(group, cleared.clone())],
            &[(m.clone(), cleared)],
            &[],
        )
        .await
        .unwrap();
        assert_eq!(notes().await, (None, None));
        // Expiry: the machine's grant lapses, then the group's.
        let access = Access {
            user_id: mia,
            actor: String::new(),
            space,
            role: Role::Member,
            token_id: None,
            session_id: None,
            instance_admin: false,
        };
        // A step at a time, so a slow run cannot skip one: the machine's grant lapses while the
        // group's holds, then the group's lapses too.
        let held = || async { s.grants_of(&access).await.unwrap().actions(&m) };
        let lapse = std::time::Duration::from_millis(4100);
        let soon = crate::store::now() + 3; // now() is whole seconds
        s.set_grant(space, &m, mia, Level::Operate, olga, Some(soon))
            .await
            .unwrap();
        s.set_group_grant(space, group, mia, Level::Use, olga, None)
            .await
            .unwrap();
        // Not in the group yet: only the machine's grant counts.
        assert_eq!(held().await, actions::level_actions(Level::Operate));
        assert!(s.set_group_machine(space, group, &m, true).await.unwrap());
        tokio::time::sleep(lapse).await;
        assert_eq!(
            held().await,
            actions::level_actions(Level::Use),
            "the group's"
        );
        let soon = crate::store::now() + 3;
        s.set_group_grant(space, group, mia, Level::Use, olga, Some(soon))
            .await
            .unwrap();
        assert_eq!(held().await, actions::level_actions(Level::Use));
        tokio::time::sleep(lapse).await;
        assert_eq!(held().await, actions::VIEW, "both lapsed");
    }

    const TABLES: [&str; 4] = [
        "action_grants",
        "machine_groups",
        "machine_group_members",
        "access_requests",
    ];

    /// Row-level security on the four access tables, as the app role: no space, no rows; a space, its own
    /// rows only; writing into another space refused.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn the_access_tables_show_only_their_space(pool: PgPool) {
        // As the owner: a second space, and a row in every table in both.
        sqlx::raw_sql(
            "INSERT INTO organisations (uid, name, created_at) VALUES ('o2', 'Other', at_unix(0));
             INSERT INTO spaces (name, uid, organisation_id)
                 SELECT 'Other', 's2', id FROM organisations WHERE uid = 'o2';
             INSERT INTO machines (id, space_id, name, kind, agent_version, token, registered_at, link)
                 SELECT 'm' || id, id, 'M', '\"fdm\"', '0.1.0', 't' || id, at_unix(0), 'virtual' FROM spaces;
             INSERT INTO action_grants (space_id, machine_id, user_id, actions, granted_at)
                 SELECT id, 'm' || id, 1, 193, at_unix(0) FROM spaces;
             INSERT INTO machine_groups (id, space_id, name, created_at)
                 SELECT id, id, 'g', at_unix(0) FROM spaces;
             INSERT INTO machine_group_members (space_id, group_id, machine_id)
                 SELECT id, id, 'm' || id FROM spaces;
             INSERT INTO access_requests (space_id, user_id, machine_id, asked_at)
                 SELECT id, 1, 'm' || id, at_unix(0) FROM spaces;",
        )
        .execute(&pool)
        .await
        .unwrap();
        let pg = Pg::with_options(&Pg::hub_login(&pool.connect_options()), 1);
        let role: String = sqlx::query_scalar("SELECT current_user::text")
            .fetch_one(&pg.app)
            .await
            .unwrap();
        assert_eq!(role, APP_ROLE);
        for table in TABLES {
            let all =
                || sqlx::AssertSqlSafe(format!("SELECT space_id FROM {table} ORDER BY space_id"));
            let none: Vec<i64> = sqlx::query_scalar(all()).fetch_all(&pg.app).await.unwrap();
            assert!(none.is_empty(), "{table} without a space: {none:?}");
            let mut tx = pg.space(1).await.unwrap();
            let seen: Vec<i64> = sqlx::query_scalar(all()).fetch_all(&mut *tx).await.unwrap();
            assert_eq!(seen, vec![1], "{table} in space 1");
            tx.commit().await.unwrap();
            let admin: Vec<i64> = sqlx::query_scalar(all())
                .fetch_all(pg.admin_in_tests())
                .await
                .unwrap();
            assert_eq!(admin, vec![1, 2], "{table} as admin");
        }
        // Writing into another space, from space 1: refused for every table.
        let writes = [
            "INSERT INTO action_grants (space_id, machine_id, user_id, actions, granted_at) VALUES (2, 'x', 2, 193, now())",
            "INSERT INTO machine_groups (space_id, name, created_at) VALUES (2, 'x', now())",
            "INSERT INTO machine_group_members (space_id, group_id, machine_id) VALUES (2, 2, 'x')",
            "INSERT INTO access_requests (space_id, user_id, machine_id, asked_at) VALUES (2, 2, 'x', now())",
            "INSERT INTO action_grants (space_id, group_id, user_id, actions, granted_at) VALUES (2, 2, 2, 193, now())",
        ];
        for write in writes {
            let mut tx = pg.space(1).await.unwrap();
            let refused = sqlx::query(sqlx::AssertSqlSafe(write))
                .execute(&mut *tx)
                .await;
            assert!(refused.is_err(), "{write}");
        }
        // And a group's member or grant cannot claim another space than its group's.
        let mut tx = pg.space(1).await.unwrap();
        let mismatched = sqlx::query(
            "INSERT INTO machine_group_members (space_id, group_id, machine_id) VALUES (1, 2, 'y')",
        )
        .execute(&mut *tx)
        .await;
        assert!(mismatched.is_err());
    }
}
