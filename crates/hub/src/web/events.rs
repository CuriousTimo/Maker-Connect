//! `GET /api/v1/events` (design api.md, "The SSE envelope"; decisions/20261119-event-order.md): one SSE
//! stream of the space's stored facts, each sent only to a subscriber holding `device.view` on its source
//! (through `device_access`, capped by the caller's role), narrowed by `?types=`; `Last-Event-ID` resumes.
//!
//! Not here yet: the per-device state snapshot on resume and live state patches (they need `devices.state`
//! and `state_rev`, steps 4-5); event types beyond the door log's (OQ-13).

use crate::Store;
use crate::access::{Access, actions};
use crate::store::events::Fact;
use axum::{
    extract::{Query, State},
    http::HeaderMap,
    response::sse::{Event, KeepAlive, Sse},
};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::{broadcast, mpsc};

#[derive(serde::Deserialize)]
pub(crate) struct EventsQuery {
    /// Comma-separated event types; none: every type.
    types: Option<String>,
}

/// What a subscriber may see, read again whenever the space's `authz_epoch` moves.
struct Seen {
    epoch: i64,
    machines: HashMap<String, actions::Actions>,
}

impl Seen {
    async fn read(store: &Store, access: &Access) -> Option<Seen> {
        // A subscriber whose membership is gone sees nothing more.
        store.role_of(access.user_id, access.space).await.ok()??;
        let epoch = store.authz_epoch(access.space).await.ok()?;
        let grants = store.grants_of(access).await.ok()?;
        let cap = actions::role_device_cap(access.role);
        let machines = grants
            .machine_ids()
            .map(|m| (m.clone(), grants.actions(m) & cap))
            .collect();
        Some(Seen { epoch, machines })
    }

    fn may(&self, fact: &Fact) -> bool {
        self.machines
            .get(&fact.source)
            .is_some_and(|a| a & actions::DEVICE_VIEW != 0)
    }
}

fn envelope(fact: &Fact, space_uid: &str) -> Event {
    let data = serde_json::json!({
        "seq": fact.seq,
        "type": fact.kind,
        "time": crate::dates::iso(fact.at),
        "space_id": space_uid,
        "source": fact.source,
        "origin": fact.origin,
        "data": fact.data,
    });
    Event::default()
        .id(fact.seq.to_string())
        .event(&fact.kind)
        .data(data.to_string())
}

fn reset() -> Event {
    Event::default()
        .event("stream.reset")
        .data(r#"{"type":"stream.reset"}"#)
}

pub(crate) async fn events(
    access: Access,
    State(store): State<Store>,
    Query(query): Query<EventsQuery>,
    headers: HeaderMap,
) -> Sse<impl futures_util::Stream<Item = Result<Event, std::convert::Infallible>>> {
    let types: Option<Vec<String>> = query
        .types
        .map(|t| t.split(',').map(|t| t.trim().to_owned()).collect());
    let after: Option<i64> = headers
        .get("last-event-id")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse().ok());
    // Subscribed before anything is read, so nothing committed meanwhile is lost.
    let live = store.subscribe_events();
    let (tx, rx) = mpsc::channel::<Event>(64);
    tokio::spawn(feed(store, access, types, after, live, tx));
    let stream =
        futures_util::stream::unfold(
            rx,
            |mut rx| async move { rx.recv().await.map(|e| (Ok(e), rx)) },
        );
    Sse::new(stream).keep_alive(KeepAlive::default())
}

