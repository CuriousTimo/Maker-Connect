//! Hours per week per member, per machine group (owner, 2026-12-08, item 6 of the comparison with
//! other projects; docs/notes/hub-extras.md). The space sets a group's hours; a member's jobs on the
//! group's machines that started this week count, from start to end, or to now while one runs. At
//! the limit the hub refuses to queue or start a new job for them on those machines (a laser's Start
//! burn too) and says why; a queued one waits with that as its problem; a running job is never
//! stopped. Hosts, admins and owners are not counted.
//!
//! The week starts Monday 00:00 in the space's time zone (the one its opening hours use). Jobs keep
//! who started them (`jobs.by_user`) from this change on; older jobs have none and do not count.

use crate::Store;
use crate::access::Role;
use jiff::{Timestamp, ToSpan, tz::TimeZone};

/// Monday 00:00 of the week `at` is in, in the zone `zone` (an unknown zone counts as UTC).
fn week_start(zone: &str, at: Timestamp) -> Timestamp {
    let tz = TimeZone::get(zone).unwrap_or(TimeZone::UTC);
    let local = at.to_zoned(tz.clone());
    let back = local.weekday().to_monday_zero_offset();
    let monday = local.date() - (back as i64).days();
    monday.to_zoned(tz).map(|z| z.timestamp()).unwrap_or(at)
}

/// Why `user` (of `role`) may not start a new job on `machine` this week, if their hours on one of
/// its groups are used up.
pub(crate) async fn refusal(
    store: &Store,
    space: i64,
    user: i64,
    role: Role,
    machine: &str,
) -> sqlx::Result<Option<String>> {
    if role >= Role::Host {
        return Ok(None);
    }
    let found = crate::stock::in_space!(store, space, |w| async {
        let zone: Option<String> = sqlx::query_scalar("SELECT time_zone FROM spaces WHERE id = $1")
            .bind(space)
            .fetch_optional(w.c())
            .await?
            .flatten();
        let since = week_start(zone.as_deref().unwrap_or("UTC"), Timestamp::now()).as_second();
        sqlx::query_as::<_, (String, f64, f64)>(
            "SELECT g.name, g.hours_per_week,
                    COALESCE((SELECT SUM(EXTRACT(EPOCH FROM (COALESCE(j.ended_at, now()) - j.started_at)))
                                FROM jobs j
                               WHERE j.by_user = $2 AND j.started_at >= at_unix($3)
                                 AND j.machine_id IN (SELECT machine_id FROM machine_group_members WHERE group_id = g.id)),
                             0)::double precision
               FROM machine_groups g JOIN machine_group_members m ON m.group_id = g.id
              WHERE m.machine_id = $1 AND g.hours_per_week IS NOT NULL
              ORDER BY g.name",
        )
        .bind(machine)
        .bind(user)
        .bind(since)
        .fetch_all(w.c())
        .await
    })
    .await?;
    Ok(found
        .into_iter()
        .find(|(_, hours, used_s)| *used_s >= hours * 3600.0)
        .map(|(group, hours, _)| {
            format!(
                "your {} this week on {group} are used up",
                hours_text(hours)
            )
        }))
}

/// "4 h", "1.5 h".
fn hours_text(hours: f64) -> String {
    if hours.fract() == 0.0 {
        format!("{hours:.0} h")
    } else {
        format!("{hours} h")
    }
}

/// The role of `user` in `space` (a queued file's owner, when the queue starts it).
pub(crate) async fn role_of(store: &Store, space: i64, user: i64) -> sqlx::Result<Option<Role>> {
    let role: Option<String> = crate::stock::in_space!(store, space, |w| async {
        sqlx::query_scalar("SELECT role FROM memberships WHERE user_id = $1 AND space_id = $2")
            .bind(user)
            .bind(space)
            .fetch_optional(w.c())
            .await
    })
    .await?;
    Ok(role.as_deref().and_then(Role::parse))
}

/// Records who started a job, for counting.
pub(crate) async fn set_job_user(
    store: &Store,
    space: i64,
    job: i64,
    user: i64,
) -> sqlx::Result<()> {
    crate::stock::in_space!(store, space, |w| async {
        sqlx::query("UPDATE jobs SET by_user = $2 WHERE id = $1")
            .bind(job)
            .bind(user)
            .execute(w.c())
            .await
    })
    .await?;
    Ok(())
}

