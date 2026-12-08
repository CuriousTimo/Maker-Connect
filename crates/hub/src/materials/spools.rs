//! Materials step 3 (#275, design "Locations, spools"): locations and spools as Connect Local's
//! Materials module answers them, observed from outside (behaviour §4, §5; cases 231–304, `*-s3-*`).
//! Spools from a printer's tag, tools and merging into such a spool: #284.

use super::{MOUNT, invalid_query, not_found, problem, query_pairs, sorted, stamp, uuid_v4};
use crate::Store;
use crate::access::Access;
use axum::{
    Router,
    extract::{Path, RawQuery, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, patch, post, put},
};
use serde_json::{Map, Value as Json, json};

pub fn routes() -> Router<Store> {
    Router::new()
        .route(
            &format!("{MOUNT}/locations"),
            get(locations).post(location_create),
        )
        .route(
            &format!("{MOUNT}/locations/{{id}}"),
            patch(location_rename).delete(location_delete),
        )
        .route(&format!("{MOUNT}/spools"), get(spools).post(spool_add))
        .route(&format!("{MOUNT}/spools/delete"), post(spool_delete_many))
        .route(
            &format!("{MOUNT}/spools/{{id}}"),
            patch(spool_update).delete(spool_delete),
        )
        .route(&format!("{MOUNT}/spools/{{id}}/merge"), post(spool_merge))
        .route(
            &format!("{MOUNT}/materials/{{uuid}}/spools"),
            get(material_spools),
        )
        .route(&format!("{MOUNT}/dryboxes"), get(dryboxes))
        .route(
            &format!("{MOUNT}/locations/{{id}}/drybox"),
            put(location_drybox),
        )
        .route(&format!("{MOUNT}/spools/{{id}}/slot"), put(spool_slot))
}

// --- dry box slots (ours, owner 2026-12-05 "droogbox blijven ondersteunen"; not in Connect Local) ---

/// The dry box models someone may have (`filaments/dryboxes.json`).
async fn dryboxes() -> Response {
    const LIST: &str = include_str!("../../../../filaments/dryboxes.json");
    (
        [(axum::http::header::CONTENT_TYPE, "application/json")],
        LIST,
    )
        .into_response()
}

/// `{"slots": 1–64 or null, "model": text or null}`: the location is a dry box with that many slots,
/// or (null) not one. Spools in a slot past the new count lose their slot.
async fn location_drybox(
    access: Access,
    State(store): State<Store>,
    Path(id): Path<i64>,
    body: axum::body::Bytes,
) -> Response {
    let Ok(sent) = object(&body) else {
        return location_invalid();
    };
    let slots = sent.get("slots").and_then(Json::as_i64);
    let model = sent.get("model").and_then(Json::as_str).map(str::to_owned);
    if slots.is_some_and(|n| !(1..=64).contains(&n))
        || model.as_ref().is_some_and(|m| m.len() > 200)
        || unknown(&sent, &["slots", "model"]).is_some()
    {
        return location_invalid();
    }
    let write = crate::stock::in_space!(&store, access.space, |w| async {
        let n = sqlx::query("UPDATE material_location SET slots = $2, model = $3 WHERE id = $1")
            .bind(id)
            .bind(slots.map(|n| n as i32))
            .bind(&model)
            .execute(w.c())
            .await?
            .rows_affected();
        sqlx::query(
            "UPDATE material_spool SET slot = NULL WHERE location_id = $1 AND slot > COALESCE($2, 0)",
        )
        .bind(id)
        .bind(slots.map(|n| n as i32))
        .execute(w.c())
        .await?;
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "{LOCATION_SQL} WHERE l.id = $1"
        )))
        .bind(id)
        .fetch_optional(w.c())
        .await?;
        Ok::<_, sqlx::Error>((n, row))
    });
    match write.await {
        Ok((0, _)) | Ok((_, None)) => not_found(),
        Ok((_, Some(row))) => axum::Json(location_json(&row)).into_response(),
        Err(error) => crate::failed(error),
    }
}

