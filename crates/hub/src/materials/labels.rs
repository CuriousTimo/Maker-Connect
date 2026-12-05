//! Label stock (ours, owner 2026-12-05: "doe eerst die labels aan stock toevoegen"; not in Connect
//! Local): tape cassettes and label rolls the space has, each a medium a label printer's profile knows
//! (`GET /label-media`), with a location and a note; a person's favourite media; the medium each label
//! printer was told is loaded (`machines.media`, as on its Label tab).

use super::{MOUNT, not_found, problem, spools::notes_ok, stamp};
use crate::Store;
use crate::access::Access;
use axum::{
    Router,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{delete, get, put},
};
use serde_json::{Value as Json, json};
use sqlx::Row as _;

pub fn routes() -> Router<Store> {
    Router::new()
        .route(&format!("{MOUNT}/label-rolls"), get(rolls).post(add))
        .route(&format!("{MOUNT}/label-rolls/{{id}}"), delete(remove))
        .route(
            &format!("{MOUNT}/label-favourites"),
            put(favourite).delete(unfavourite),
        )
}

fn invalid(detail: &str) -> Response {
    problem(
        StatusCode::UNPROCESSABLE_ENTITY,
        "materials/LABEL_ROLL_INVALID",
        "the label roll was not accepted",
        detail,
    )
}

/// A medium some label printer's profile knows, by its brand and id.
fn known(brand: &str, id: &str) -> bool {
    crate::profiles::all().iter().any(|p| {
        p.kind == maker_connect_protocol::MachineKind::Label
            && p.brand == brand
            && p.media.iter().any(|m| m.id == id)
    })
}

/// The space's rolls, the caller's favourites and what each label printer has loaded.
async fn rolls(access: Access, State(store): State<Store>) -> Response {
    let user = access.user_id;
    let read = crate::stock::in_space!(&store, access.space, |w| async {
        let rolls = sqlx::query(
            "SELECT id, brand, media_id, location_id, notes, created_at FROM material_label_roll ORDER BY id",
        )
        .fetch_all(w.c())
        .await?;
        let favourites: Vec<(String, String)> = sqlx::query_as(
            "SELECT brand, media_id FROM material_label_favourite WHERE user_id = $1",
        )
        .bind(user)
        .fetch_all(w.c())
        .await?;
        let loaded: Vec<(String, Option<String>, Option<String>)> = sqlx::query_as(
            "SELECT name, profile, media FROM machines WHERE media IS NOT NULL ORDER BY name",
        )
        .fetch_all(w.c())
        .await?;
        Ok::<_, sqlx::Error>((rolls, favourites, loaded))
    });
    match read.await {
        Ok((rows, favourites, loaded)) => {
            let rolls: Vec<Json> = rows
                .iter()
                .map(|r| {
                    json!({"id": r.get::<i64, _>("id"), "brand": r.get::<String, _>("brand"),
                        "media_id": r.get::<String, _>("media_id"),
                        "location_id": r.get::<Option<i64>, _>("location_id"),
                        "notes": r.get::<String, _>("notes"), "created_at": r.get::<String, _>("created_at")})
                })
                .collect();
            let favourites: Vec<Json> = favourites
                .into_iter()
                .map(|(brand, media_id)| json!({"brand": brand, "media_id": media_id}))
                .collect();
            let loaded: Vec<Json> = loaded
                .into_iter()
                .filter_map(|(name, profile, media)| {
                    let p = crate::profiles::find(&profile?)?;
                    Some(json!({"machine": name, "brand": p.brand, "media_id": media?}))
                })
                .collect();
            axum::Json(json!({"rolls": rolls, "favourites": favourites, "loaded": loaded}))
                .into_response()
        }
        Err(error) => crate::failed(error),
    }
}