/// A group's hours per week per member (None: no limit); false: no such group.
pub(crate) async fn set_group_hours(
    store: &Store,
    space: i64,
    group: i64,
    hours: Option<f64>,
) -> sqlx::Result<bool> {
    let n = crate::stock::in_space!(store, space, |w| async {
        sqlx::query("UPDATE machine_groups SET hours_per_week = $2 WHERE id = $1")
            .bind(group)
            .bind(hours)
            .execute(w.c())
            .await
    })
    .await?
    .rows_affected();
    Ok(n == 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A member's running job on a group's machine counts; past the group's hours a new one is
    /// refused there, not for a host, and not on a machine outside the group.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn used_up_hours_refuse_a_new_job(pool: sqlx::PgPool) {
        let store = crate::store::Store::for_test(&pool).await;
        let (space, m, _) = store.add_test_machine("prusa/mk3s", None).await;
        let group = store
            .create_group(space, "Printers", Some("all"))
            .await
            .unwrap();
        let (_, other, _) = store.add_test_machine("prusa/mk3s", None).await;
        store
            .add_file(space, "f1", "a.gcode", 10, &Default::default())
            .await
            .unwrap();
        let file = store.file(space, "f1").await.unwrap().unwrap();
        let job = store
            .add_job(
                space,
                &m,
                &file,
                None,
                crate::store::StartedBy::Auto { by: None },
            )
            .await
            .unwrap()
            .unwrap();
        set_job_user(&store, space, job, 2).await.unwrap();
        crate::stock::in_space!(&store, space, |w| async {
            sqlx::query("UPDATE jobs SET started_at = now() - interval '10 seconds' WHERE id = $1")
                .bind(job)
                .execute(w.c())
                .await
        })
        .await
        .unwrap();
        assert_eq!(
            refusal(&store, space, 2, Role::Member, &m).await.unwrap(),
            None,
            "no limit"
        );
        // 0.001 h is 3.6 s: the running job's 10 s are over it.
        assert!(
            set_group_hours(&store, space, group, Some(0.001))
                .await
                .unwrap()
        );
        assert_eq!(
            store.groups(space).await.unwrap()[0].hours_per_week,
            Some(0.001)
        );
        assert_eq!(
            refusal(&store, space, 2, Role::Member, &m)
                .await
                .unwrap()
                .as_deref(),
            Some("your 0.001 h this week on Printers are used up")
        );
        assert_eq!(
            refusal(&store, space, 2, Role::Host, &m).await.unwrap(),
            None
        );
        assert_eq!(
            refusal(&store, space, 3, Role::Member, &m).await.unwrap(),
            None,
            "another member"
        );
        assert_eq!(
            refusal(&store, space, 2, Role::Member, &other)
                .await
                .unwrap(),
            None,
            "a machine made after the group, not in it"
        );
        assert!(set_group_hours(&store, space, group, None).await.unwrap());
        assert_eq!(
            refusal(&store, space, 2, Role::Member, &m).await.unwrap(),
            None
        );
    }

    #[test]
    fn the_week_starts_on_monday_at_midnight_there() {
        // Wednesday 2026-12-09 15:00 UTC: Monday 2026-12-07 00:00 in Amsterdam is 2026-12-06 23:00 UTC.
        let at: Timestamp = "2026-12-09T15:00:00Z".parse().unwrap();
        assert_eq!(
            week_start("Europe/Amsterdam", at).to_string(),
            "2026-12-06T23:00:00Z"
        );
        assert_eq!(week_start("UTC", at).to_string(), "2026-12-07T00:00:00Z");
        // On Monday itself, that Monday.
        let monday: Timestamp = "2026-12-07T00:30:00Z".parse().unwrap();
        assert_eq!(
            week_start("UTC", monday).to_string(),
            "2026-12-07T00:00:00Z"
        );
        assert_eq!(hours_text(4.0), "4 h");
        assert_eq!(hours_text(1.5), "1.5 h");
    }
}