/// `{"slot": n or null}`: the spool sits in slot n of its location, a dry box; one spool per slot (the
/// one there before loses it).
async fn spool_slot(
    access: Access,
    State(store): State<Store>,
    Path(id): Path<i64>,
    body: axum::body::Bytes,
) -> Response {
    let Ok(sent) = object(&body) else {
        return spool_invalid("invalid");
    };
    if unknown(&sent, &["slot"]).is_some()
        || sent
            .get("slot")
            .is_some_and(|v| !v.is_null() && v.as_i64().is_none())
    {
        return spool_invalid("invalid");
    }
    let slot = sent.get("slot").and_then(Json::as_i64);
    enum Out {
        Row(sqlx::postgres::PgRow),
        NotFound,
        Refused(&'static str),
    }
    let write = crate::stock::in_space!(&store, access.space, |w| async {
        let found: Option<(Option<i64>, Option<i32>)> = sqlx::query_as(
            "SELECT s.location_id, l.slots FROM material_spool s
               LEFT JOIN material_location l ON l.id = s.location_id WHERE s.id = $1",
        )
        .bind(id)
        .fetch_optional(w.c())
        .await?;
        let Some((location, slots)) = found else {
            return Ok(Out::NotFound);
        };
        if let Some(n) = slot {
            let Some(max) = slots else {
                return Ok(Out::Refused("its location is not a dry box: invalid"));
            };
            if !(1..=i64::from(max)).contains(&n) {
                return Ok(Out::Refused("there is no such slot: invalid"));
            }
            sqlx::query("UPDATE material_spool SET slot = NULL WHERE location_id = $1 AND slot = $2 AND id <> $3")
                .bind(location)
                .bind(n as i32)
                .bind(id)
                .execute(w.c())
                .await?;
        }
        sqlx::query("UPDATE material_spool SET slot = $2, updated_at = $3 WHERE id = $1")
            .bind(id)
            .bind(slot.map(|n| n as i32))
            .bind(stamp())
            .execute(w.c())
            .await?;
        let row = sqlx::query(sqlx::AssertSqlSafe(format!("{SPOOL_SQL} WHERE s.id = $1")))
            .bind(id)
            .fetch_one(w.c())
            .await?;
        Ok::<_, sqlx::Error>(Out::Row(row))
    });
    match write.await {
        Ok(Out::Row(row)) => axum::Json(spool_json(&row)).into_response(),
        Ok(Out::NotFound) => not_found(),
        Ok(Out::Refused(d)) => spool_invalid(d),
        Err(error) => crate::failed(error),
    }
}

fn location_invalid() -> Response {
    // §4.2 (cases 234–239): one detail for every refusal.
    problem(
        StatusCode::UNPROCESSABLE_ENTITY,
        "materials/LOCATION_INVALID",
        "the location was not accepted",
        "a location is named in one line of 1 to 200 bytes: invalid",
    )
}

fn spool_invalid(detail: &str) -> Response {
    problem(
        StatusCode::UNPROCESSABLE_ENTITY,
        "materials/SPOOL_INVALID",
        "the spool was not accepted",
        detail,
    )
}

/// A number as Go's encoder writes a float64: `900`, not `900.0`.
pub(super) fn num(x: f64) -> Json {
    if x.fract() == 0.0 && x.abs() < 9e15 {
        json!(x as i64)
    } else {
        json!(x)
    }
}

/// The body as a JSON object, or the route's refusal of it (as `custom_fields`, step 2).
fn object(body: &[u8]) -> Result<Map<String, Json>, String> {
    match serde_json::from_slice(body) {
        Ok(Json::Object(m)) => Ok(m),
        Ok(_) => Err("the body is not what this route reads: not a JSON object".into()),
        Err(e) => Err(format!("the body is not what this route reads: {e}")),
    }
}

/// A JSON kind as Go's decoder names it in `cannot unmarshal <kind> into …`.
fn go_kind(v: &Json) -> &'static str {
    match v {
        Json::String(_) => "string",
        Json::Bool(_) => "bool",
        Json::Array(_) => "array",
        Json::Object(_) => "object",
        Json::Number(_) => "number",
        Json::Null => "null",
    }
}

/// An integer field sent as another kind, refused as Go's decoder does, naming the route's body
/// (`spoolsRequest`, `SpoolPatch`, `mergeRequest`; cases 317–318, 327, 340). `null` is as absent
/// (case 328). ponytail: strings, bools, arrays and objects only; a fraction into an int (Go's
/// "number 1.5") not checked.
fn not_int(sent: &Map<String, Json>, body: &str, field: &str, go_type: &str) -> Option<String> {
    let v = sent.get(field)?;
    (!v.is_number() && !v.is_null()).then(|| {
        format!(
            "the body is not what this route reads: json: cannot unmarshal {} into Go struct field {body}.{field} of type {go_type}",
            go_kind(v)
        )
    })
}

/// Fields outside `known` refused as Go's decoder does (cases 272, 278f, 278i).
fn unknown(sent: &Map<String, Json>, known: &[&str]) -> Option<String> {
    sent.keys()
        .find(|k| !known.contains(&k.as_str()))
        .map(|k| format!("the body is not what this route reads: json: unknown field {k:?}"))
}

// --- locations (§4) ---

