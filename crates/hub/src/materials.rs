//! Materials on OpenPrintTag (#275, `docs/design/materials.md`). Behaviour: Connect Local's Materials
//! module observed from outside (`docs/notes/materials-behaviour.md`, clean room); data: the
//! OpenPrintTag database and specification.
//!
//! Step 1 (#278): the OpenPrintTag database as the hub's catalogue, one per hub (Q4). Routes under
//! `/api/v1/materials` (Q2, recommendation (a)): `GET /catalogue`, `POST /catalogue/download`,
//! `GET /catalogue/brands`, `GET /types`.

use crate::Store;
use crate::access::Access;
use crate::store::pg::Bypass;
use axum::{
    Router,
    extract::State,
    extract::{Path, RawQuery},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, patch, post, put},
};
use serde_json::{Map, Value as Json, json};
use serde_norway::Value as Yaml;
use std::collections::{HashMap, HashSet};
use std::io::Read as _;
use std::sync::atomic::{AtomicBool, Ordering};

mod labels;
pub(crate) mod laser;
mod spoolman;
mod spools;
pub(crate) mod tools;
mod weigh;

const MOUNT: &str = "/api/v1/materials";

pub fn routes() -> Router<Store> {
    Router::new()
        .route(&format!("{MOUNT}/catalogue"), get(state))
        .route(&format!("{MOUNT}/catalogue/download"), post(download))
        .route(&format!("{MOUNT}/catalogue/brands"), get(brands))
        .route(&format!("{MOUNT}/types"), get(types))
        .route(&format!("{MOUNT}/materials"), get(list))
        .route(&format!("{MOUNT}/materials/{{uuid}}"), get(detail))
        .route(&format!("{MOUNT}/custom-materials"), post(custom_create))
        .route(
            &format!("{MOUNT}/custom-materials/{{uuid}}"),
            patch(custom_update).delete(custom_delete),
        )
        .route(
            &format!("{MOUNT}/favourites/{{uuid}}"),
            put(favourite).delete(unfavourite),
        )
        .route(
            &format!("{MOUNT}/list-filters"),
            get(filters_get).put(filters_put),
        )
        .route(&format!("{MOUNT}/label-media"), get(label_media))
        .merge(spools::routes())
        .merge(spoolman::routes())
        .merge(labels::routes())
        .merge(laser::routes())
        .merge(weigh::routes())
        .merge(tools::routes())
}

/// Ours (owner 2026-12-05, "tab voor label printers … vul met de bekende types"): the tapes and rolls
/// the label printers' profiles know (`profiles/*/…toml` `media`, the LabelWriters' from DYMO Connect's
/// catalogue), each once per brand with the printers that take it. Not in Connect Local.
async fn label_media() -> Response {
    let mut out: Vec<Json> = Vec::new();
    let mut at: HashMap<(String, String), usize> = HashMap::new();
    let printers = crate::profiles::all()
        .iter()
        .filter(|p| p.kind == maker_connect_protocol::MachineKind::Label);
    for p in printers {
        for m in &p.media {
            let i = *at.entry((p.brand.clone(), m.id.clone())).or_insert_with(|| {
                out.push(json!({"id": m.id, "also": m.also, "brand": p.brand, "name": m.name, "width_mm": m.width_mm,
                    "length_mm": m.length_mm, "ink": m.ink, "background": m.background, "printers": []}));
                out.len() - 1
            });
            out[i]["printers"]
                .as_array_mut()
                .unwrap()
                .push(p.model.clone().into());
        }
    }
    axum::Json(json!({"media": out})).into_response()
}

/// Ours (owner 2026-12-05, "automatisch uit SpoolmanDB aanvullen"): an empty spool's weight where the
/// OpenPrintTag database has no container weight, by brand name and net weight, from SpoolmanDB
/// (`filaments/spool-weights.json`). ponytail: brand names matched exactly; 46 of its 105 match an
/// OpenPrintTag brand name today; an alias table when one is missed.
fn spool_weight(brand: &str, net_g: Option<f64>) -> Option<f64> {
    static LIST: std::sync::LazyLock<Json> = std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!("../../../filaments/spool-weights.json"))
            .unwrap_or_default()
    });
    let net = net_g?;
    LIST["spools"].as_array()?.iter().find_map(|s| {
        (s["brand"].as_str()?.eq_ignore_ascii_case(brand) && s["net_weight_g"].as_f64()? == net)
            .then(|| s["empty_weight_g"].as_f64())?
    })
}

#[test]
fn spoolmandb_knows_devil_designs_spool() {
    assert_eq!(spool_weight("Devil Design", Some(1000.0)), Some(260.0));
    assert_eq!(spool_weight("Devil Design", Some(123.0)), None);
}

/// The limits of behaviour §1.1.
const MAX_ZIP: u64 = 64 << 20;
const MAX_FILE: u64 = 1 << 20;
const MAX_ENTRIES: usize = 50_000;
const MAX_REDIRECTS: u32 = 10;
const DOWNLOAD_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5 * 60);
/// Behaviour §1.1: "default: the OpenPrintTag database main branch on GitHub"; the ZIP's top folder is
/// `openprinttag-database-main/` (§1.2). The exact URL Connect Local uses: not checked.
const DEFAULT_URL: &str =
    "https://github.com/OpenPrintTag/openprinttag-database/archive/refs/heads/main.zip";

// ponytail: the URL and a CA to trust are environment settings read at each import, not a settings
// page; the CA replaces the public roots instead of joining them (Connect Local: "beside the system
// roots"). Enough for the black-box harness; a Settings field when a person needs to change them.
fn catalogue_url() -> String {
    std::env::var("MC_CATALOGUE_URL").unwrap_or_else(|_| DEFAULT_URL.to_owned())
}

/// One import at a time (behaviour §1.6), in this hub process.
static RUNNING: AtomicBool = AtomicBool::new(false);

fn json_text(text: String) -> Response {
    ([(header::CONTENT_TYPE, "application/json")], text).into_response()
}

/// Behaviour §1.5: the state as `GET …/catalogue` answers it, `json_strip_nulls` dropping what is not
/// there (no `meta` before a catalogue is loaded, no `finished` while running).
const STATE_SQL: &str = "SELECT json_strip_nulls(json_build_object(
        'import', json_build_object('phase', phase, 'reason', reason, 'started', started,
                                    'finished', finished, 'unchanged', CASE WHEN unchanged THEN true END),
        'loaded', meta IS NOT NULL, 'meta', meta))::text
     FROM catalogue_state";

async fn state(access: Access, State(store): State<Store>) -> Response {
    let read = crate::stock::in_space!(&store, access.space, |w| async {
        sqlx::query_scalar::<_, String>(STATE_SQL)
            .fetch_one(w.c())
            .await
    });
    match read.await {
        Ok(text) => json_text(text),
        Err(error) => crate::failed(error),
    }
}

async fn brands(access: Access, State(store): State<Store>) -> Response {
    // Behaviour §2.3; the order observed (case 101) is by lower-cased name, code point by code point.
    let read = crate::stock::in_space!(&store, access.space, |w| async {
        sqlx::query_scalar::<_, String>(
            "SELECT json_build_object('brands', COALESCE(json_agg(json_build_object(
                    'uuid', uuid, 'slug', slug, 'name', name) ORDER BY lower(name) COLLATE \"C\"), '[]'))::text
               FROM catalogue_brand",
        )
        .fetch_one(w.c())
        .await
    });
    match read.await {
        Ok(text) => json_text(text),
        Err(error) => crate::failed(error),
    }
}

/// Behaviour §9: `application/problem+json`, `type about:blank`, `params {}`, `retryable false`.
fn problem(status: StatusCode, code: &str, title: &str, detail: &str) -> Response {
    (
        status,
        [(header::CONTENT_TYPE, "application/problem+json")],
        json!({"type": "about:blank", "status": status.as_u16(), "code": code, "title": title,
               "detail": detail, "params": {}, "retryable": false})
        .to_string(),
    )
        .into_response()
}

fn not_found() -> Response {
    problem(
        StatusCode::NOT_FOUND,
        "materials/NOT_FOUND",
        "there is nothing here with that id",
        "not found",
    )
}

fn invalid_query(detail: &str) -> Response {
    problem(
        StatusCode::BAD_REQUEST,
        "materials/INVALID_QUERY",
        "the request could not be read",
        detail,
    )
}

fn material_invalid(detail: &str) -> Response {
    problem(
        StatusCode::UNPROCESSABLE_ENTITY,
        "materials/MATERIAL_INVALID",
        "the material was not accepted",
        detail,
    )
}

