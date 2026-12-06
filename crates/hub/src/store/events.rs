//! Events (design database.md "Events and history"): what happened in a space, kept a year. Today the
//! door log (part 7): a door opened or closed, a lock's Open pressed.
//!
//! Order (decisions/20261119-event-order.md): a fact is written under one advisory lock, so `seq` order
//! is commit order, and the writing transaction only `NOTIFY`s; one relay ([`relay`]) reads the committed
//! facts above the last it published, in order, and is the only publisher on the bus.

use super::pg::Bypass;
use super::{BoxError, Store};

/// The key of the one advisory lock under which `seq` is taken (decisions/20261119-event-order.md).
const EVENT_LOCK: i64 = 0x4d43_4556;
/// The channel a writing transaction notifies at its commit.
const CHANNEL: &str = "mc_event";

/// An event as a page shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub at: i64,
    pub kind: String,
    pub source: String,
    pub origin: Option<serde_json::Value>,
    pub data: serde_json::Value,
}

/// A stored fact as the bus and the event stream carry it (design api.md, "The SSE envelope").
#[derive(Debug, Clone, PartialEq)]
pub struct Fact {
    pub seq: i64,
    pub space: i64,
    pub at: i64,
    pub kind: String,
    pub source: String,
    pub origin: Option<serde_json::Value>,
    pub data: serde_json::Value,
}

/// A door opened: `door.opened`; closed: `door.closed`; Open pressed: `lock.open`.
pub const DOOR_OPENED: &str = "door.opened";
pub const DOOR_CLOSED: &str = "door.closed";
pub const LOCK_OPEN: &str = "lock.open";

type FactRow = (
    i64,
    i64,
    i64,
    String,
    String,
    Option<serde_json::Value>,
    serde_json::Value,
);

fn fact((seq, space, at, kind, source, origin, data): FactRow) -> Fact {
    Fact {
        seq,
        space,
        at,
        kind,
        source,
        origin,
        data,
    }
}

impl Store {
    /// Records an event of the space; the relay publishes it once committed.
    pub async fn add_event(
        &self,
        space: i64,
        kind: &str,
        source: &str,
        origin: Option<serde_json::Value>,
        data: serde_json::Value,
    ) -> Result<(), BoxError> {
        let mut tx = self.pg().space(space).await?;
        sqlx::query("SELECT pg_advisory_xact_lock($1)")
            .bind(EVENT_LOCK)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO event (time, seq, space_id, type, source, origin, data)
             VALUES (now(), nextval('event_seq'), $1, $2, $3, $4, $5)",
        )
        .bind(space)
        .bind(kind)
        .bind(source)
        .bind(origin)
        .bind(data)
        .execute(&mut *tx)
        .await?;
        sqlx::query("SELECT pg_notify($1, '')")
            .bind(CHANNEL)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    /// The space's newest events, of one source or of all, newest first.
    pub async fn events(
        &self,
        space: i64,
        source: Option<&str>,
        limit: i64,
    ) -> Result<Vec<Event>, BoxError> {
        let mut tx = self.pg().space(space).await?;
        let rows: Vec<(
            i64,
            String,
            String,
            Option<serde_json::Value>,
            serde_json::Value,
        )> = sqlx::query_as(
            "SELECT unix_seconds(time), type, source, origin, data FROM event
                  WHERE space_id = $1 AND ($2::text IS NULL OR source = $2)
                  ORDER BY time DESC, seq DESC LIMIT $3",
        )
        .bind(space)
        .bind(source)
        .bind(limit)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(rows
            .into_iter()
            .map(|(at, kind, source, origin, data)| Event {
                at,
                kind,
                source,
                origin,
                data,
            })
            .collect())
    }