/// §4.2: 1 to 200 bytes, no control character (a tab and U+0001 refused, cases 238–239).
fn location_name(body: &[u8]) -> Option<String> {
    let name = object(body).ok()?.get("name")?.as_str()?.to_owned();
    (!name.is_empty() && name.len() <= 200 && !name.chars().any(char::is_control)).then_some(name)
}

fn location_json(r: &sqlx::postgres::PgRow) -> Json {
    use sqlx::Row as _;
    let mut out = json!({"id": r.get::<i64, _>("id"), "name": r.get::<String, _>("name"), "spools": r.get::<i64, _>("spools")});
    // Ours (dry box): only when set, so Connect Local's answer is unchanged otherwise.
    if let Some(n) = r.get::<Option<i32>, _>("slots") {
        out["slots"] = n.into();
    }
    if let Some(m) = r.get::<Option<String>, _>("model") {
        out["model"] = m.into();
    }
    out
}

/// A location with its live spools (§4.1: archived ones not counted, case 277b).
const LOCATION_SQL: &str = "SELECT l.id, l.name, l.slots, l.model,
       (SELECT count(*) FROM material_spool s WHERE s.location_id = l.id AND s.archived_at IS NULL) AS spools
  FROM material_location l";

async fn locations(access: Access, State(store): State<Store>) -> Response {
    // §4.1 (case 244): by name, any case (`nnn…` before `Shelf A`). ponytail: the database's `lower()`;
    // Connect Local's order for non-ASCII names is not checked.
    let read = crate::stock::in_space!(&store, access.space, |w| async {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "{LOCATION_SQL} ORDER BY lower(l.name), l.id"
        )))
        .fetch_all(w.c())
        .await
    });
    match read.await {
        Ok(rows) => {
            axum::Json(json!({"locations": rows.iter().map(location_json).collect::<Vec<_>>()}))
                .into_response()
        }
        Err(error) => crate::failed(error),
    }
}

async fn location_create(
    access: Access,
    State(store): State<Store>,
    body: axum::body::Bytes,
) -> Response {
    let Some(name) = location_name(&body) else {
        return location_invalid();
    };
    // §4.2: a name already there in another case answers that location (case 233), 200 either way.
    let write = crate::stock::in_space!(&store, access.space, |w| async {
        let space = w.space;
        let found: Option<i64> =
            sqlx::query_scalar("SELECT id FROM material_location WHERE lower(name) = lower($1)")
                .bind(&name)
                .fetch_optional(w.c())
                .await?;
        let id =
            match found {
                Some(id) => id,
                None => sqlx::query_scalar(
                    "INSERT INTO material_location (space_id, name) VALUES ($1, $2) RETURNING id",
                )
                .bind(space)
                .bind(&name)
                .fetch_one(w.c())
                .await?,
            };
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "{LOCATION_SQL} WHERE l.id = $1"
        )))
        .bind(id)
        .fetch_one(w.c())
        .await
    });
    match write.await {
        Ok(row) => axum::Json(location_json(&row)).into_response(),
        Err(error) => crate::failed(error),
    }
}

async fn location_rename(
    access: Access,
    State(store): State<Store>,
    Path(id): Path<i64>,
    body: axum::body::Bytes,
) -> Response {
    let Some(name) = location_name(&body) else {
        return location_invalid();
    };
    enum Out {
        Row(sqlx::postgres::PgRow),
        Gone,
        Taken,
    }
    let write = crate::stock::in_space!(&store, access.space, |w| async {
        let there: Option<i64> =
            sqlx::query_scalar("SELECT id FROM material_location WHERE id = $1")
                .bind(id)
                .fetch_optional(w.c())
                .await?;
        if there.is_none() {
            return Ok(Out::Gone);
        }
        // §4.3: another location's name refused (case 242); its own in another case accepted (244b).
        let taken: Option<i64> = sqlx::query_scalar(
            "SELECT id FROM material_location WHERE lower(name) = lower($1) AND id <> $2",
        )
        .bind(&name)
        .bind(id)
        .fetch_optional(w.c())
        .await?;
        if taken.is_some() {
            return Ok(Out::Taken);
        }
        sqlx::query("UPDATE material_location SET name = $2 WHERE id = $1")
            .bind(id)
            .bind(&name)
            .execute(w.c())
            .await?;
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "{LOCATION_SQL} WHERE l.id = $1"
        )))
        .bind(id)
        .fetch_one(w.c())
        .await?;
        Ok::<_, sqlx::Error>(Out::Row(row))
    });
    match write.await {
        Ok(Out::Row(row)) => axum::Json(location_json(&row)).into_response(),
        Ok(Out::Gone) => not_found(),
        Ok(Out::Taken) => problem(
            StatusCode::CONFLICT,
            "materials/LOCATION_TAKEN",
            "another location already has this name",
            &format!("{name:?} is already a location: name taken"),
        ),
        Err(error) => crate::failed(error),
    }
}