/// Sends the stored facts above `after`, then the live ones above the last sent, each as the
/// subscriber may see it; ends when the subscriber goes or may see the space no more.
async fn feed(
    store: Store,
    access: Access,
    types: Option<Vec<String>>,
    after: Option<i64>,
    mut live: broadcast::Receiver<Arc<Fact>>,
    tx: mpsc::Sender<Event>,
) {
    let wanted = |f: &Fact| types.as_ref().is_none_or(|t| t.contains(&f.kind));
    let Ok(uid) = store.space_uid(access.space).await else {
        return;
    };
    let Some(mut seen) = Seen::read(&store, &access).await else {
        let _ = tx.send(reset()).await;
        return;
    };
    let mut last = 0;
    if let Some(after) = after {
        // An id no longer kept in the space (the year's retention dropped it): reload.
        // ponytail: "older than the retention" read as below the oldest seq the space still keeps; a
        // client whose last fact just aged out reloads once more than needed.
        let kept = store.oldest_fact(access.space).await;
        if after > 0 && !kept.is_ok_and(|o| o.is_some_and(|o| after >= o)) {
            let _ = tx.send(reset()).await;
            return;
        }
        last = after;
        loop {
            let Ok(facts) = store.facts_after(access.space, last, 500).await else {
                return;
            };
            let more = facts.len() == 500;
            for f in facts {
                last = f.seq;
                if wanted(&f) && seen.may(&f) && tx.send(envelope(&f, &uid)).await.is_err() {
                    return;
                }
            }
            if !more {
                break;
            }
        }
    }
    loop {
        let f = tokio::select! {
            got = live.recv() => match got {
                Ok(f) => f,
                // Too far behind to keep the order: the client reloads.
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    let _ = tx.send(reset()).await;
                    return;
                }
                Err(broadcast::error::RecvError::Closed) => return,
            },
            () = tx.closed() => return,
        };
        if f.space != access.space || f.seq <= last {
            continue;
        }
        last = f.seq;
        if store
            .authz_epoch(access.space)
            .await
            .is_ok_and(|e| e != seen.epoch)
        {
            match Seen::read(&store, &access).await {
                Some(s) => seen = s,
                None => {
                    let _ = tx.send(reset()).await;
                    return;
                }
            }
        }
        if wanted(&f) && seen.may(&f) && tx.send(envelope(&f, &uid)).await.is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::Store;
    use crate::access::Role;
    use axum::body::{Body, BodyDataStream};
    use futures_util::StreamExt;
    use std::time::Duration;
    use tower::ServiceExt;

    /// An open event stream: what has arrived so far, as text.
    struct Stream {
        body: BodyDataStream,
        text: String,
    }

    impl Stream {
        /// The ids of every event arrived so far, reading for `wait`.
        async fn ids(&mut self, wait: Duration) -> Vec<i64> {
            let end = tokio::time::Instant::now() + wait;
            while let Ok(Some(Ok(chunk))) = tokio::time::timeout_at(end, self.body.next()).await {
                self.text.push_str(&String::from_utf8_lossy(&chunk));
            }
            self.text
                .lines()
                .filter_map(|l| l.strip_prefix("id:"))
                .map(|v| v.trim().parse().unwrap())
                .collect()
        }
    }

    async fn open(app: &axum::Router, cookie: &str, after: Option<i64>, query: &str) -> Stream {
        let mut request =
            axum::http::Request::get(format!("/api/v1/events{query}")).header("cookie", cookie);
        if let Some(after) = after {
            request = request.header("last-event-id", after.to_string());
        }
        let response = app
            .clone()
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        Stream {
            body: response.into_body().into_data_stream(),
            text: String::new(),
        }
    }

    struct World {
        store: Store,
        app: axum::Router,
        space: i64,
        a: String,
        b: String,
        /// Guest, member, admin, owner: their user and cookie.
        people: Vec<(Role, i64, String)>,
    }

    async fn world(pool: &sqlx::PgPool) -> World {
        let store = Store::for_test(pool).await;
        tokio::spawn(crate::store::events::relay(store.clone()));
        let app = crate::app(store.clone());
        let olga = store.create_user("olga", "Olga", "x", false).await.unwrap();
        let (_, space) = store
            .create_organisation("Fablab", "Werkplaats", olga)
            .await
            .unwrap();
        let mk3s = crate::profiles::find("prusa/mk3s").unwrap();
        let a = store.add_virtual(space, mk3s).await.unwrap();
        let b = store.add_virtual(space, mk3s).await.unwrap();
        let mut people = Vec::new();
        for role in [Role::Guest, Role::Member, Role::Admin, Role::Owner] {
            let user = if role == Role::Owner {
                olga
            } else {
                let u = store
                    .create_user(role.as_str(), "x", "x", false)
                    .await
                    .unwrap();
                store.set_membership(u, space, role.as_str()).await.unwrap();
                u
            };
            let session = store
                .create_session(user, Some(space), "", "")
                .await
                .unwrap();
            people.push((role, user, format!("{}={session}", crate::auth::COOKIE)));
        }
        World {
            store,
            app,
            space,
            a,
            b,
            people,
        }
    }

    /// A fact on `source`; its seq.
    async fn fact(w: &World, source: &str, kind: &str) -> i64 {
        w.store
            .add_event(w.space, kind, source, None, serde_json::json!({}))
            .await
            .unwrap();
        w.store
            .facts_after(w.space, 0, 10_000)
            .await
            .unwrap()
            .last()
            .unwrap()
            .seq
    }

    /// Per role, an event goes only to who holds `device.view` on its source (today every role of the
    /// space, guests too); `?types=` narrows; another space's events never arrive; when the epoch moves
    /// the filter follows: a row without `device.view` stops that device's events.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn the_stream_is_filtered_per_role(pool: sqlx::PgPool) {
        let w = world(&pool).await;
        let mut streams = Vec::new();
        for (role, _, cookie) in &w.people {
            streams.push((*role, open(&w.app, cookie, None, "").await));
        }
        let mut narrow = open(&w.app, &w.people[0].2, None, "?types=door.closed").await;
        let (_, other) = w
            .store
            .create_organisation("Elders", "Elders", w.people[3].1)
            .await
            .unwrap();
        let mk3s = crate::profiles::find("prusa/mk3s").unwrap();
        let elsewhere = w.store.add_virtual(other, mk3s).await.unwrap();
        w.store
            .add_event(
                other,
                "door.opened",
                &elsewhere,
                None,
                serde_json::json!({}),
            )
            .await
            .unwrap();
        let on_a = fact(&w, &w.a, "door.opened").await;
        let on_b = fact(&w, &w.b, "door.closed").await;
        for (role, stream) in &mut streams {
            assert_eq!(
                stream.ids(Duration::from_secs(2)).await,
                [on_a, on_b],
                "{role:?}"
            );
        }
        assert_eq!(narrow.ids(Duration::from_millis(200)).await, [on_b]);
        // The guest loses device.view on `a`, and the epoch moves.
        let guest = w.people[0].1;
        sqlx::query("UPDATE device_access SET actions = 0 WHERE user_id = $1 AND machine_id = $2")
            .bind(guest)
            .bind(&w.a)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("UPDATE authz_epoch SET epoch = epoch + 1 WHERE space_id = $1")
            .bind(w.space)
            .execute(&pool)
            .await
            .unwrap();
        let again_a = fact(&w, &w.a, "door.opened").await;
        let again_b = fact(&w, &w.b, "door.opened").await;
        assert_eq!(
            streams[0].1.ids(Duration::from_secs(2)).await,
            [on_a, on_b, again_b]
        );
        assert_eq!(
            streams[1].1.ids(Duration::from_secs(1)).await,
            [on_a, on_b, again_a, again_b]
        );
    }

    /// Resume: a subscriber disconnects, events happen, it reconnects with the last id it had and gets
    /// exactly the facts after it, in order, then the live ones; an id no longer kept gets
    /// `stream.reset`.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_subscriber_resumes_from_its_last_id(pool: sqlx::PgPool) {
        let w = world(&pool).await;
        let cookie = w.people[1].2.clone();
        let mut first = open(&w.app, &cookie, None, "").await;
        let one = fact(&w, &w.a, "door.opened").await;
        assert_eq!(first.ids(Duration::from_secs(2)).await, [one]);
        drop(first);
        // While away.
        let two = fact(&w, &w.a, "door.closed").await;
        let three = fact(&w, &w.b, "door.opened").await;
        let mut again = open(&w.app, &cookie, Some(one), "").await;
        let four = fact(&w, &w.b, "door.closed").await;
        assert_eq!(again.ids(Duration::from_secs(2)).await, [two, three, four]);
        // `one` no longer kept: the oldest is `two`, so resuming from `one` resets.
        sqlx::query("DELETE FROM event WHERE seq = $1")
            .bind(one)
            .execute(&pool)
            .await
            .unwrap();
        let mut stale = open(&w.app, &cookie, Some(one), "").await;
        stale.ids(Duration::from_millis(500)).await;
        assert!(stale.text.contains("event: stream.reset"), "{}", stale.text);
    }
}
