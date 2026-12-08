//! Training sessions (owner, 2026-12-08, item 7 of the comparison with other projects;
//! docs/notes/hub-extras.md). A host plans a session for a machine group: date and time, trainer,
//! places, and how many days the permission holds. Members sign up (and off, until it starts). The
//! trainer, or a host, ticks who passed; they get permission to use the group's machines until that
//! many days from then. A longer or higher permission they already hold stays. Shown as a card on
//! Space → Permissions.

use crate::access::{Access, Level, Role, actions};
use crate::pages::space_page::local_minute;
use crate::{Store, escape, failed};
use axum::{
    Form, Router,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::post,
};
use serde::Deserialize;

pub fn routes() -> Router<Store> {
    Router::new()
        .route("/trainings", post(plan))
        .route("/trainings/{session}/remove", post(remove))
        .route("/trainings/{session}/join", post(join))
        .route("/trainings/{session}/leave", post(leave))
        .route("/trainings/{session}/passed/{user}", post(passed))
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Session {
    pub id: i64,
    pub group_id: i64,
    pub group: String,
    pub title: String,
    pub starts_at: i64,
    pub trainer: i64,
    pub places: i32,
    pub valid_days: i32,
    /// (user, passed at).
    pub people: Vec<(i64, Option<i64>)>,
}

/// The space's sessions, the latest first.
pub(crate) async fn sessions(store: &Store, space: i64) -> sqlx::Result<Vec<Session>> {
    let (rows, people) = crate::stock::in_space!(store, space, |w| async {
        let rows = sqlx::query_as::<_, (i64, i64, String, String, i64, i64, i32, i32)>(
            "SELECT s.id, s.group_id, g.name, s.title, unix_seconds(s.starts_at), s.trainer_id,
                    s.places, s.valid_days
               FROM training_sessions s JOIN machine_groups g ON g.id = s.group_id
              ORDER BY s.starts_at DESC, s.id DESC",
        )
        .fetch_all(w.c())
        .await?;
        let people = sqlx::query_as::<_, (i64, i64, Option<i64>)>(
            "SELECT session_id, user_id, unix_seconds(passed_at) FROM training_participants
              ORDER BY signed_at, user_id",
        )
        .fetch_all(w.c())
        .await?;
        Ok::<_, sqlx::Error>((rows, people))
    })
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(id, group_id, group, title, starts_at, trainer, places, valid_days)| Session {
                id,
                group_id,
                group,
                title,
                starts_at,
                trainer,
                places,
                valid_days,
                people: people
                    .iter()
                    .filter(|(s, ..)| *s == id)
                    .map(|(_, u, p)| (*u, *p))
                    .collect(),
            },
        )
        .collect())
}

async fn session(store: &Store, space: i64, id: i64) -> sqlx::Result<Option<Session>> {
    Ok(sessions(store, space)
        .await?
        .into_iter()
        .find(|s| s.id == id))
}

/// What a planned session is.
pub(crate) struct Plan<'a> {
    pub group: i64,
    pub title: &'a str,
    pub starts_at: i64,
    pub trainer: i64,
    pub places: i32,
    pub valid_days: i32,
}

pub(crate) async fn add(store: &Store, space: i64, plan: &Plan<'_>, by: i64) -> sqlx::Result<i64> {
    crate::stock::in_space!(store, space, |w| async {
        sqlx::query_scalar(
            "INSERT INTO training_sessions
                 (space_id, group_id, title, starts_at, trainer_id, places, valid_days, created_by)
             VALUES ($1, $2, $3, at_unix($4), $5, $6, $7, $8) RETURNING id",
        )
        .bind(space)
        .bind(plan.group)
        .bind(plan.title)
        .bind(plan.starts_at)
        .bind(plan.trainer)
        .bind(plan.places)
        .bind(plan.valid_days)
        .bind(by)
        .fetch_one(w.c())
        .await
    })
    .await
}