/// Every material the caller sees, as one row each (behaviour §2.1): the catalogue's and the caller's
/// custom ones. `$1` is the caller. Its stock (§5.6, cases 267–270, 277a): the live (not archived)
/// spools, with `location` only those there, and then `capacity_g`. `assigned_spools` is 0 until tools
/// (#284).
fn rows_sql(location: Option<i64>) -> String {
    let at = location.map_or(String::new(), |l| format!(" AND s.location_id = {l}"));
    let capacity = if location.is_some() {
        // ponytail: the spools' full minus empty weight (case 268: 3 × (1250 − 250) = 3000); a spool
        // without both weights is not checked, counted as 0.
        ", COALESCE(sum(s.full_weight_g - s.empty_weight_g), 0) AS capacity_g"
    } else {
        ""
    };
    format!(
        "SELECT r.*, st.* FROM ({ROWS_SQL}) r LEFT JOIN LATERAL (
            SELECT count(*) AS spools, COALESCE(sum(s.remaining_weight_g), 0) AS remaining_g{capacity}
              FROM material_spool s WHERE s.material_uuid = r.uuid AND s.archived_at IS NULL{at}) st ON true"
    )
}

const ROWS_SQL: &str = "
    WITH m AS (
        SELECT c.uuid, c.body->>'name' AS name, COALESCE(b.name, '') AS brand_name,
               c.body->>'type' AS type, c.body->>'class' AS class, c.body->>'color_rgba' AS color_rgba,
               c.body->>'abbreviation' AS abbreviation, c.body->>'brand_slug' AS brand_slug, false AS is_custom
          FROM catalogue_material c LEFT JOIN catalogue_brand b ON b.slug = c.body->>'brand_slug'
        UNION ALL
        SELECT uuid, body->>'name', body->>'brand_name', body->>'type', body->>'class', body->>'color_rgba',
               body->>'abbreviation', NULL, true
          FROM material_custom WHERE user_id = $1
    )
    SELECT m.*, EXISTS (SELECT FROM material_favourite f WHERE f.user_id = $1 AND f.uuid = m.uuid) AS is_favourite
      FROM m";

fn row_json(r: &sqlx::postgres::PgRow) -> Json {
    use sqlx::Row as _;
    let mut out = json!({
        "assigned_spools": 0,
        "brand_name": r.get::<String, _>("brand_name"),
        "class": r.get::<String, _>("class"),
        "color_rgba": r.get::<String, _>("color_rgba"),
        "is_custom": r.get::<bool, _>("is_custom"),
        "is_favourite": r.get::<bool, _>("is_favourite"),
        "name": r.get::<String, _>("name"),
        "remaining_g": spools::num(r.get("remaining_g")),
        "spools": r.get::<i64, _>("spools"),
        "type": r.get::<String, _>("type"),
        "uuid": r.get::<String, _>("uuid"),
    });
    if let Ok(c) = r.try_get::<f64, _>("capacity_g") {
        out["capacity_g"] = spools::num(c);
    }
    out
}

/// The query of `GET /materials` (behaviour §2.1) as Connect Local reads it: a pair with a broken `%` escape dropped (case 206), the first
/// value of a key kept (cases 194–195), an empty value as absent (cases 164, 168, 196–199).
fn query_pairs(raw: &Option<String>) -> Vec<(String, String)> {
    let broken = |p: &str| {
        let b = p.as_bytes();
        (0..b.len()).any(|i| {
            b[i] == b'%'
                && !(i + 2 < b.len()
                    && b[i + 1].is_ascii_hexdigit()
                    && b[i + 2].is_ascii_hexdigit())
        })
    };
    let mut out: Vec<(String, String)> = Vec::new();
    for part in raw.as_deref().unwrap_or_default().split('&') {
        if part.is_empty() || broken(part) {
            continue;
        }
        let Some((k, v)) = url::form_urlencoded::parse(part.as_bytes())
            .into_owned()
            .next()
        else {
            continue;
        };
        if !v.is_empty() && !out.iter().any(|(seen, _)| *seen == k) {
            out.push((k, v));
        }
    }
    // Case 203: `limit=abc` is refused before `order=bogus`; the order of the other checks is not
    // checked (ponytail: limit and offset first, the rest as sent).
    out.sort_by_key(|(k, _)| !matches!(k.as_str(), "limit" | "offset"));
    out
}

/// Colour families (behaviour §2.1.3): the twelve names are known, the rule from a colour to its
/// family is not (§13).
fn truthy(v: &str) -> bool {
    // ponytail: only the observed spellings (cases 169-171); `t`, `True` and others not tried.
    matches!(v, "1" | "TRUE" | "true")
}

const COLOUR_FAMILIES: &[&str] = &[
    "black", "white", "grey", "red", "orange", "yellow", "green", "blue", "purple", "pink",
    "brown", "natural",
];

async fn list(access: Access, State(store): State<Store>, RawQuery(raw): RawQuery) -> Response {
    let mut wheres: Vec<String> = Vec::new();
    let mut binds: Vec<String> = Vec::new();
    let (mut order, mut desc, mut limit, mut offset) = (String::new(), false, 25i64, 0i64);
    let mut empty = false;
    let mut location: Option<i64> = None;
    for (key, value) in query_pairs(&raw) {
        let mut bind = |v: String| {
            binds.push(v);
            format!("${}", binds.len() + 1)
        };
        match key.as_str() {
            "q" => {
                // §2.1.1 searches one substring; ours (owner 2026-12-05: "zoekgedrag verbeteren"):
                // every word must be in the name, brand, type or abbreviation, any case, `%` and `_`
                // literal. One word is §2.1.1's search.
                for word in value.split_whitespace() {
                    let n = bind(word.to_lowercase());
                    wheres.push(format!(
                        "(strpos(lower(name), {n}) > 0 OR strpos(lower(brand_name), {n}) > 0
                          OR strpos(lower(type), {n}) > 0 OR strpos(lower(abbreviation), {n}) > 0)"
                    ));
                }
            }
            "brand" => {
                let n = bind(value);
                wheres.push(format!("brand_slug = {n}"));
            }
            "type" => {
                let n = bind(value);
                wheres.push(format!("type = {n}"));
            }
            "class" => {
                let n = bind(value);
                wheres.push(format!("class = {n}"));
            }
            // Cases 169-171: `1` and `TRUE` count as true too; other values not checked.
            "favourites" if truthy(&value) => wheres.push("is_favourite".into()),
            "custom" if truthy(&value) => wheres.push("is_custom".into()),
            "in_stock" if truthy(&value) => wheres.push("spools > 0".into()),
            // No tools before #284: nothing is assigned.
            "assigned" if truthy(&value) => empty = true,
            "location" => {
                if !value.parse::<i64>().is_ok_and(|n| n > 0) {
                    // cases 172, 200–201
                    return invalid_query(&format!(
                        "location is a location id, and it reads {value:?}"
                    ));
                }
                location = value.parse().ok();
                wheres.push("spools > 0".into());
            }
            "color" => {
                if !COLOUR_FAMILIES.contains(&value.as_str()) {
                    return invalid_query(&format!("color {value:?}: invalid"));
                }
                // ponytail: the rule from a hex colour to its family is not known (behaviour §13,
                // design Q6); a family filter finds nothing until it is.
                empty = true;
            }
            "order" => {
                if !["", "name", "brand", "type", "spools", "weight"].contains(&value.as_str()) {
                    return invalid_query(&format!("order {value:?}: invalid"));
                }
                order = value;
            }
            "desc" => desc = truthy(&value),
            "limit" | "offset" => {
                let n = match value.parse::<i64>() {
                    Ok(n) if n >= 0 => n,
                    _ => {
                        return invalid_query(&format!(
                            "{key} is a whole number, and it reads {value:?}"
                        ));
                    }
                };
                if key == "limit" {
                    // §2.1.4: absent or 0 → 25, at most 100.
                    limit = if n == 0 { 25 } else { n.min(100) };
                } else {
                    offset = n;
                }
            }
            _ => {}
        }
    }
    if empty {
        wheres.push("false".into());
    }
    let dir = if desc { "DESC" } else { "ASC" };
    // §2.1.2: cases 050–058; ties by uuid ascending, also under desc (cases 176, 192). Spools and weight are
    // all 0 before step 3, so those orders fall back to the name (ponytail: their own order is step 3).
    // ponytail: `lower()` in the database's collation; Connect Local's for non-ASCII names is not
    // checked (behaviour §2.1.2).
    let key = match order.as_str() {
        "brand" => format!("lower(brand_name) {dir}, lower(name) {dir}"),
        "type" => format!("type COLLATE \"C\" {dir}, lower(name) {dir}"),
        _ => format!("lower(name) {dir}"),
    };
    let filter = if wheres.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", wheres.join(" AND "))
    };
    let rows = rows_sql(location);
    let sql = format!(
        "SELECT *, count(*) OVER () AS total FROM ({rows}) r{filter}
          ORDER BY {key}, uuid LIMIT {limit} OFFSET {offset}"
    );
    let total_sql = format!("SELECT count(*) FROM ({rows}) r{filter}");
    let user = access.user_id;
    let read = crate::stock::in_space!(&store, access.space, |w| async {
        let mut q = sqlx::query(sqlx::AssertSqlSafe(sql.clone())).bind(user);
        for b in &binds {
            q = q.bind(b);
        }
        let rows = q.fetch_all(w.c()).await?;
        let mut t = sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(total_sql.clone())).bind(user);
        for b in &binds {
            t = t.bind(b);
        }
        let total = t.fetch_one(w.c()).await?;
        // §5.6 (case 269): the totals over every live spool, not only the rows shown.
        let stock: (i64, f64) = sqlx::query_as(
            "SELECT count(*), COALESCE(sum(remaining_weight_g), 0) FROM material_spool WHERE archived_at IS NULL",
        )
        .fetch_one(w.c())
        .await?;
        Ok::<_, sqlx::Error>((rows, total, stock))
    });
    match read.await {
        Ok((rows, total, (stock_spools, stock_g))) => {
            let n = rows.len() as i64;
            let mut out = json!({
                "rows": rows.iter().map(row_json).collect::<Vec<_>>(),
                "total": total, "stock_g": spools::num(stock_g), "stock_spools": stock_spools,
            });
            if offset + n < total {
                out["next"] = json!(offset + n);
            }
            axum::Json(out).into_response()
        }
        Err(error) => crate::failed(error),
    }
}