/// `{"brand", "media_id", "quantity": 1–100, "location_id"?, "notes"?}`: that many rolls; answers their ids.
async fn add(access: Access, State(store): State<Store>, body: axum::body::Bytes) -> Response {
    let Ok(Json::Object(sent)) = serde_json::from_slice::<Json>(&body) else {
        return invalid("the body is not a JSON object");
    };
    let text = |k: &str| {
        sent.get(k)
            .and_then(Json::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let (brand, media) = (text("brand"), text("media_id"));
    if !known(&brand, &media) {
        return invalid("no label printer knows that medium");
    }
    let Some(quantity) = sent
        .get("quantity")
        .and_then(Json::as_i64)
        .filter(|q| (1..=100).contains(q))
    else {
        return invalid("quantity is 1 to 100");
    };
    let Some(notes) = sent.get("notes").map_or(Some(String::new()), notes_ok) else {
        return invalid("notes are text of at most 2000 bytes");
    };
    let location = match sent.get("location_id") {
        None | Some(Json::Null) => None,
        Some(v) => match v.as_i64() {
            Some(l) => Some(l),
            None => return invalid("location_id is a number"),
        },
    };
    enum Out {
        Ids(Vec<i64>),
        NoLocation,
    }
    let write = crate::stock::in_space!(&store, access.space, |w| async {
        let space = w.space;
        if let Some(l) = location {
            let there: Option<i64> =
                sqlx::query_scalar("SELECT id FROM material_location WHERE id = $1")
                    .bind(l)
                    .fetch_optional(w.c())
                    .await?;
            if there.is_none() {
                return Ok(Out::NoLocation);
            }
        }
        let now = stamp();
        let mut ids = Vec::new();
        for _ in 0..quantity {
            ids.push(
                sqlx::query_scalar(
                    "INSERT INTO material_label_roll (space_id, brand, media_id, location_id, notes, created_at)
                     VALUES ($1, $2, $3, $4, $5, $6) RETURNING id",
                )
                .bind(space)
                .bind(&brand)
                .bind(&media)
                .bind(location)
                .bind(&notes)
                .bind(&now)
                .fetch_one(w.c())
                .await?,
            );
        }
        Ok::<_, sqlx::Error>(Out::Ids(ids))
    });
    match write.await {
        Ok(Out::Ids(ids)) => axum::Json(json!({"ids": ids})).into_response(),
        Ok(Out::NoLocation) => invalid("there is no such location"),
        Err(error) => crate::failed(error),
    }
}

async fn remove(access: Access, State(store): State<Store>, Path(id): Path<i64>) -> Response {
    let write = crate::stock::in_space!(&store, access.space, |w| async {
        sqlx::query("DELETE FROM material_label_roll WHERE id = $1")
            .bind(id)
            .execute(w.c())
            .await
            .map(|r| r.rows_affected())
    });
    match write.await {
        Ok(0) => not_found(),
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => crate::failed(error),
    }
}

/// `{"brand", "media_id"}` from the body of a favourite's PUT or DELETE, a medium a profile knows.
fn medium(body: &[u8]) -> Option<(String, String)> {
    let sent: Json = serde_json::from_slice(body).ok()?;
    let (brand, id) = (
        sent.get("brand")?.as_str()?,
        sent.get("media_id")?.as_str()?,
    );
    known(brand, id).then(|| (brand.to_owned(), id.to_owned()))
}

async fn favourite(
    access: Access,
    State(store): State<Store>,
    body: axum::body::Bytes,
) -> Response {
    let Some((brand, id)) = medium(&body) else {
        return invalid("no label printer knows that medium");
    };
    let user = access.user_id;
    let write = crate::stock::in_space!(&store, access.space, |w| async {
        let space = w.space;
        sqlx::query(
            "INSERT INTO material_label_favourite (space_id, user_id, brand, media_id) VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING",
        )
        .bind(space)
        .bind(user)
        .bind(&brand)
        .bind(&id)
        .execute(w.c())
        .await
    });
    match write.await {
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => crate::failed(error),
    }
}

async fn unfavourite(
    access: Access,
    State(store): State<Store>,
    body: axum::body::Bytes,
) -> Response {
    let Some((brand, id)) = medium(&body) else {
        return invalid("no label printer knows that medium");
    };
    let user = access.user_id;
    let write = crate::stock::in_space!(&store, access.space, |w| async {
        sqlx::query("DELETE FROM material_label_favourite WHERE user_id = $1 AND brand = $2 AND media_id = $3")
            .bind(user)
            .bind(&brand)
            .bind(&id)
            .execute(w.c())
            .await
    });
    match write.await {
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => crate::failed(error),
    }
}