pub(crate) async fn delete(store: &Store, space: i64, id: i64) -> sqlx::Result<bool> {
    let n = crate::stock::in_space!(store, space, |w| async {
        sqlx::query("DELETE FROM training_sessions WHERE id = $1")
            .bind(id)
            .execute(w.c())
            .await
    })
    .await?;
    Ok(n.rows_affected() > 0)
}

/// Signs `user` up, if the session has not started and has a place left.
pub(crate) async fn sign_up(
    store: &Store,
    space: i64,
    id: i64,
    user: i64,
    now: i64,
) -> sqlx::Result<Result<(), &'static str>> {
    let Some(s) = session(store, space, id).await? else {
        return Ok(Err("no such training"));
    };
    if s.starts_at <= now {
        return Ok(Err("this training has started"));
    }
    if s.people.iter().any(|(u, _)| *u == user) {
        return Ok(Ok(()));
    }
    // The places counted in the insert itself, so two signing up at once do not overfill it.
    let added = crate::stock::in_space!(store, space, |w| async {
        sqlx::query(
            "INSERT INTO training_participants (session_id, space_id, user_id)
             SELECT $1, $2, $3 FROM training_sessions s
              WHERE s.id = $1
                AND (SELECT count(*) FROM training_participants p WHERE p.session_id = $1) < s.places
             ON CONFLICT DO NOTHING",
        )
        .bind(id)
        .bind(space)
        .bind(user)
        .execute(w.c())
        .await
    })
    .await?;
    if added.rows_affected() == 0 {
        return Ok(Err("this training is full"));
    }
    Ok(Ok(()))
}

/// Signs `user` off, until the session starts.
pub(crate) async fn sign_off(
    store: &Store,
    space: i64,
    id: i64,
    user: i64,
    now: i64,
) -> sqlx::Result<Result<(), &'static str>> {
    let Some(s) = session(store, space, id).await? else {
        return Ok(Err("no such training"));
    };
    if s.starts_at <= now {
        return Ok(Err("this training has started"));
    }
    crate::stock::in_space!(store, space, |w| async {
        sqlx::query("DELETE FROM training_participants WHERE session_id = $1 AND user_id = $2")
            .bind(id)
            .bind(user)
            .execute(w.c())
            .await
    })
    .await?;
    Ok(Ok(()))
}

/// Ticks `user` as passed and gives them use of the session's group until `valid_days` from now.
/// A grant they hold on the group stays as it is if it has at least use and lasts at least as long
/// (or has no end); otherwise the training's grant replaces it. Nothing is merged. Ticking someone
/// who passed already changes nothing (false).
pub(crate) async fn pass(
    store: &Store,
    space: i64,
    s: &Session,
    user: i64,
    by: i64,
    now: i64,
) -> sqlx::Result<bool> {
    let until = now + i64::from(s.valid_days) * 86_400;
    let note = format!("passed training: {}", s.title);
    crate::stock::in_space!(store, space, |w| async {
        let ticked = sqlx::query(
            "UPDATE training_participants SET passed_at = at_unix($3)
              WHERE session_id = $1 AND user_id = $2 AND passed_at IS NULL",
        )
        .bind(s.id)
        .bind(user)
        .bind(now)
        .execute(w.c())
        .await?;
        if ticked.rows_affected() == 0 {
            return Ok::<_, sqlx::Error>(false);
        }
        sqlx::query(
            "INSERT INTO action_grants (space_id, group_id, user_id, actions, granted_by, granted_at, expires_at, note)
             VALUES ($1, $2, $3, $4, $5, at_unix($6), at_unix($7), $8)
             ON CONFLICT (group_id, user_id) WHERE group_id IS NOT NULL DO UPDATE SET
                 actions = excluded.actions, granted_by = excluded.granted_by,
                 granted_at = excluded.granted_at, expires_at = excluded.expires_at, note = excluded.note
             WHERE NOT (action_grants.actions & excluded.actions = excluded.actions
                        AND (action_grants.expires_at IS NULL OR action_grants.expires_at >= excluded.expires_at))",
        )
        .bind(space)
        .bind(s.group_id)
        .bind(user)
        .bind(actions::level_actions(Level::Use))
        .bind(by)
        .bind(now)
        .bind(until)
        .bind(&note)
        .execute(w.c())
        .await?;
        Ok(true)
    })
    .await
}