async fn detail(access: Access, State(store): State<Store>, Path(uuid): Path<String>) -> Response {
    let user = access.user_id;
    let read = crate::stock::in_space!(&store, access.space, |w| async {
        let row = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT * FROM ({}) r WHERE uuid = $2 LIMIT 1",
            rows_sql(None)
        )))
        .bind(user)
        .bind(&uuid)
        .fetch_optional(w.c())
        .await?;
        let Some(row) = row else { return Ok(None) };
        use sqlx::Row as _;
        let extra: Json = if row.get::<bool, _>("is_custom") {
            let body: Json = sqlx::query_scalar(
                "SELECT body FROM material_custom WHERE user_id = $1 AND uuid = $2",
            )
            .bind(user)
            .bind(&uuid)
            .fetch_one(w.c())
            .await?;
            json!({"custom": body, "packages": []})
        } else {
            // §2.2 (case 100): the material as imported, its packages with their container's name and
            // empty weight (§1.3).
            let (material, packages): (Json, Json) = sqlx::query_as(
                "SELECT m.body::jsonb, COALESCE((SELECT jsonb_agg(
                        p.body::jsonb || jsonb_build_object('container_name', COALESCE(k.body->>'name', ''))
                          || COALESCE(jsonb_build_object('empty_weight_g', (k.body->'empty_weight')::jsonb)
                                      - CASE WHEN k.body->'empty_weight' IS NULL THEN 'empty_weight_g' ELSE '' END,
                                      '{}')
                        ORDER BY p.ctid)
                      FROM catalogue_package p
                      LEFT JOIN LATERAL (SELECT body FROM catalogue_container WHERE slug = p.body->>'container_slug' LIMIT 1) k ON true
                     WHERE p.material_slug = m.slug), '[]')
                   FROM catalogue_material m WHERE m.uuid = $1 LIMIT 1",
            )
            .bind(&uuid)
            .fetch_one(w.c())
            .await?;
            json!({"material": material, "packages": packages})
        };
        let mut out = row_json(&row);
        for (k, v) in extra.as_object().into_iter().flatten() {
            out[k] = v.clone();
        }
        let brand = out["brand_name"].as_str().unwrap_or_default().to_owned();
        for p in out["packages"].as_array_mut().into_iter().flatten() {
            if p.get("empty_weight_g").is_none()
                && let Some(g) = spool_weight(&brand, p["net_weight_g"].as_f64())
            {
                p["empty_weight_g"] = g.into();
                p["empty_weight_from"] = "SpoolmanDB".into();
            }
        }
        Ok::<_, sqlx::Error>(Some(out))
    });
    match read.await {
        Ok(Some(out)) => axum::Json(sorted(out)).into_response(),
        Ok(None) => not_found(),
        Err(error) => crate::failed(error),
    }
}

/// Keys in byte order, as Connect Local answers (its Go maps): `serde_json` here keeps insertion order.
fn sorted(v: Json) -> Json {
    match v {
        Json::Object(m) => {
            let mut keys: Vec<_> = m.into_iter().collect();
            keys.sort_by(|a, b| a.0.cmp(&b.0));
            Json::Object(keys.into_iter().map(|(k, v)| (k, sorted(v))).collect())
        }
        Json::Array(a) => Json::Array(a.into_iter().map(sorted).collect()),
        other => other,
    }
}

/// The text fields of a custom material (behaviour §3.1, case 039: `""` when not sent).
const CUSTOM_TEXTS: &[&str] = &[
    "abbreviation",
    "brand_name",
    "color_rgba",
    "ral_code",
    "type",
];
/// Its lists (`[]` when not sent).
const CUSTOM_LISTS: &[&str] = &["certifications", "secondary_colors", "tags"];
/// Its numbers (absent when not sent; a `0` sent is kept, case 128).
const CUSTOM_NUMBERS: &[&str] = &[
    "diameter_um",
    "density",
    "min_print_temp",
    "max_print_temp",
    "preheat_temp",
    "min_bed_temp",
    "max_bed_temp",
    "chamber_temp",
    "min_chamber_temp",
    "max_chamber_temp",
    "drying_temp",
    "drying_time_min",
    "min_nozzle_diameter",
    "transmission_distance",
    "hardness_shore_a",
    "hardness_shore_d",
];

fn hex_colour(c: &str) -> bool {
    let hex = c.strip_prefix('#').unwrap_or_default();
    matches!(hex.len(), 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit())
}

/// A custom material's fields from its body, checked as behaviour §3.1 (cases 128–134, 161–162).
/// `Err` is the problem's `detail`.
fn custom_fields(body: &[u8]) -> Result<Map<String, Json>, String> {
    let invalid = |d: &str| format!("{d}: invalid");
    let sent: Json = serde_json::from_slice(body)
        .map_err(|e| format!("the body is not what this route reads: {e}"))?;
    let Json::Object(sent) = sent else {
        return Err("the body is not what this route reads: not a JSON object".into());
    };
    // Cases 182, 219, 221: the body is read whole (an unknown field, a value of the wrong type)
    // before the name and class are checked.
    // ponytail: field names match exactly; Go's decoder matches them case-insensitively. Other
    // edges are listed "not checked" in behaviour §3.1; add cases before changing this.
    let known = |k: &str| {
        ["name", "class"]
            .iter()
            .chain(CUSTOM_TEXTS)
            .chain(CUSTOM_LISTS)
            .chain(CUSTOM_NUMBERS)
            .any(|n| *n == k)
    };
    if let Some(k) = sent.keys().find(|k| !known(k)) {
        return Err(format!(
            "the body is not what this route reads: json: unknown field {k:?}"
        ));
    }
    // ponytail: only `diameter_um` is seen to be a whole number (case 219); which other numbers are
    // is not checked.
    if let Some(n @ Json::Number(x)) = sent.get("diameter_um")
        && !x.is_i64()
    {
        return Err(format!(
            "the body is not what this route reads: json: cannot unmarshal number {n} into Go struct field MaterialFields.diameter_um of type int"
        ));
    }
    for key in ["name", "class"].iter().chain(CUSTOM_TEXTS) {
        if !matches!(sent.get(*key), None | Some(Json::Null | Json::String(_))) {
            return Err(format!(
                "the body is not what this route reads: {key} is not a string"
            ));
        }
    }
    let name = sent.get("name").and_then(Json::as_str).unwrap_or_default();
    let class = sent.get("class").and_then(Json::as_str).unwrap_or_default();
    if name.trim().is_empty() || !["FFF", "SLA"].contains(&class) {
        return Err(invalid("custom material needs a name and class FFF or SLA"));
    }
    let mut out = Map::new();
    for key in ["name", "class"].iter().chain(CUSTOM_TEXTS) {
        let v = match sent.get(*key) {
            None | Some(Json::Null) => "",
            Some(Json::String(s)) => s.as_str(),
            Some(_) => {
                return Err(format!(
                    "the body is not what this route reads: {key} is not a string"
                ));
            }
        };
        if v.len() > 200
            || v.chars()
                .any(|c| c.is_control() && !matches!(c, '\t' | '\r' | '\n'))
        {
            return Err(invalid(
                "a text of a custom material is at most 200 bytes of plain text",
            ));
        }
        if *key == "color_rgba" && !v.is_empty() && !hex_colour(v) {
            return Err(invalid(&format!(
                "colour {v:?} is not #rrggbb or #rrggbbaa"
            )));
        }
        out.insert((*key).into(), v.into());
    }
    for key in CUSTOM_LISTS {
        let items: Vec<String> = match sent.get(*key) {
            None | Some(Json::Null) => Vec::new(),
            Some(v) => serde_json::from_value(v.clone())
                .map_err(|e| format!("the body is not what this route reads: {key}: {e}"))?,
        };
        let max = if *key == "secondary_colors" { 5 } else { 64 };
        if items.len() > max {
            return Err(invalid(
                "a custom material lists at most 5 colours and 64 labels",
            ));
        }
        for item in &items {
            if *key == "secondary_colors" {
                if !hex_colour(item) {
                    return Err(invalid(&format!(
                        "secondary colour {item:?} is not #rrggbb or #rrggbbaa"
                    )));
                }
            } else if item.is_empty()
                || !item
                    .bytes()
                    .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_'))
            {
                return Err(invalid(&format!(
                    "label {item:?} is not a lower_snake identifier"
                )));
            }
        }
        out.insert((*key).into(), json!(items));
    }
    for key in CUSTOM_NUMBERS {
        match sent.get(*key) {
            None | Some(Json::Null) => {}
            Some(Json::Number(x)) => {
                // Case 230: `1.0` is answered as `1`.
                let v = match x.as_f64() {
                    Some(f) if !x.is_i64() && f.fract() == 0.0 && f.abs() < 9e15 => json!(f as i64),
                    _ => Json::Number(x.clone()),
                };
                out.insert((*key).into(), v);
            }
            Some(_) => {
                return Err(format!(
                    "the body is not what this route reads: {key} is not a number"
                ));
            }
        }
    }
    Ok(out)
}