    /// The space's stored facts above `after`, in `seq` order (a resume), at most `limit`.
    pub async fn facts_after(
        &self,
        space: i64,
        after: i64,
        limit: i64,
    ) -> Result<Vec<Fact>, BoxError> {
        let mut tx = self.pg().space(space).await?;
        let rows: Vec<FactRow> = sqlx::query_as(
            "SELECT seq, space_id, unix_seconds(time), type, source, origin, data FROM event
                  WHERE space_id = $1 AND seq > $2 ORDER BY seq LIMIT $3",
        )
        .bind(space)
        .bind(after)
        .bind(limit)
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(rows.into_iter().map(fact).collect())
    }

    /// The oldest `seq` still kept in the space (the year's retention drops older ones); `None`: none.
    pub async fn oldest_fact(&self, space: i64) -> Result<Option<i64>, BoxError> {
        let mut tx = self.pg().space(space).await?;
        let seq: Option<i64> = sqlx::query_scalar("SELECT min(seq) FROM event WHERE space_id = $1")
            .bind(space)
            .fetch_one(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(seq)
    }

    /// The space's `authz_epoch` (0 before its first rebuild).
    pub async fn authz_epoch(&self, space: i64) -> Result<i64, BoxError> {
        let mut tx = self.pg().space(space).await?;
        let epoch: Option<i64> =
            sqlx::query_scalar("SELECT epoch FROM authz_epoch WHERE space_id = $1")
                .bind(space)
                .fetch_optional(&mut *tx)
                .await?;
        tx.commit().await?;
        Ok(epoch.unwrap_or(0))
    }

    /// Stored facts from now on, from the relay.
    pub fn subscribe_events(&self) -> tokio::sync::broadcast::Receiver<std::sync::Arc<Fact>> {
        self.inner.events.subscribe()
    }

    /// Publishes every committed fact above `last`, in order; the new last.
    async fn publish_after(&self, last: i64) -> Result<i64, BoxError> {
        let rows: Vec<FactRow> = sqlx::query_as(
            "SELECT seq, space_id, unix_seconds(time), type, source, origin, data FROM event
                  WHERE seq > $1 ORDER BY seq LIMIT 1000",
        )
        .bind(last)
        .fetch_all(self.pg().admin(Bypass::Writer))
        .await?;
        let mut last = last;
        for row in rows {
            let f = fact(row);
            last = f.seq;
            let _ = self.inner.events.send(std::sync::Arc::new(f));
        }
        Ok(last)
    }

    /// The highest `seq` stored; where the relay starts.
    async fn last_fact(&self) -> Result<i64, BoxError> {
        Ok(
            sqlx::query_scalar::<_, Option<i64>>("SELECT max(seq) FROM event")
                .fetch_one(self.pg().admin(Bypass::Writer))
                .await?
                .unwrap_or(0),
        )
    }
}

/// The one relay (decisions/20261119-event-order.md): woken by each writing transaction's `NOTIFY`,
/// publishes the committed facts above the last it published, in `seq` order. It also reads every few
/// seconds, so a lost listening connection loses no fact.
pub async fn relay(store: Store) {
    let mut last = loop {
        match store.last_fact().await {
            Ok(last) => break last,
            Err(error) => {
                eprintln!("event relay: {error}");
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            }
        }
    };
    let mut listener = None;
    loop {
        if listener.is_none() {
            listener =
                match sqlx::postgres::PgListener::connect_with(store.pg().admin(Bypass::Writer))
                    .await
                {
                    Ok(mut l) => match l.listen(CHANNEL).await {
                        Ok(()) => Some(l),
                        Err(error) => {
                            eprintln!("event relay: {error}");
                            None
                        }
                    },
                    Err(error) => {
                        eprintln!("event relay: {error}");
                        None
                    }
                };
        }
        match store.publish_after(last).await {
            Ok(new) => last = new,
            Err(error) => eprintln!("event relay: {error}"),
        }
        let wait = tokio::time::sleep(std::time::Duration::from_secs(5));
        match listener.as_mut() {
            Some(l) => tokio::select! {
                got = l.recv() => if got.is_err() { listener = None },
                _ = wait => {}
            },
            None => wait.await,
        }
    }
}