fn button(action: &str, label: &str, done: &str) -> String {
    format!(
        r#"<form method="post" action="{action}" data-async data-then="reload" data-done="{done}"><span class="fw"><button class="btn small ghost">{label}</button></span></form>"#,
        action = escape(action),
        label = escape(label),
        done = escape(done)
    )
}

/// The *Trainings* card of Space → Permissions.
pub(crate) async fn card(store: &Store, access: &Access) -> Result<String, crate::store::BoxError> {
    let space = access.space;
    let staff = access.role >= Role::Host;
    let all = sessions(store, space).await?;
    let members = store.members(space).await?;
    let name_of = |user: i64| {
        members
            .iter()
            .find(|m| m.user_id == user)
            .map_or_else(|| format!("#{user}"), |m| m.display_name.clone())
    };
    let now = jiff::Timestamp::now().as_second();
    let mut list = String::new();
    for s in &all {
        let mine = s.people.iter().find(|(u, _)| *u == access.user_id);
        let started = s.starts_at <= now;
        let teaches = staff || s.trainer == access.user_id;
        let sign = match (started, mine) {
            (false, Some(_)) => button(
                &format!("/trainings/{}/leave", s.id),
                "Sign off",
                "Signed off",
            ),
            (false, None) if s.people.len() < s.places as usize => {
                button(&format!("/trainings/{}/join", s.id), "Sign up", "Signed up")
            }
            (false, None) => r#"<span class="muted">Full</span>"#.to_owned(),
            (true, Some((_, Some(_)))) => r#"<span class="muted">You passed</span>"#.to_owned(),
            (true, _) => String::new(),
        };
        let people = {
            let rows: String = s
                .people
                .iter()
                .map(|(user, passed)| {
                    let state = match passed {
                        Some(_) => r#"<span class="muted">passed</span>"#.to_owned(),
                        None if teaches && started && *user != access.user_id => button(
                            &format!("/trainings/{}/passed/{user}", s.id),
                            "Passed",
                            "Permission given",
                        ),
                        None => String::new(),
                    };
                    format!("<li>{}{state}</li>", escape(&name_of(*user)))
                })
                .collect();
            if rows.is_empty() {
                String::new()
            } else {
                format!(r#"<ul class="pchips">{rows}</ul>"#)
            }
        };
        let remove = if staff {
            button(&format!("/trainings/{}/remove", s.id), "Remove", "Removed")
        } else {
            String::new()
        };
        list += &format!(
            r#"<div class="row"><div><strong>{title}</strong> <span class="muted">· {group} · {when} · trainer {trainer} · {taken}/{places} places · permission for {days} days</span></div>{sign}{remove}</div>{people}"#,
            title = escape(&s.title),
            group = escape(&s.group),
            when = local_minute(s.starts_at),
            trainer = escape(&name_of(s.trainer)),
            taken = s.people.len(),
            places = s.places,
            days = s.valid_days,
        );
    }
    if list.is_empty() {
        list = r#"<p class="muted">No trainings planned.</p>"#.to_owned();
    }
    let form = if staff {
        let groups: String = store
            .groups(space)
            .await?
            .iter()
            .map(|g| format!(r#"<option value="{}">{}</option>"#, g.id, escape(&g.name)))
            .collect();
        let trainers: String = members
            .iter()
            .filter(|m| m.role >= Role::Member)
            .map(|m| {
                format!(
                    r#"<option value="{}"{}>{}</option>"#,
                    m.user_id,
                    if m.user_id == access.user_id {
                        " selected"
                    } else {
                        ""
                    },
                    escape(&m.display_name)
                )
            })
            .collect();
        format!(
            r#"<form method="post" action="/trainings" data-async data-then="reload" data-done="Planned" class="row twin"><input name="title" required placeholder="Title" aria-label="Title"><select name="group" required aria-label="Machine group">{groups}</select><input type="datetime-local" name="starts" required aria-label="Starts"><select name="trainer" aria-label="Trainer">{trainers}</select><input type="number" name="places" min="1" value="4" required aria-label="Places"><input type="number" name="days" min="1" value="365" required aria-label="Permission for days"><span class="fw"><button class="btn small ghost">Plan training</button></span></form>"#
        )
    } else {
        String::new()
    };
    Ok(format!(
        r#"<section class="card"><h2>Trainings</h2>{list}{form}</section>"#
    ))
}

#[derive(Deserialize)]
struct PlanForm {
    title: String,
    group: i64,
    /// `datetime-local`, in the space's time zone.
    starts: String,
    trainer: i64,
    places: i32,
    days: i32,
}

/// A `datetime-local` value in the zone `zone` (an unknown zone counts as UTC).
fn local_to_unix(zone: &str, value: &str) -> Option<i64> {
    let tz = jiff::tz::TimeZone::get(zone).unwrap_or(jiff::tz::TimeZone::UTC);
    let civil: jiff::civil::DateTime = value.parse().ok()?;
    civil.to_zoned(tz).ok().map(|z| z.timestamp().as_second())
}

async fn plan(access: Access, State(store): State<Store>, Form(form): Form<PlanForm>) -> Response {
    let space = access.space;
    let title = form.title.trim();
    if title.is_empty() || form.places < 1 || form.days < 1 {
        return (
            StatusCode::BAD_REQUEST,
            "a training needs a title, at least 1 place and at least 1 day",
        )
            .into_response();
    }
    let zone = match crate::stock::in_space!(&store, space, |w| async {
        sqlx::query_scalar::<_, Option<String>>("SELECT time_zone FROM spaces WHERE id = $1")
            .bind(space)
            .fetch_optional(w.c())
            .await
    })
    .await
    {
        Ok(z) => z.flatten().unwrap_or_else(|| "UTC".to_owned()),
        Err(error) => return failed(error),
    };
    let Some(starts_at) = local_to_unix(&zone, &form.starts) else {
        return (StatusCode::BAD_REQUEST, "starts: a date and time").into_response();
    };
    match store.group_name(space, form.group).await {
        Ok(Some(_)) => {}
        Ok(None) => return (StatusCode::NOT_FOUND, "no such group").into_response(),
        Err(error) => return failed(error),
    }
    match store.members(space).await {
        Ok(m) if m.iter().any(|m| m.user_id == form.trainer) => {}
        Ok(_) => return (StatusCode::BAD_REQUEST, "the trainer is not a member").into_response(),
        Err(error) => return failed(error),
    }
    let plan = Plan {
        group: form.group,
        title,
        starts_at,
        trainer: form.trainer,
        places: form.places,
        valid_days: form.days,
    };
    match add(&store, space, &plan, access.user_id).await {
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => failed(error),
    }
}

async fn remove(access: Access, State(store): State<Store>, Path(id): Path<i64>) -> Response {
    match delete(&store, access.space, id).await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => (StatusCode::NOT_FOUND, "no such training").into_response(),
        Err(error) => failed(error),
    }
}

fn answer(done: sqlx::Result<Result<(), &'static str>>) -> Response {
    match done {
        Ok(Ok(())) => StatusCode::NO_CONTENT.into_response(),
        Ok(Err(text @ "no such training")) => (StatusCode::NOT_FOUND, text).into_response(),
        Ok(Err(text)) => (StatusCode::CONFLICT, text).into_response(),
        Err(error) => failed(error),
    }
}

async fn join(access: Access, State(store): State<Store>, Path(id): Path<i64>) -> Response {
    let now = jiff::Timestamp::now().as_second();
    answer(sign_up(&store, access.space, id, access.user_id, now).await)
}

async fn leave(access: Access, State(store): State<Store>, Path(id): Path<i64>) -> Response {
    let now = jiff::Timestamp::now().as_second();
    answer(sign_off(&store, access.space, id, access.user_id, now).await)
}

/// The trainer or a host ticks a participant passed; never their own row.
async fn passed(
    access: Access,
    State(store): State<Store>,
    Path((id, user)): Path<(i64, i64)>,
) -> Response {
    let s = match session(&store, access.space, id).await {
        Ok(Some(s)) => s,
        Ok(None) => return (StatusCode::NOT_FOUND, "no such training").into_response(),
        Err(error) => return failed(error),
    };
    if s.trainer != access.user_id && access.role < Role::Host {
        return (
            StatusCode::FORBIDDEN,
            "only the trainer or a host ticks who passed",
        )
            .into_response();
    }
    if user == access.user_id {
        return (StatusCode::FORBIDDEN, "nobody ticks their own row").into_response();
    }
    if !s.people.iter().any(|(u, _)| *u == user) {
        return (StatusCode::NOT_FOUND, "not signed up for this training").into_response();
    }
    let now = jiff::Timestamp::now().as_second();
    if s.starts_at > now {
        return (
            StatusCode::CONFLICT,
            "who passed is ticked once the training has started",
        )
            .into_response();
    }
    match pass(&store, access.space, &s, user, access.user_id, now).await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => (StatusCode::CONFLICT, "already ticked as passed").into_response(),
        Err(error) => failed(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_local_time_is_read_in_the_spaces_zone() {
        // 19:00 in Amsterdam in December is 18:00 UTC.
        assert_eq!(
            local_to_unix("Europe/Amsterdam", "2026-12-15T19:00"),
            Some(1_797_357_600)
        );
        assert_eq!(
            local_to_unix("UTC", "2026-12-15T19:00"),
            Some(1_797_361_200)
        );
        assert_eq!(local_to_unix("UTC", "tomorrow"), None);
    }

    /// Sign up until full and until it starts; passing gives use of the group with an end, keeps a
    /// longer grant's end, and replaces an ended one.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn passing_a_training_gives_a_dated_permission(pool: sqlx::PgPool) {
        let store = crate::store::Store::for_test(&pool).await;
        let (space, _m, _) = store.add_test_machine("prusa/mk3s", None).await;
        let group = store
            .create_group(space, "Printers", Some("all"))
            .await
            .unwrap();
        let mut u = Vec::new();
        for name in ["t", "a", "b", "c", "d"] {
            let user = store.create_user(name, name, "x", false).await.unwrap();
            store.set_membership(user, space, "member").await.unwrap();
            u.push(user);
        }
        let (trainer, a, b, c, d) = (u[0], u[1], u[2], u[3], u[4]);
        let now = 1_800_000_000;
        let plan = Plan {
            group,
            title: "Printer intro",
            starts_at: now + 3600,
            trainer,
            places: 2,
            valid_days: 30,
        };
        let id = add(&store, space, &plan, 1).await.unwrap();
        assert_eq!(sign_up(&store, space, id, a, now).await.unwrap(), Ok(()));
        assert_eq!(
            sign_up(&store, space, id, a, now).await.unwrap(),
            Ok(()),
            "again"
        );
        assert_eq!(sign_up(&store, space, id, b, now).await.unwrap(), Ok(()));
        assert_eq!(
            sign_up(&store, space, id, c, now).await.unwrap(),
            Err("this training is full")
        );
        assert_eq!(sign_off(&store, space, id, b, now).await.unwrap(), Ok(()));
        assert_eq!(sign_up(&store, space, id, c, now).await.unwrap(), Ok(()));
        assert_eq!(
            sign_off(&store, space, id, c, now + 3600).await.unwrap(),
            Err("this training has started")
        );

        // c already holds operate on the group without end; a holds nothing.
        store
            .set_group_grant(space, group, c, Level::Operate, 1, None)
            .await
            .unwrap();
        let s = session(&store, space, id).await.unwrap().unwrap();
        let at = now + 4000;
        assert!(pass(&store, space, &s, a, trainer, at).await.unwrap());
        assert!(pass(&store, space, &s, c, trainer, at).await.unwrap());
        let grants = store
            .groups(space)
            .await
            .unwrap()
            .into_iter()
            .find(|g| g.id == group)
            .unwrap()
            .grants;
        let of = |u: i64| grants.iter().find(|g| g.user_id == u).unwrap().clone();
        assert_eq!(of(a).level, Level::Use);
        assert_eq!(of(a).expires_at, Some(at + 30 * 86_400));
        assert_eq!(of(c).level, Level::Operate);
        assert_eq!(of(c).expires_at, None);
        let s = session(&store, space, id).await.unwrap().unwrap();
        assert_eq!(s.people, vec![(a, Some(at)), (c, Some(at))]);

        // An ended operate grant is replaced by the training's use.
        store
            .set_group_grant(space, group, d, Level::Operate, 1, Some(at - 1))
            .await
            .unwrap();
        crate::stock::in_space!(&store, space, |w| async {
            sqlx::query(
                "INSERT INTO training_participants (session_id, space_id, user_id) VALUES ($1, $2, $3)",
            )
            .bind(id)
            .bind(space)
            .bind(d)
            .execute(w.c())
            .await
        })
        .await
        .unwrap();
        assert!(pass(&store, space, &s, d, trainer, at).await.unwrap());
        let grants = store
            .groups(space)
            .await
            .unwrap()
            .into_iter()
            .find(|g| g.id == group)
            .unwrap()
            .grants;
        let five = grants.iter().find(|g| g.user_id == d).unwrap();
        assert_eq!(five.level, Level::Use);
        assert_eq!(five.expires_at, Some(at + 30 * 86_400));

        // Ticked again later: nothing changes, the end is not pushed out.
        assert!(!pass(&store, space, &s, a, trainer, at + 999).await.unwrap());
        let grants = store
            .groups(space)
            .await
            .unwrap()
            .into_iter()
            .find(|g| g.id == group)
            .unwrap()
            .grants;
        let of = |u: i64| grants.iter().find(|g| g.user_id == u).unwrap().clone();
        assert_eq!(of(a).expires_at, Some(at + 30 * 86_400));

        // Operate ending sooner, and view without end: neither covers the training's use for as
        // long, so the training's grant replaces each; nothing is merged or made endless.
        for (user, level, end) in [
            (b, Level::Operate, Some(at + 86_400)),
            (trainer, Level::View, None),
        ] {
            store
                .set_group_grant(space, group, user, level, 1, end)
                .await
                .unwrap();
            crate::stock::in_space!(&store, space, |w| async {
                sqlx::query(
                    "INSERT INTO training_participants (session_id, space_id, user_id) VALUES ($1, $2, $3)
                     ON CONFLICT DO NOTHING",
                )
                .bind(id)
                .bind(space)
                .bind(user)
                .execute(w.c())
                .await
            })
            .await
            .unwrap();
            assert!(pass(&store, space, &s, user, 1, at).await.unwrap());
        }
        let grants = store
            .groups(space)
            .await
            .unwrap()
            .into_iter()
            .find(|g| g.id == group)
            .unwrap()
            .grants;
        let of = |u: i64| grants.iter().find(|g| g.user_id == u).unwrap().clone();
        for user in [b, trainer] {
            assert_eq!(of(user).level, Level::Use);
            assert_eq!(of(user).expires_at, Some(at + 30 * 86_400));
        }

        assert!(delete(&store, space, id).await.unwrap());
        assert!(sessions(&store, space).await.unwrap().is_empty());
    }
}