/// RFC 3339 in UTC with microseconds, as Connect Local writes `created_at` (case 128).
fn stamp() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let iso = crate::dates::iso(now.as_secs() as i64);
    format!("{}.{:06}Z", iso.trim_end_matches('Z'), now.subsec_micros())
}

/// A random UUID (version 4), as Connect Local's custom ids are (case 128: `…-430e-932e-…`).
fn uuid_v4() -> String {
    let mut u: [u8; 16] = rand::random();
    u[6] = (u[6] & 0x0f) | 0x40;
    u[8] = (u[8] & 0x3f) | 0x80;
    opt_uuid::format(&u)
}

async fn custom_create(
    access: Access,
    State(store): State<Store>,
    body: axum::body::Bytes,
) -> Response {
    let mut fields = match custom_fields(&body) {
        Ok(f) => f,
        Err(detail) => return material_invalid(&detail),
    };
    let (uuid, at) = (uuid_v4(), stamp());
    fields.insert("uuid".into(), uuid.clone().into());
    fields.insert("created_at".into(), at.clone().into());
    fields.insert("updated_at".into(), at.into());
    let record = sorted(Json::Object(fields));
    let user = access.user_id;
    let write = crate::stock::in_space!(&store, access.space, |w| async {
        let space = w.space;
        sqlx::query(
            "INSERT INTO material_custom (space_id, uuid, user_id, body) VALUES ($1, $2, $3, $4)",
        )
        .bind(space)
        .bind(&uuid)
        .bind(user)
        .bind(&record)
        .execute(w.c())
        .await
    });
    match write.await {
        Ok(_) => (StatusCode::CREATED, axum::Json(record)).into_response(),
        Err(error) => crate::failed(error),
    }
}

async fn custom_update(
    access: Access,
    State(store): State<Store>,
    Path(uuid): Path<String>,
    body: axum::body::Bytes,
) -> Response {
    let mut fields = match custom_fields(&body) {
        Ok(f) => f,
        Err(detail) => return material_invalid(&detail),
    };
    fields.insert("uuid".into(), uuid.clone().into());
    fields.insert("updated_at".into(), stamp().into());
    let user = access.user_id;
    // §3.2 (cases 137–138): every field replaced, `created_at` kept.
    let write = crate::stock::in_space!(&store, access.space, |w| async {
        let created: Option<Json> = sqlx::query_scalar(
            "SELECT body->'created_at' FROM material_custom WHERE user_id = $1 AND uuid = $2",
        )
        .bind(user)
        .bind(&uuid)
        .fetch_optional(w.c())
        .await?;
        let Some(created) = created else {
            return Ok(None);
        };
        fields.insert("created_at".into(), created);
        let record = sorted(Json::Object(fields.clone()));
        sqlx::query("UPDATE material_custom SET body = $3 WHERE user_id = $1 AND uuid = $2")
            .bind(user)
            .bind(&uuid)
            .bind(&record)
            .execute(w.c())
            .await?;
        Ok::<_, sqlx::Error>(Some(record))
    });
    match write.await {
        Ok(Some(record)) => axum::Json(record).into_response(),
        Ok(None) => not_found(),
        Err(error) => crate::failed(error),
    }
}

async fn custom_delete(
    access: Access,
    State(store): State<Store>,
    Path(uuid): Path<String>,
) -> Response {
    let user = access.user_id;
    // §3.3: the material and its favourites; not while a spool in stock is of it (case 301).
    // ponytail: an archived spool's material: not checked, counted as not in stock.
    let write = crate::stock::in_space!(&store, access.space, |w| async {
        let in_use: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT FROM material_spool WHERE material_uuid = $1 AND archived_at IS NULL)",
        )
        .bind(&uuid)
        .fetch_one(w.c())
        .await?;
        if in_use {
            return Ok(u64::MAX);
        }
        let gone = sqlx::query("DELETE FROM material_custom WHERE user_id = $1 AND uuid = $2")
            .bind(user)
            .bind(&uuid)
            .execute(w.c())
            .await?
            .rows_affected();
        sqlx::query("DELETE FROM material_favourite WHERE uuid = $1")
            .bind(&uuid)
            .execute(w.c())
            .await?;
        Ok::<_, sqlx::Error>(gone)
    });
    match write.await {
        Ok(0) => not_found(),
        Ok(u64::MAX) => problem(
            StatusCode::CONFLICT,
            "materials/MATERIAL_IN_USE",
            "a spool in stock is still of this material",
            "in use",
        ),
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => crate::failed(error),
    }
}

async fn favourite(
    access: Access,
    State(store): State<Store>,
    Path(uuid): Path<String>,
) -> Response {
    let user = access.user_id;
    let write = crate::stock::in_space!(&store, access.space, |w| async {
        // §3.4: a material the caller sees, or 404 (case 142); a second star changes nothing (158).
        let seen: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT FROM catalogue_material WHERE uuid = $2)
                 OR EXISTS (SELECT FROM material_custom WHERE user_id = $1 AND uuid = $2)",
        )
        .bind(user)
        .bind(&uuid)
        .fetch_one(w.c())
        .await?;
        if seen {
            let space = w.space;
            sqlx::query(
                "INSERT INTO material_favourite (space_id, user_id, uuid) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
            )
            .bind(space)
            .bind(user)
            .bind(&uuid)
            .execute(w.c())
            .await?;
        }
        Ok::<_, sqlx::Error>(seen)
    });
    match write.await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => not_found(),
        Err(error) => crate::failed(error),
    }
}

async fn unfavourite(
    access: Access,
    State(store): State<Store>,
    Path(uuid): Path<String>,
) -> Response {
    let user = access.user_id;
    // §3.4: 204, also when it was not starred (case 144).
    let write = crate::stock::in_space!(&store, access.space, |w| async {
        sqlx::query("DELETE FROM material_favourite WHERE user_id = $1 AND uuid = $2")
            .bind(user)
            .bind(&uuid)
            .execute(w.c())
            .await
    });
    match write.await {
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => crate::failed(error),
    }
}

async fn filters_get(access: Access, State(store): State<Store>) -> Response {
    let user = access.user_id;
    let read = crate::stock::in_space!(&store, access.space, |w| async {
        sqlx::query_scalar::<_, Json>("SELECT filters FROM material_list_filter WHERE user_id = $1")
            .bind(user)
            .fetch_optional(w.c())
            .await
    });
    match read.await {
        // §8 (case 155): `{}` when none were saved.
        Ok(f) => axum::Json(json!({"filters": f.unwrap_or_else(|| json!({}))})).into_response(),
        Err(error) => crate::failed(error),
    }
}