async fn location_delete(
    access: Access,
    State(store): State<Store>,
    Path(id): Path<i64>,
) -> Response {
    // §4.4 (cases 285–287): its spools lose their location (the key's ON DELETE SET NULL).
    let write = crate::stock::in_space!(&store, access.space, |w| async {
        sqlx::query("DELETE FROM material_location WHERE id = $1")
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

// --- spools (§5) ---

/// A spool with its material (catalogue or custom) and location, as §5.2 lists it.
pub(super) const SPOOL_SQL: &str = "SELECT s.*, COALESCE(l.name, '') AS location, m.body AS material, m.custom,
       COALESCE(b.name, m.body->>'brand_name', '') AS brand_name
  FROM material_spool s
  LEFT JOIN material_location l ON l.id = s.location_id
  LEFT JOIN LATERAL ((SELECT body::jsonb AS body, false AS custom FROM catalogue_material WHERE uuid = s.material_uuid)
                     UNION ALL (SELECT body, true FROM material_custom WHERE uuid = s.material_uuid) LIMIT 1) m ON true
  LEFT JOIN LATERAL (SELECT name FROM catalogue_brand WHERE NOT m.custom AND slug = m.body->>'brand_slug' LIMIT 1) b ON true";

pub(super) fn spool_json(r: &sqlx::postgres::PgRow) -> Json {
    use sqlx::Row as _;
    let material: Json = r.get::<Option<Json>, _>("material").unwrap_or_default();
    let text = |k: &str| {
        material
            .get(k)
            .and_then(Json::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let mut out = json!({
        "archived_at": r.get::<Option<String>, _>("archived_at"),
        "brand_name": r.get::<String, _>("brand_name"),
        "class": text("class"),
        "color_rgba": text("color_rgba"),
        "created_at": r.get::<String, _>("created_at"),
        "created_by": r.get::<String, _>("created_by"),
        "id": r.get::<i64, _>("id"),
        "location": r.get::<String, _>("location"),
        "material_name": text("name"),
        "material_source": if r.get::<Option<bool>, _>("custom").unwrap_or(false) { "custom" } else { "catalogue" },
        "material_uuid": r.get::<String, _>("material_uuid"),
        "notes": r.get::<String, _>("notes"),
        "remaining_weight_g": num(r.get("remaining_weight_g")),
        "source": r.get::<String, _>("source"),
        "tool": null,
        "type": text("type"),
        "updated_at": r.get::<String, _>("updated_at"),
        "uuid": r.get::<String, _>("uuid"),
    });
    // §5.2: these keys only when set (cases 261, 277, 283, 300, 102–103).
    // ponytail: `density` from the material when it has one; a custom material's not checked.
    if let Some(d) = material.get("density").filter(|d| !d.is_null()) {
        out["density"] = d.clone();
    }
    for k in ["full_weight_g", "empty_weight_g", "length_mm"] {
        if let Some(x) = r.get::<Option<f64>, _>(k) {
            out[k] = num(x);
        }
    }
    if let Some(x) = r.get::<Option<i64>, _>("diameter_um") {
        out["diameter_um"] = x.into();
    }
    for k in ["package_uuid", "archive_reason", "archive_reason_note"] {
        if let Some(v) = r.get::<Option<String>, _>(k) {
            out[k] = v.into();
        }
    }
    if let Some(l) = r.get::<Option<i64>, _>("location_id") {
        out["location_id"] = l.into();
    }
    // Ours (dry box): only when set.
    if let Some(n) = r.get::<Option<i32>, _>("slot") {
        out["slot"] = n.into();
    }
    sorted(out)
}

/// Weights are 0 to 100 000 g (cases 249–251, 253).
fn weight(v: &Json) -> Option<f64> {
    v.as_f64().filter(|w| (0.0..=100_000.0).contains(w))
}

/// Notes: at most 2000 bytes, no control character but tab, CR and LF (cases 254–256).
pub(super) fn notes_ok(v: &Json) -> Option<String> {
    let n = v.as_str()?;
    (n.len() <= 2000
        && !n
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\t' | '\r' | '\n')))
    .then(|| n.to_owned())
}

async fn spools(access: Access, State(store): State<Store>, RawQuery(raw): RawQuery) -> Response {
    list(access, store, raw, None).await
}

async fn material_spools(
    access: Access,
    State(store): State<Store>,
    Path(uuid): Path<String>,
    RawQuery(raw): RawQuery,
) -> Response {
    list(access, store, raw, Some(uuid)).await
}

async fn list(
    access: Access,
    store: Store,
    raw: Option<String>,
    mut material: Option<String>,
) -> Response {
    // §5.2: no `limit` → 100, at most 100 (cases 261–263); `limit=0` → 100 (case 334); -1 and
    // `abc` refused as `/materials` (cases 335–337); an unknown material lists nothing (case 338).
    let (mut limit, mut offset) = (100i64, 0i64);
    for (key, value) in query_pairs(&raw) {
        match key.as_str() {
            "material" if material.is_none() => material = Some(value),
            "limit" | "offset" => {
                let Ok(n) = value
                    .parse::<i64>()
                    .map_err(|_| ())
                    .and_then(|n| if n >= 0 { Ok(n) } else { Err(()) })
                else {
                    return invalid_query(&format!(
                        "{key} is a whole number, and it reads {value:?}"
                    ));
                };
                if key == "limit" {
                    limit = if n == 0 { 100 } else { n.min(100) };
                } else {
                    offset = n;
                }
            }
            _ => {}
        }
    }
    // §5.2: archived spools stay in the list and its total (case 277c); by id (case 261).
    let read = crate::stock::in_space!(&store, access.space, |w| async {
        let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
            "{SPOOL_SQL} WHERE $1::text IS NULL OR s.material_uuid = $1 ORDER BY s.id LIMIT $2 OFFSET $3"
        )))
        .bind(&material)
        .bind(limit)
        .bind(offset)
        .fetch_all(w.c())
        .await?;
        let total: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM material_spool WHERE $1::text IS NULL OR material_uuid = $1",
        )
        .bind(&material)
        .fetch_one(w.c())
        .await?;
        Ok::<_, sqlx::Error>((rows, total))
    });
    match read.await {
        Ok((rows, total)) => {
            let n = rows.len() as i64;
            let mut out =
                json!({"spools": rows.iter().map(spool_json).collect::<Vec<_>>(), "total": total});
            if offset + n < total {
                out["next"] = json!(offset + n);
            }
            axum::Json(out).into_response()
        }
        Err(error) => crate::failed(error),
    }
}

const ADD_FIELDS: &[&str] = &[
    "material_uuid",
    "package_uuid",
    "full_weight_g",
    "empty_weight_g",
    "length_mm",
    "remaining_weight_g",
    "location_id",
    "notes",
    "quantity",
];

async fn spool_add(
    access: Access,
    State(store): State<Store>,
    body: axum::body::Bytes,
) -> Response {
    let sent = match object(&body) {
        Ok(m) => m,
        Err(d) => return spool_invalid(&d),
    };
    // Case 312: an unknown field refused as PATCH does.
    if let Some(d) = unknown(&sent, ADD_FIELDS)
        .or_else(|| not_int(&sent, "spoolsRequest", "location_id", "int64"))
        .or_else(|| not_int(&sent, "spoolsRequest", "quantity", "int"))
    {
        return spool_invalid(&d);
    }
    // §5.1: no `quantity` refused (case 313). ponytail: the order of the checks is not known
    // beyond the cases; the limit of live spools (`max_spools`) is not checked.
    let quantity = sent
        .get("quantity")
        .and_then(Json::as_i64)
        .filter(|q| (1..=100).contains(q));
    let remaining = sent.get("remaining_weight_g").map_or(Some(0.0), weight);
    let full = sent.get("full_weight_g").map(weight);
    let empty = sent.get("empty_weight_g").map(weight);
    let notes = sent.get("notes").map_or(Some(String::new()), notes_ok);
    let (Some(quantity), Some(remaining), Some(notes)) = (quantity, remaining, notes) else {
        return spool_invalid("invalid");
    };
    if full == Some(None) || empty == Some(None) {
        return spool_invalid("invalid");
    }
    let (full, empty) = (full.flatten(), empty.flatten());
    // Case 252: what is left fits in the spool's net weight.
    if let (Some(f), Some(e)) = (full, empty)
        && remaining > f - e
    {
        return spool_invalid("invalid");
    }
    let length = sent.get("length_mm").and_then(Json::as_f64);
    let Some(material) = sent
        .get("material_uuid")
        .and_then(Json::as_str)
        .map(str::to_owned)
    else {
        return not_found(); // case 257
    };
    let package = sent
        .get("package_uuid")
        .and_then(Json::as_str)
        .map(str::to_owned);
    // Case 316: location 0 is refused as a location not there.
    let location = sent.get("location_id").and_then(Json::as_i64);
    let by = format!("user:{}", access.actor); // ponytail: Connect Local's `user:operator`; ours is the actor's name.
    enum Out {
        Ids(Vec<i64>),
        NotFound,
        Refused(String),
    }
    let write = crate::stock::in_space!(&store, access.space, |w| async {
        let space = w.space;
        let custom: Option<bool> = sqlx::query_scalar(
            "(SELECT false FROM catalogue_material WHERE uuid = $1) UNION ALL (SELECT true FROM material_custom WHERE uuid = $1) LIMIT 1",
        )
        .bind(&material)
        .fetch_optional(w.c())
        .await?;
        let Some(custom) = custom else {
            return Ok(Out::NotFound);
        }; // case 258
        if let Some(l) = location {
            let there: Option<i64> =
                sqlx::query_scalar("SELECT id FROM material_location WHERE id = $1")
                    .bind(l)
                    .fetch_optional(w.c())
                    .await?;
            if there.is_none() {
                return Ok(Out::Refused(format!("there is no location {l}: invalid"))); // case 259
            }
        }
        // §1.3 (cases 102–103): a package gives the spool its diameter, nothing else.
        let mut diameter: Option<i64> = None;
        // The exact diameter, for Spoolman's API (#126).
        let mut diameter_mm: Option<f64> = None;
        if let Some(p) = &package {
            if custom {
                return Ok(Out::Refused(
                    "a custom material has no package: invalid".into(),
                )); // case 298
            }
            let d: Option<(Option<i64>, Option<f64>)> = sqlx::query_as(
                "SELECT (p.body->>'diameter_um')::bigint, p.filament_diameter FROM catalogue_package p
                   JOIN catalogue_material m ON m.slug = p.material_slug
                  WHERE p.uuid = $1 AND m.uuid = $2 LIMIT 1",
            )
            .bind(p)
            .bind(&material)
            .fetch_optional(w.c())
            .await?;
            // Cases 319–320: a package of another material, or none, is not found.
            let Some((d, exact)) = d else {
                return Ok(Out::NotFound);
            };
            diameter = d;
            diameter_mm = exact;
        }
        let at = stamp();
        let mut ids = Vec::new();
        for _ in 0..quantity {
            let id: i64 = sqlx::query_scalar(
                "INSERT INTO material_spool (space_id, uuid, material_uuid, package_uuid, source, full_weight_g,
                     empty_weight_g, length_mm, diameter_um, remaining_weight_g, location_id, notes,
                     created_by, created_at, updated_at, diameter_mm)
                 VALUES ($1, $2, $3, $4, 'manual', $5, $6, $7, $8, $9, $10, $11, $12, $13, $13, $14) RETURNING id",
            )
            .bind(space)
            .bind(uuid_v4())
            .bind(&material)
            .bind(&package)
            .bind(full)
            .bind(empty)
            .bind(length)
            .bind(diameter)
            .bind(remaining)
            .bind(location)
            .bind(&notes)
            .bind(&by)
            .bind(&at)
            .bind(diameter_mm)
            .fetch_one(w.c())
            .await?;
            ids.push(id);
        }
        super::spoolman::used_from_remaining(w.c(), &ids).await?;
        Ok::<_, sqlx::Error>(Out::Ids(ids))
    });
    match write.await {
        Ok(Out::Ids(ids)) => (
            StatusCode::CREATED,
            axum::Json(json!({"added": ids.len(), "ids": ids})),
        )
            .into_response(),
        Ok(Out::NotFound) => not_found(),
        Ok(Out::Refused(d)) => spool_invalid(&d),
        Err(error) => crate::failed(error),
    }
}

/// §5.3 (cases 278a–e).
const ARCHIVE_REASONS: &[&str] = &[
    "consumed",
    "defective",
    "lost",
    "expired",
    "damaged",
    "other",
];

async fn spool_update(
    access: Access,
    State(store): State<Store>,
    Path(id): Path<i64>,
    body: axum::body::Bytes,
) -> Response {
    let sent = match object(&body) {
        Ok(m) => m,
        Err(d) => return spool_invalid(&d),
    };
    let known = [
        "remaining_weight_g",
        "location_id",
        "notes",
        "archived",
        "archive_reason",
        "archive_reason_note",
    ];
    if let Some(d) =
        unknown(&sent, &known).or_else(|| not_int(&sent, "SpoolPatch", "location_id", "int64"))
    {
        return spool_invalid(&d);
    }
    // `null` leaves a field as it is (cases 328, 332).
    let sent: Map<String, Json> = sent.into_iter().filter(|(_, v)| !v.is_null()).collect();
    // §5.3. ponytail: the net-weight rule of POST (case 252) is not checked on PATCH, so not applied.
    let bad = sent.get("remaining_weight_g").is_some_and(|v| weight(v).is_none())
        || sent.get("notes").is_some_and(|v| notes_ok(v).is_none())
        || sent.get("archived").is_some_and(|v| !v.is_boolean())
        || sent.get("location_id").is_some_and(|v| v.as_i64().is_none())
        || sent
            .get("archive_reason")
            .is_some_and(|v| !v.as_str().is_some_and(|r| ARCHIVE_REASONS.contains(&r)))
        // Cases 279–280: characters, not bytes.
        || sent
            .get("archive_reason_note")
            .is_some_and(|v| !v.as_str().is_some_and(|n| n.chars().count() <= 1000));
    if bad {
        return spool_invalid("invalid");
    }
    enum Out {
        Row(sqlx::postgres::PgRow),
        NotFound,
        Refused(String),
    }
    let write = crate::stock::in_space!(&store, access.space, |w| async {
        let there: Option<Option<String>> =
            sqlx::query_scalar("SELECT archived_at FROM material_spool WHERE id = $1")
                .bind(id)
                .fetch_optional(w.c())
                .await?;
        let Some(archived_at) = there else {
            return Ok(Out::NotFound); // case 284
        };
        // Case 329: an archive reason on a spool that stays live is refused. ponytail: the same
        // for `archive_reason_note` is not checked, so not applied.
        let archived = sent
            .get("archived")
            .and_then(Json::as_bool)
            .unwrap_or(archived_at.is_some());
        if sent.contains_key("archive_reason") && !archived {
            return Ok(Out::Refused("invalid".into()));
        }
        if let Some(l) = sent
            .get("location_id")
            .and_then(Json::as_i64)
            .filter(|l| *l != 0)
        {
            let found: Option<i64> =
                sqlx::query_scalar("SELECT id FROM material_location WHERE id = $1")
                    .bind(l)
                    .fetch_optional(w.c())
                    .await?;
            if found.is_none() {
                return Ok(Out::Refused(format!("there is no location {l}: invalid"))); // case 278h
            }
        }
        let opt_text = |k: &str| sent.get(k).and_then(Json::as_str).map(str::to_owned);
        sqlx::query(
            "UPDATE material_spool SET
                remaining_weight_g = COALESCE($2, remaining_weight_g),
                location_id = CASE WHEN $3::bigint IS NULL THEN location_id ELSE NULLIF($3, 0) END,
                slot = CASE WHEN $3::bigint IS NULL OR NULLIF($3, 0) IS NOT DISTINCT FROM location_id THEN slot ELSE NULL END,
                notes = COALESCE($4, notes),
                archived_at = CASE WHEN $5::boolean IS NULL THEN archived_at
                                   WHEN $5 THEN COALESCE(archived_at, $8) ELSE NULL END,
                archive_reason = CASE WHEN $5 = false THEN NULL ELSE COALESCE($6, archive_reason) END,
                archive_reason_note = CASE WHEN $5 = false THEN NULL ELSE COALESCE($7, archive_reason_note) END,
                updated_at = $8
              WHERE id = $1",
        )
        .bind(id)
        .bind(sent.get("remaining_weight_g").and_then(Json::as_f64))
        .bind(sent.get("location_id").and_then(Json::as_i64))
        .bind(opt_text("notes"))
        .bind(sent.get("archived").and_then(Json::as_bool))
        .bind(opt_text("archive_reason"))
        .bind(opt_text("archive_reason_note"))
        .bind(stamp())
        .execute(w.c())
        .await?;
        if sent.get("remaining_weight_g").is_some_and(Json::is_number) {
            super::spoolman::used_from_remaining(w.c(), &[id]).await?;
        }
        let row = sqlx::query(sqlx::AssertSqlSafe(format!("{SPOOL_SQL} WHERE s.id = $1")))
            .bind(id)
            .fetch_one(w.c())
            .await?;
        Ok::<_, sqlx::Error>(Out::Row(row))
    });
    match write.await {
        Ok(Out::Row(row)) => axum::Json(spool_json(&row)).into_response(),
        Ok(Out::NotFound) => not_found(),
        Ok(Out::Refused(d)) => spool_invalid(&d),
        Err(error) => crate::failed(error),
    }
}

async fn spool_delete(access: Access, State(store): State<Store>, Path(id): Path<i64>) -> Response {
    // §5.4 (cases 288–289). On a tool: #284.
    let write = crate::stock::in_space!(&store, access.space, |w| async {
        sqlx::query("DELETE FROM material_spool WHERE id = $1")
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

async fn spool_delete_many(
    access: Access,
    State(store): State<Store>,
    body: axum::body::Bytes,
) -> Response {
    // §5.4 (cases 290–295): 1 to 100 ids, none twice, all there; all or none.
    let sent = object(&body).ok();
    // Case 345: an id of another kind, as Go's decoder words it for a slice element.
    // ponytail: strings, bools, arrays and objects only, as `not_int`.
    if let Some((i, v)) = sent
        .as_ref()
        .and_then(|m| m.get("ids")?.as_array())
        .and_then(|a| {
            a.iter()
                .enumerate()
                .find(|(_, v)| !v.is_number() && !v.is_null())
        })
    {
        return spool_invalid(&format!(
            "the body is not what this route reads: json: cannot unmarshal {} into spoolIDs.ids.{i} of type int64",
            go_kind(v)
        ));
    }
    let ids: Option<Vec<i64>> =
        sent.and_then(|m| m.get("ids")?.as_array()?.iter().map(Json::as_i64).collect());
    let Some(ids) = ids.filter(|ids| {
        (1..=100).contains(&ids.len())
            && ids.iter().collect::<std::collections::HashSet<_>>().len() == ids.len()
    }) else {
        return spool_invalid("invalid");
    };
    let n = ids.len() as u64;
    let write = crate::stock::in_space!(&store, access.space, |w| async {
        let there: i64 =
            sqlx::query_scalar("SELECT count(*) FROM material_spool WHERE id = ANY($1)")
                .bind(&ids)
                .fetch_one(w.c())
                .await?;
        if there as u64 != n {
            return Ok(false);
        }
        sqlx::query("DELETE FROM material_spool WHERE id = ANY($1)")
            .bind(&ids)
            .execute(w.c())
            .await?;
        Ok::<_, sqlx::Error>(true)
    });
    match write.await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => not_found(),
        Err(error) => crate::failed(error),
    }
}

async fn spool_merge(
    access: Access,
    State(store): State<Store>,
    Path(id): Path<i64>,
    body: axum::body::Bytes,
) -> Response {
    let sent = object(&body).unwrap_or_default();
    if let Some(d) = not_int(&sent, "mergeRequest", "into", "int64") {
        return spool_invalid(&d); // case 340
    }
    // Case 339: no `into` is a spool not there.
    let into = sent.get("into").and_then(Json::as_i64);
    let write = crate::stock::in_space!(&store, access.space, |w| async {
        let found: i64 =
            sqlx::query_scalar("SELECT count(*) FROM material_spool WHERE id = $1 OR id = $2")
                .bind(id)
                .bind(into)
                .fetch_one(w.c())
                .await?;
        Ok::<_, sqlx::Error>(found == 2 || (found == 1 && into == Some(id)))
    });
    match write.await {
        Ok(false) => not_found(), // case 304
        // §5.5 (cases 302–303): only into a spool a printer reported. ponytail: such spools come
        // from a tag (#284); until then every merge is refused, the merge itself is built there.
        Ok(true) => problem(
            StatusCode::UNPROCESSABLE_ENTITY,
            "materials/MERGE_REFUSED",
            "only a spool added by hand merges, into a spool a printer reported of the same material",
            "only a manual spool merges, into a printer spool of the same material",
        ),
        Err(error) => crate::failed(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_body_rules_as_observed() {
        assert_eq!(num(900.0), json!(900));
        assert_eq!(num(1.27), json!(1.27));
        assert!(weight(&json!(100_000)).is_some() && weight(&json!(100_001)).is_none());
        assert!(weight(&json!(-1)).is_none());
        assert!(notes_ok(&json!("a\tb\r\nc")).is_some() && notes_ok(&json!("a\u{1}b")).is_none());
        assert!(notes_ok(&json!("x".repeat(2001))).is_none());
        assert_eq!(
            location_name(br#"{"name":"Shelf A"}"#).as_deref(),
            Some("Shelf A")
        );
        for bad in [r#"{"name":""}"#, r#"{}"#, r#"{"name":"a\tb"}"#] {
            assert_eq!(location_name(bad.as_bytes()), None, "{bad}");
        }
        assert!(location_name(format!(r#"{{"name":"{}"}}"#, "n".repeat(200)).as_bytes()).is_some());
        assert!(location_name(format!(r#"{{"name":"{}"}}"#, "m".repeat(201)).as_bytes()).is_none());
        let sent = object(br#"{"location_id":"x","quantity":true}"#).unwrap();
        assert_eq!(
            not_int(&sent, "spoolsRequest", "location_id", "int64").as_deref(),
            Some(
                "the body is not what this route reads: json: cannot unmarshal string into Go struct field spoolsRequest.location_id of type int64"
            )
        );
        assert!(
            not_int(&sent, "spoolsRequest", "quantity", "int")
                .unwrap()
                .contains("unmarshal bool into")
        );
        assert_eq!(
            not_int(
                &object(br#"{"into":null}"#).unwrap(),
                "mergeRequest",
                "into",
                "int64"
            ),
            None
        );
        let sent = object(br#"{"condition":"new"}"#).unwrap();
        assert_eq!(
            unknown(&sent, &["notes"]).as_deref(),
            Some(r#"the body is not what this route reads: json: unknown field "condition""#)
        );
    }
}