async fn filters_put(
    access: Access,
    State(store): State<Store>,
    body: axum::body::Bytes,
) -> Response {
    // §8: a JSON object of at most 2048 bytes (cases 068–070, 189–190). ponytail: Connect Local
    // answers bodies of 10 000 bytes and more with its host's limit texts (§8); ours keeps this one.
    let filters = match serde_json::from_slice::<Json>(&body) {
        Ok(f @ Json::Object(_)) if body.len() <= 2048 => f,
        _ => return invalid_query("filters are not a JSON object of at most 2048 bytes: invalid"),
    };
    let user = access.user_id;
    let write = crate::stock::in_space!(&store, access.space, |w| async {
        let space = w.space;
        sqlx::query(
            "INSERT INTO material_list_filter (space_id, user_id, filters) VALUES ($1, $2, $3)
             ON CONFLICT (space_id, user_id) DO UPDATE SET filters = EXCLUDED.filters",
        )
        .bind(space)
        .bind(user)
        .bind(&filters)
        .execute(w.c())
        .await
    });
    match write.await {
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => crate::failed(error),
    }
}

async fn types(access: Access, State(store): State<Store>) -> Response {
    // Behaviour §2.3, cases 002a, 115, 136a: distinct, byte order, the empty type left out; the
    // caller's custom types with them.
    let user = access.user_id;
    let read = crate::stock::in_space!(&store, access.space, |w| async {
        sqlx::query_scalar::<_, String>(
            "SELECT json_build_object('types', COALESCE(json_agg(t ORDER BY t COLLATE \"C\"), '[]'))::text
               FROM (SELECT body->>'type' AS t FROM catalogue_material
                     UNION SELECT body->>'type' FROM material_custom WHERE user_id = $1) d WHERE t <> ''",
        )
        .bind(user)
        .fetch_one(w.c())
        .await
    });
    match read.await {
        Ok(text) => json_text(text),
        Err(error) => crate::failed(error),
    }
}

/// Behaviour §1.6: `202` with the state, or `409 materials/IMPORT_RUNNING` (case 083).
async fn download(_: Access, State(store): State<Store>) -> Response {
    if RUNNING.swap(true, Ordering::SeqCst) {
        return (
            StatusCode::CONFLICT,
            [(header::CONTENT_TYPE, "application/problem+json")],
            json!({"type": "about:blank", "status": 409, "code": "materials/IMPORT_RUNNING",
                   "title": "the catalogue is already being downloaded",
                   "detail": "an import is already running", "params": {}, "retryable": false})
            .to_string(),
        )
            .into_response();
    }
    let pool = store.pg().admin(Bypass::Catalogue);
    let started = sqlx::query_scalar::<_, String>(sqlx::AssertSqlSafe(format!(
        "WITH s AS (UPDATE catalogue_state SET phase = 'running', reason = NULL, started = now(),
                    finished = NULL, unchanged = false RETURNING *) {}",
        STATE_SQL.replace("FROM catalogue_state", "FROM s")
    )))
    .fetch_one(pool)
    .await;
    match started {
        Ok(text) => {
            tokio::spawn(import(store));
            (
                StatusCode::ACCEPTED,
                [(header::CONTENT_TYPE, "application/json")],
                text,
            )
                .into_response()
        }
        Err(error) => {
            RUNNING.store(false, Ordering::SeqCst);
            crate::failed(error)
        }
    }
}

// ponytail: no 10-minute limit on the whole import (§1.6): the download has its 5 minutes, reading
// and storing take seconds. Add a `tokio::time::timeout` when a step is seen to hang.
async fn import(store: Store) {
    let read = tokio::task::spawn_blocking(|| {
        let zip = fetch(&catalogue_url()).map_err(|_| "download")?;
        read_zip(&zip).map_err(|_| "catalogue")
    })
    .await
    .unwrap_or(Err("catalogue"));
    let ended = match read {
        Ok(catalogue) => swap(&store, catalogue).await,
        Err(reason) => fail(&store, reason).await,
    };
    if let Err(error) = ended {
        eprintln!("materials: the catalogue import could not record its end: {error}");
    }
    RUNNING.store(false, Ordering::SeqCst);
}

async fn fail(store: &Store, reason: &str) -> sqlx::Result<()> {
    sqlx::query("UPDATE catalogue_state SET phase = 'failed', reason = $1, finished = now()")
        .bind(reason)
        .execute(store.pg().admin(Bypass::Catalogue))
        .await
        .map(drop)
}

/// One transaction replaces every catalogue row (§1.6); the same `data_hash` keeps what is there and
/// says `unchanged` (cases 084, 088).
async fn swap(store: &Store, c: Catalogue) -> sqlx::Result<()> {
    let pool = store.pg().admin(Bypass::Catalogue);
    let stored = async {
        let mut tx = pool.begin().await?;
        let same: bool = sqlx::query_scalar(
            // A catalogue imported before packages kept their exact diameter is read again (#126).
            "SELECT COALESCE(meta->>'data_hash' = $1, false)
                    AND NOT EXISTS (SELECT 1 FROM catalogue_package
                                     WHERE filament_diameter IS NULL AND body->>'diameter_um' IS NOT NULL)
               FROM catalogue_state",
        )
        .bind(&c.data_hash)
        .fetch_one(&mut *tx)
        .await?;
        if same {
            sqlx::query(
                "UPDATE catalogue_state SET phase = 'idle', finished = now(), unchanged = true",
            )
            .execute(&mut *tx)
            .await?;
            return tx.commit().await;
        }
        for sql in [
            "DELETE FROM catalogue_brand",
            "DELETE FROM catalogue_material",
            "DELETE FROM catalogue_package",
            "DELETE FROM catalogue_container",
        ] {
            sqlx::query(sql).execute(&mut *tx).await?;
        }
        for (sql, rows) in [
            (
                "INSERT INTO catalogue_brand (uuid, slug, name)
              SELECT e->>'uuid', e->>'slug', e->>'name' FROM json_array_elements($1::json) e",
                &c.brands,
            ),
            (
                "INSERT INTO catalogue_material (uuid, slug, body)
              SELECT e->>'uuid', e->>'slug', e FROM json_array_elements($1::json) e",
                &c.materials,
            ),
            (
                "INSERT INTO catalogue_container (uuid, slug, body)
              SELECT e->>'uuid', e->>'slug', e FROM json_array_elements($1::json) e",
                &c.containers,
            ),
        ] {
            sqlx::query(sql)
                .bind(Json::Array(rows.clone()).to_string())
                .execute(&mut *tx)
                .await?;
        }
        // Each package with its exact diameter beside it, so `body` stays Connect Local's answer.
        let pairs: Vec<Json> = c
            .packages
            .iter()
            .zip(&c.package_diameters)
            .map(|(p, d)| json!([p, d]))
            .collect();
        sqlx::query(
            "INSERT INTO catalogue_package (uuid, material_slug, filament_diameter, body)
              SELECT e->0->>'uuid', e->0->>'material_slug', (e->>1)::double precision, e->0
                FROM json_array_elements($1::json) e",
        )
        .bind(Json::Array(pairs).to_string())
        .execute(&mut *tx)
        .await?;
        let meta = json!({
            "brands": c.brands.len(), "materials": c.materials.len(), "packages": c.packages.len(),
            "containers": c.containers.len(), "skipped": c.skipped, "data_hash": c.data_hash,
            "last_modified": c.last_modified, "imported_at": crate::dates::iso(crate::store::now()),
        });
        sqlx::query("UPDATE catalogue_state SET phase = 'idle', finished = now(), meta = $1::json")
            .bind(meta.to_string())
            .execute(&mut *tx)
            .await?;
        tx.commit().await
    };
    match stored.await {
        Ok(()) => {
            store.committed(0);
            Ok(())
        }
        Err(error) => {
            eprintln!("materials: storing the catalogue failed: {error}");
            fail(store, "store").await
        }
    }
}

/// The ZIP over HTTPS only, at most 10 redirects, 5 minutes, 64 MiB (§1.1). What Connect Local
/// answers over 64 MiB or 50 000 entries: not checked; ours fails the import.
fn fetch(url: &str) -> Result<Vec<u8>, String> {
    let mut agent = ureq::AgentBuilder::new()
        .https_only(true)
        .redirects(MAX_REDIRECTS)
        .timeout(DOWNLOAD_TIMEOUT);
    if let Ok(path) = std::env::var("MC_CATALOGUE_CA") {
        use ureq::rustls::pki_types::{CertificateDer, pem::PemObject as _};
        let pem = std::fs::read(&path).map_err(|e| format!("{path}: {e}"))?;
        let mut roots = ureq::rustls::RootCertStore::empty();
        for cert in CertificateDer::pem_slice_iter(&pem) {
            roots
                .add(cert.map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
        }
        let tls = ureq::rustls::ClientConfig::builder()
            .with_root_certificates(roots)
            .with_no_client_auth();
        agent = agent.tls_config(std::sync::Arc::new(tls));
    }
    let response = agent.build().get(url).call().map_err(|e| e.to_string())?;
    let mut zip = Vec::new();
    response
        .into_reader()
        .take(MAX_ZIP + 1)
        .read_to_end(&mut zip)
        .map_err(|e| e.to_string())?;
    if zip.len() as u64 > MAX_ZIP {
        return Err("over 64 MiB".into());
    }
    Ok(zip)
}

/// What one import read: the rows as the API answers them (§1.3), and how many files were skipped.
#[derive(Debug, Default)]
pub struct Catalogue {
    pub brands: Vec<Json>,
    pub materials: Vec<Json>,
    pub packages: Vec<Json>,
    /// Each package's `filament_diameter` as the YAML writes it (Spoolman's API, #126), in `packages` order.
    pub package_diameters: Vec<Option<f64>>,
    pub containers: Vec<Json>,
    pub skipped: usize,
    pub data_hash: String,
    pub last_modified: String,
}

/// The ZIP read (§1.2): an error fails the import at step `catalogue` (cases 116–122).
pub fn read_zip(bytes: &[u8]) -> Result<Catalogue, String> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
    if zip.len() > MAX_ENTRIES {
        return Err("over 50 000 entries".into());
    }
    let mut manifest = None;
    let mut folders: HashMap<String, Vec<Option<Map<String, Json>>>> = HashMap::new();
    for i in 0..zip.len() {
        let mut file = zip.by_index(i).map_err(|e| e.to_string())?;
        if file.is_dir() {
            continue;
        }
        let mut data = Vec::new();
        (&mut file)
            .take(MAX_FILE + 1)
            .read_to_end(&mut data)
            .map_err(|e| e.to_string())?;
        if data.len() as u64 > MAX_FILE {
            return Err(format!("{} is over 1 MiB", file.name().unwrap_or_default()));
        }
        let name = file.name().map_err(|e| e.to_string())?.into_owned();
        // `<top>/data/<folder>/…/x.yaml`, the top folder's name as GitHub gives it.
        let Some(path) = name
            .split_once('/')
            .and_then(|(_, p)| p.strip_prefix("data/"))
        else {
            continue;
        };
        if path == "manifest.yaml" {
            manifest = Some(parse(&data).ok_or("data/manifest.yaml does not parse")?);
            continue;
        }
        let Some((folder, _)) = path.split_once('/') else {
            continue;
        };
        if !path.ends_with(".yaml") {
            continue;
        }
        folders
            .entry(folder.to_owned())
            .or_default()
            .push(parse(&data));
    }
    let manifest = manifest.ok_or("no data/manifest.yaml")?;
    let mut c = Catalogue {
        data_hash: text(&manifest, "data_hash"),
        last_modified: text(&manifest, "last_modified"),
        ..Catalogue::default()
    };
    let mut take = |name: &str| folders.remove(name).unwrap_or_default();
    let (brands, materials, packages, containers) = (
        take("brands"),
        take("materials"),
        take("material-packages"),
        take("material-containers"),
    );

    // A uuid met before in the same folder: skipped, the first in ZIP order stays (cases 111–114).
    let mut seen: HashSet<String> = HashSet::new();
    let mut first = |kind: &str, uuid: &str| seen.insert(format!("{kind}/{uuid}"));

    let mut brand_uuid: HashMap<String, opt_uuid::Uuid> = HashMap::new();
    for y in brands {
        let Some(y) = y else {
            c.skipped += 1;
            continue;
        };
        let uuid = match (
            y.get("uuid").and_then(Json::as_str),
            y.get("name").and_then(Json::as_str),
        ) {
            (Some(u), _) => u.to_owned(),
            (None, Some(name)) => opt_uuid::format(&opt_uuid::brand(name)),
            (None, None) => {
                c.skipped += 1;
                continue;
            }
        };
        if !first("brand", &uuid) {
            c.skipped += 1;
            continue;
        }
        if let Some(u) = opt_uuid::read(&uuid) {
            brand_uuid.insert(text(&y, "slug"), u);
        }
        c.brands
            .push(json!({"uuid": uuid, "slug": text(&y, "slug"), "name": text(&y, "name")}));
    }

    // material slug → its brand's uuid, for a package's derived uuid.
    let mut material_brand: HashMap<String, Option<opt_uuid::Uuid>> = HashMap::new();
    for y in materials {
        let Some(y) = y else {
            c.skipped += 1;
            continue;
        };
        let brand_slug = slug_of(&y, "brand");
        let brand = brand_uuid.get(&brand_slug).copied();
        let uuid = match (
            y.get("uuid").and_then(Json::as_str),
            y.get("name").and_then(Json::as_str),
            brand,
        ) {
            (Some(u), _, _) => u.to_owned(),
            (None, Some(name), Some(b)) => opt_uuid::format(&opt_uuid::material(&b, name)),
            _ => {
                c.skipped += 1;
                continue;
            }
        };
        if !first("material", &uuid) {
            c.skipped += 1;
            continue;
        }
        material_brand.insert(text(&y, "slug"), brand);
        c.materials.push(material(&y, uuid, brand_slug));
    }

    for y in packages {
        let Some(y) = y else {
            c.skipped += 1;
            continue;
        };
        let gtin = match y.get("gtin") {
            Some(Json::String(s)) => s.clone(),
            Some(Json::Number(n)) => n.to_string(),
            _ => String::new(),
        };
        let material_slug = slug_of(&y, "material");
        let brand = material_brand.get(&material_slug).copied().flatten();
        let uuid = match (y.get("uuid").and_then(Json::as_str), brand) {
            (Some(u), _) => Some(u.to_owned()),
            (None, Some(b)) if !gtin.is_empty() => {
                Some(opt_uuid::format(&opt_uuid::package(&b, &gtin)))
            }
            // ponytail: Connect Local gives these an id from the slug by a rule not known from
            // outside (behaviour §1.4: not checked); ours stores none until the rule is known.
            (None, _) if y.contains_key("slug") => None,
            _ => {
                c.skipped += 1;
                continue;
            }
        };
        if let Some(u) = &uuid
            && !first("package", u)
        {
            c.skipped += 1;
            continue;
        }
        c.package_diameters
            .push(y.get("filament_diameter").and_then(Json::as_f64));
        c.packages.push(package(&y, uuid, gtin, material_slug));
    }

    for y in containers {
        let Some(y) = y else {
            c.skipped += 1;
            continue;
        };
        // A container without uuid: skipped (case 106).
        let Some(uuid) = y.get("uuid").and_then(Json::as_str).map(str::to_owned) else {
            c.skipped += 1;
            continue;
        };
        if !first("container", &uuid) {
            c.skipped += 1;
            continue;
        }
        let mut row = json!({"uuid": uuid, "slug": text(&y, "slug"), "name": text(&y, "name")});
        if let Some(w) = y.get("empty_weight").filter(|v| v.is_number()) {
            row["empty_weight"] = w.clone();
        }
        c.containers.push(row);
    }
    Ok(c)
}

/// A YAML file as a JSON object; `None` when it does not parse or is not a map (skipped, §1.2).
fn parse(data: &[u8]) -> Option<Map<String, Json>> {
    let yaml: Yaml = serde_norway::from_slice(data).ok()?;
    match serde_json::to_value(yaml).ok()? {
        Json::Object(map) => Some(map),
        _ => None,
    }
}

fn text(y: &Map<String, Json>, key: &str) -> String {
    y.get(key)
        .and_then(Json::as_str)
        .unwrap_or_default()
        .to_owned()
}

/// `brand: {slug: …}` and the like.
fn slug_of(y: &Map<String, Json>, key: &str) -> String {
    y.get(key)
        .and_then(|v| v.get("slug"))
        .and_then(Json::as_str)
        .unwrap_or_default()
        .to_owned()
}

/// Behaviour §1.3: `#rrggbb` or `#rrggbbaa` as written; anything else `""` (case 126).
fn colour(y: &Map<String, Json>) -> String {
    let c = y
        .get("primary_color")
        .and_then(|v| v.get("color_rgba"))
        .and_then(Json::as_str)
        .unwrap_or_default();
    let hex = c.strip_prefix('#').unwrap_or_default();
    if matches!(hex.len(), 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        c.to_owned()
    } else {
        String::new()
    }
}

/// The YAML keys under `properties` and the answer's names (behaviour §1.3, case 100).
const PROPERTIES: &[(&str, &str)] = &[
    ("density", "density"),
    ("hardness_shore_d", "hardness_shore_d"),
    ("min_print_temperature", "min_print_temp"),
    ("max_print_temperature", "max_print_temp"),
    ("preheat_temperature", "preheat_temp"),
    ("min_bed_temperature", "min_bed_temp"),
    ("max_bed_temperature", "max_bed_temp"),
    ("chamber_temperature", "chamber_temp"),
    ("min_chamber_temperature", "min_chamber_temp"),
    ("max_chamber_temperature", "max_chamber_temp"),
    ("drying_temperature", "drying_temp"),
    ("drying_time", "drying_time_min"),
];

fn material(y: &Map<String, Json>, uuid: String, brand_slug: String) -> Json {
    let mut m = Map::new();
    m.insert("uuid".into(), uuid.into());
    m.insert("slug".into(), text(y, "slug").into());
    m.insert("brand_slug".into(), brand_slug.into());
    m.insert("name".into(), text(y, "name").into());
    m.insert("class".into(), text(y, "class").into());
    m.insert("type".into(), text(y, "type").into());
    m.insert("abbreviation".into(), text(y, "abbreviation").into());
    m.insert("color_rgba".into(), colour(y).into());
    if let Some(Json::Object(p)) = y.get("properties") {
        for (from, to) in PROPERTIES {
            if let Some(v) = p.get(*from).filter(|v| v.is_number()) {
                m.insert((*to).into(), v.clone());
            }
        }
    }
    if let Some(tags @ Json::Array(_)) = y.get("tags") {
        m.insert("tags".into(), tags.clone());
    }
    Json::Object(m)
}

fn package(
    y: &Map<String, Json>,
    uuid: Option<String>,
    gtin: String,
    material_slug: String,
) -> Json {
    let mut m = Map::new();
    if let Some(u) = uuid {
        m.insert("uuid".into(), u.into());
    }
    m.insert("slug".into(), text(y, "slug").into());
    m.insert("class".into(), text(y, "class").into());
    m.insert("material_slug".into(), material_slug.into());
    m.insert("container_slug".into(), slug_of(y, "container").into());
    m.insert("gtin".into(), gtin.into());
    if let Some(v) = y.get("nominal_netto_full_weight").filter(|v| v.is_number()) {
        m.insert("net_weight_g".into(), v.clone());
    }
    // Observed: 1.75 → 1, 2.85 → 2 (cases 100, 125); other values not checked.
    if let Some(d) = y.get("filament_diameter").and_then(Json::as_f64) {
        m.insert("diameter_um".into(), (d.trunc() as i64).into());
    }
    if let Some(v) = y.get("nominal_full_length").filter(|v| v.is_number()) {
        m.insert("length_mm".into(), v.clone());
    }
    Json::Object(m)
}

/// OpenPrintTag's UUIDs (specification `9794821`, `docs_src/nfc_data_format.md` §3.2.1): "UUIDv5 with
/// the `SHA1` hash, as specified in RFC 4122, section 4.3"; "UUIDs are hashed in the binary form";
/// "Strings are encoded as UTF-8"; "`+` represents binary concatenation".
pub mod opt_uuid {
    use sha1::{Digest as _, Sha1};

    pub type Uuid = [u8; 16];

    /// "| `brand_uuid` | `N + brand_name` | `5269dfb7-1559-440a-85be-aba5f3eff2d2` |"
    pub const BRAND: Uuid = parse("5269dfb7-1559-440a-85be-aba5f3eff2d2");
    /// "| `material_uuid` | `N + brand_uuid + material_name` | `616fc86d-7d99-4953-96c7-46d2836b9be9` |"
    pub const MATERIAL: Uuid = parse("616fc86d-7d99-4953-96c7-46d2836b9be9");
    /// "| `package_uuid` | `N + brand_uuid + gtin` | `6f7d485e-db8d-4979-904e-a231cd6602b2` |"
    pub const PACKAGE: Uuid = parse("6f7d485e-db8d-4979-904e-a231cd6602b2");
    /// "| `instance_uuid` | `N + nfc_tag_uid` | `31062f81-b5bd-4f86-a5f8-46367e841508` |"
    pub const INSTANCE: Uuid = parse("31062f81-b5bd-4f86-a5f8-46367e841508");

    /// RFC 4122 §4.3: SHA-1 of namespace and name, the first 16 bytes, version 5, variant RFC 4122.
    pub fn v5(namespace: &Uuid, parts: &[&[u8]]) -> Uuid {
        let mut h = Sha1::new();
        h.update(namespace);
        for p in parts {
            h.update(p);
        }
        let mut u: Uuid = h.finalize()[..16].try_into().expect("20 bytes");
        u[6] = (u[6] & 0x0f) | 0x50;
        u[8] = (u[8] & 0x3f) | 0x80;
        u
    }

    pub fn brand(name: &str) -> Uuid {
        v5(&BRAND, &[name.as_bytes()])
    }

    pub fn material(brand: &Uuid, name: &str) -> Uuid {
        v5(&MATERIAL, &[brand, name.as_bytes()])
    }

    pub fn package(brand: &Uuid, gtin: &str) -> Uuid {
        v5(&PACKAGE, &[brand, gtin.as_bytes()])
    }

    /// "For NFCV, the UID MUST be a 8 bytes long bytestream with `0xE0` as the **first** byte".
    pub fn instance(nfc_tag_uid: &[u8]) -> Uuid {
        v5(&INSTANCE, &[nfc_tag_uid])
    }

    /// `5269dfb7-…` as bytes; only for the constants above (panics at compile time otherwise).
    pub const fn parse(s: &str) -> Uuid {
        let b = s.as_bytes();
        let mut out = [0u8; 16];
        let (mut i, mut o) = (0, 0);
        while i < b.len() {
            if b[i] == b'-' {
                i += 1;
                continue;
            }
            out[o] = hex(b[i]) << 4 | hex(b[i + 1]);
            o += 1;
            i += 2;
        }
        assert!(o == 16);
        out
    }

    const fn hex(c: u8) -> u8 {
        match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            _ => panic!("not a lower-case hex digit"),
        }
    }

    /// A uuid as the YAML spells it (`8-4-4-4-12` hex, either case); `None` otherwise.
    pub fn read(s: &str) -> Option<Uuid> {
        let hex: String = s.chars().filter(|c| *c != '-').collect();
        if hex.len() != 32 || s.len() != 36 {
            return None;
        }
        let mut out = [0u8; 16];
        for (i, b) in out.iter_mut().enumerate() {
            *b = u8::from_str_radix(hex.get(2 * i..2 * i + 2)?, 16).ok()?;
        }
        Some(out)
    }

    /// The usual spelling, lower case with dashes.
    pub fn format(u: &Uuid) -> String {
        let h: String = u.iter().map(|b| format!("{b:02x}")).collect();
        format!(
            "{}-{}-{}-{}-{}",
            &h[..8],
            &h[8..12],
            &h[12..16],
            &h[16..20],
            &h[20..]
        )
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// The specification's own example (§3.2.1), run with Python 3.14's `uuid.uuid5` as written
        /// there; its brand UUID is also stated in §3.2.0.3: "`brand_uuid =
        /// ae5ff34e-298e-50c9-8f77-92a97fb30b09` (not present, can be automatically derived)".
        #[test]
        fn the_specifications_example() {
            let brand = brand("Prusament");
            assert_eq!(format(&brand), "ae5ff34e-298e-50c9-8f77-92a97fb30b09");
            assert_eq!(
                format(&material(&brand, "PLA Prusa Galaxy Black")),
                "1aaca54a-431f-5601-adf5-85dd018f487f"
            );
            assert_eq!(
                format(&package(&brand, "1234")),
                "7ed3ce83-764d-56de-bdcd-dc5226a0efd1"
            );
            assert_eq!(
                format(&instance(b"\xE0\x04\x01\x08\x66\x2F\x6F\xBC")),
                "bf63e92d-9ca5-53d7-9fab-ffdd0240c585"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each refused body of cases 129-134 gets Connect Local's observed detail (behaviour §3).
    #[test]
    fn custom_fields_refuses_as_connect_local() {
        let long = "x".repeat(201);
        for (body, detail) in [
            (
                json!({"class": "FFF"}),
                "custom material needs a name and class FFF or SLA: invalid",
            ),
            (
                json!({"name": "x", "class": "fff"}),
                "custom material needs a name and class FFF or SLA: invalid",
            ),
            (
                json!({"name": "x", "class": "FFF", "color_rgba": "red"}),
                "colour \"red\" is not #rrggbb or #rrggbbaa: invalid",
            ),
            (
                json!({"name": "x", "class": "FFF", "tags": ["Bad"]}),
                "label \"Bad\" is not a lower_snake identifier: invalid",
            ),
            (
                json!({"name": long, "class": "FFF"}),
                "a text of a custom material is at most 200 bytes of plain text: invalid",
            ),
            (
                json!({"name": "x", "class": "FFF", "secondary_colors": vec!["#000000"; 6]}),
                "a custom material lists at most 5 colours and 64 labels: invalid",
            ),
            (
                json!({"name": "x", "class": "FFF", "tags": [""]}),
                "label \"\" is not a lower_snake identifier: invalid",
            ),
            (
                json!({"name": "x", "class": "FFF", "secondary_colors": ["red"]}),
                "secondary colour \"red\" is not #rrggbb or #rrggbbaa: invalid",
            ),
            (
                json!({"name": "a\u{1}b", "class": "FFF"}),
                "a text of a custom material is at most 200 bytes of plain text: invalid",
            ),
            (
                json!({"name": 5}),
                "the body is not what this route reads: name is not a string",
            ),
            (
                json!({"name": "x", "class": "FFF", "bogus": 1}),
                "the body is not what this route reads: json: unknown field \"bogus\"",
            ),
            (
                json!({"name": "x", "class": "FFF", "diameter_um": 1750.5}),
                "the body is not what this route reads: json: cannot unmarshal number 1750.5 into Go struct field MaterialFields.diameter_um of type int",
            ),
            (
                json!({"class": "FFF", "color_rgba": "red"}),
                "custom material needs a name and class FFF or SLA: invalid",
            ),
        ] {
            assert_eq!(
                custom_fields(body.to_string().as_bytes()).unwrap_err(),
                detail
            );
        }
        // Case 230: 1.0 is answered 1; cases 208, 211: kept as sent.
        let one = custom_fields(br#"{"name":" a\tb ","class":"FFF","density":1.0}"#).unwrap();
        assert_eq!(
            (one["name"].as_str(), one["density"].to_string()),
            (Some(" a\tb "), "1".into())
        );
        // Cases 194, 196, 203, 206: the first value, empty as absent, limit first, broken escape dropped.
        let q = query_pairs(&Some("order=bogus&q=%zz&brand=&limit=1&limit=3".into()));
        assert_eq!(
            q,
            [
                ("limit".into(), "1".into()),
                ("order".into(), "bogus".into())
            ]
        );
        let ok = custom_fields(br#"{"name":"x","class":"SLA","density":1.2}"#).unwrap();
        assert_eq!(
            (ok["class"].as_str(), ok["density"].as_f64()),
            (Some("SLA"), Some(1.2))
        );
    }

    /// A ZIP of exactly these files, as the black-box cases build theirs (bb.py `zip_of`).
    fn zip_of(files: &[(&str, &str)]) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        let mut zip = zip::ZipWriter::new(&mut out);
        for (path, text) in files {
            zip.start_file(*path, zip::write::SimpleFileOptions::default())
                .unwrap();
            std::io::Write::write_all(&mut zip, text.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        out.into_inner()
    }

    /// The black-box cases' own catalogues (scripts/materials-blackbox/cases), read here as there.
    fn case(name: &str) -> Catalogue {
        let path = format!(
            "{}/../../scripts/materials-blackbox/cases/{name}",
            env!("CARGO_MANIFEST_DIR")
        );
        let case: Json = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let files: Vec<(&str, &str)> = case["catalogue_files"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str().unwrap()))
            .collect();
        read_zip(&zip_of(&files)).unwrap()
    }

    fn counts(c: &Catalogue) -> [usize; 5] {
        [
            c.brands.len(),
            c.materials.len(),
            c.packages.len(),
            c.containers.len(),
            c.skipped,
        ]
    }

    /// Case 105/106: `brands 1, materials 1, containers 1, packages 2, skipped 6`; the uuids of 107, 110.
    #[test]
    fn the_tiny_catalogue_of_case_105() {
        let c = case("105-q8-tiny-download.json");
        assert_eq!(counts(&c), [1, 1, 2, 1, 6]);
        assert_eq!(c.brands[0]["uuid"], "ae5ff34e-298e-50c9-8f77-92a97fb30b09");
        assert_eq!(
            c.materials[0]["uuid"],
            "1aaca54a-431f-5601-adf5-85dd018f487f"
        );
        assert_eq!(
            c.packages[0]["uuid"],
            "7ed3ce83-764d-56de-bdcd-dc5226a0efd1"
        );
        assert_eq!(c.packages[0]["gtin"], "1234");
        assert_eq!(c.data_hash, "bb-q8");
        assert_eq!(c.last_modified, "2026-12-02T00:00:00Z");
    }

    /// Cases 111–114: the first in ZIP order stays, `skipped 9`.
    #[test]
    fn a_shared_uuid_keeps_the_first_in_zip_order() {
        let c = case("111-dup-download.json");
        assert_eq!(counts(&c), [1, 1, 1, 1, 9]);
        assert_eq!(c.materials[0]["name"], "Dup c");
        assert_eq!(c.packages[0]["slug"], "bb-pdup-c");
        assert_eq!(c.containers[0]["name"], "Cdup c");
    }

    /// Cases 123–127: counts, colours, the diameter cut, a missing brand kept.
    #[test]
    fn the_edges_of_case_123() {
        let c = case("123-edges-download.json");
        assert_eq!(counts(&c), [1, 3, 2, 0, 0]);
        let by = |slug: &str| {
            c.materials
                .iter()
                .find(|m| m["slug"] == slug)
                .unwrap()
                .clone()
        };
        assert_eq!(by("bb-colour")["color_rgba"], "#ABCDEF");
        assert_eq!(by("bb-badcolour")["color_rgba"], "");
        assert_eq!(by("bb-brandless")["brand_slug"], "not-there");
        let dia = c.packages.iter().find(|p| p["slug"] == "bb-dia").unwrap();
        assert_eq!(dia["diameter_um"], 2);
        assert_eq!(dia["net_weight_g"], 750.5);
    }

    /// Cases 116–122: no manifest, no ZIP, a file over 1 MiB: the import fails.
    #[test]
    fn what_fails_the_import() {
        assert!(read_zip(b"not a zip").is_err());
        assert!(read_zip(&zip_of(&[("t/data/brands/x.yaml", "slug: x\n")])).is_err());
        let big = "#".repeat(1 << 20 | 1);
        assert!(
            read_zip(&zip_of(&[
                ("t/data/manifest.yaml", "data_hash: x\n"),
                ("t/data/brands/b.yaml", &big)
            ]))
            .is_err()
        );
    }

    /// Case 002 on the pinned database: `brands 144, materials 16 713, packages 18 946, containers
    /// 116, skipped 464`. `MC_CATALOGUE_ZIP=/tmp/opt-a28c37c.zip cargo test -- --ignored` (README).
    #[test]
    #[ignore]
    fn the_pinned_database_of_case_002() {
        let zip = std::fs::read(std::env::var("MC_CATALOGUE_ZIP").unwrap()).unwrap();
        let c = read_zip(&zip).unwrap();
        assert_eq!(counts(&c), [144, 16_713, 18_946, 116, 464]);
        assert_eq!(
            c.data_hash,
            "a78f16a5e0c350df88eb885709184613af41381b723ab124b4bff4be00425bd4"
        );
    }

    /// Case 100: Prusament ASA Jet Black from the pinned database, field by field (§1.3).
    #[test]
    fn the_fields_of_case_100() {
        let db = format!(
            "{}/../../reference/openprinttag-database/data",
            env!("CARGO_MANIFEST_DIR")
        );
        let Ok(material) = std::fs::read_to_string(format!(
            "{db}/materials/prusament/prusament-asa-jet-black.yaml"
        )) else {
            return; // reference/ is not in every checkout
        };
        let read = |p: &str| std::fs::read_to_string(format!("{db}/{p}")).unwrap();
        let c = read_zip(&zip_of(&[
            ("t/data/manifest.yaml", "data_hash: x\n"),
            (
                "t/data/brands/prusament.yaml",
                &read("brands/prusament.yaml"),
            ),
            ("t/data/materials/prusament/a.yaml", &material),
            (
                "t/data/material-packages/prusament/a.yaml",
                &read("material-packages/prusament/prusament-asa-jet-black-800-spool.yaml"),
            ),
            (
                "t/data/material-containers/a.yaml",
                &read("material-containers/prusament-spool-1kg.yaml"),
            ),
        ]))
        .unwrap();
        let out: Json = serde_json::from_str(include_str!(
            "../../../scripts/materials-blackbox/expect/100-material.json"
        ))
        .unwrap();
        assert_eq!(c.materials[0], out["material"]);
        let mut p = c.packages[0].clone();
        let expect = &out["packages"][0];
        // container_name and empty_weight_g come from the container at read time (step 2).
        p["container_name"] = expect["container_name"].clone();
        p["empty_weight_g"] = expect["empty_weight_g"].clone();
        assert_eq!(p, *expect);
    }
}
