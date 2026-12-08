//! Spoolman's API over Materials (#126, `docs/design/spoolman-api.md`): the hub answers as a
//! Spoolman server at `/spoolman/api/v1/…` (behind `/t/<API token>/` for a client that sends no
//! header), so Spoolman's clients work against it while the data stays in Materials.
//!
//! The one reference: Spoolman (github.com/Donkie/Spoolman, MIT) at `aaeccd5`, `version = "0.27.1"`.
//! Paths below are relative to its `spoolman/`. Ported from it:
//! - How OpenPrintTag data becomes a vendor, a filament and a spool: `tags/decode.py:226-257`,
//!   `:303-323` and `database/tag.py:294-361`, `:399-476` (density table, 1.75 mm, range checks, only
//!   `FFF`, the filament matched as one product). Every spool goes through it, tagged or not.
//! - The models and their JSON, null fields left out: `api/v1/models.py` (`Vendor`, `Filament`,
//!   `Spool.from_db`), `response_model_exclude_none=True`.
//! - The list filters, sort, limit and offset: `database/utils.py`, `database/spool.py:151-400`,
//!   `database/filament.py`, `database/vendor.py`; `x-total-count`.
//! - `PUT /spool/{id}/use`: `api/v1/spool.py:948-981`, `database/spool.py:1121-1213`, `math.py`.
//! - The websockets and their events: `ws.py`, `api/v1/router.py:92-107`, `database/spool.py:1323-1333`.
//!
//! Ours (storage only): vendors and filaments are computed from Materials on each request; only
//! their integer ids are kept (`spoolman_vendor`, `spoolman_filament`) with the key Spoolman matches
//! on. A spool's initial weight is our full minus empty weight, else its full weight; its used
//! weight is `material_spool.used_weight_g`. Events are found by comparing the projection after each
//! committed transaction in the space with what a socket last sent.
//!
//! Not covered (not served): writes to vendors, filaments and spools, `measure`, `/info`, `/backup`,
//! `/metrics`, `/spool/group`, `/spool/field`, `/field`, `/setting` (its sockets are served, silent),
//! the derived lists, `/search`, `/export`, `/external`, tags and scans; the date, tag, colour and
//! extra-field filters; FastAPI's 422 bodies.

use crate::Store;
use crate::access::Access;
use axum::{
    Router,
    extract::ws::{Message, WebSocket, WebSocketUpgrade},
    extract::{Path, RawQuery, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, put},
};
use serde_json::{Map, Value as Json, json};
use std::cmp::Ordering;
use std::collections::HashMap;

const BASE: &str = "/spoolman/api/v1";

/// A websocket on the path, or a plain request.
type Upgrade = Result<WebSocketUpgrade, axum::extract::ws::rejection::WebSocketUpgradeRejection>;

pub fn routes() -> Router<Store> {
    Router::new()
        .route(&format!("{BASE}/"), get(root))
        .route(&format!("{BASE}/health"), get(health))
        .route(&format!("{BASE}/vendor"), get(vendors))
        .route(&format!("{BASE}/vendor/{{id}}"), get(vendor))
        .route(&format!("{BASE}/filament"), get(filaments))
        .route(&format!("{BASE}/filament/{{id}}"), get(filament))
        .route(&format!("{BASE}/spool"), get(spools))
        .route(&format!("{BASE}/spool/{{id}}"), get(spool))
        .route(&format!("{BASE}/spool/{{id}}/use"), put(use_spool))
        .route(&format!("{BASE}/setting"), get(settings_socket))
        .route(&format!("{BASE}/setting/{{key}}"), get(setting_socket))
}

// --- storage: Connect Local's spool next to Spoolman's used weight ---

/// Our spool's initial weight as Spoolman's: full minus empty, else full (a tag's netto), else its
/// package's net weight (Spoolman's `filament.weight`, `database/spool.py:89-91`).
const INITIAL_SQL: &str = "COALESCE(s.full_weight_g - s.empty_weight_g, s.full_weight_g,
    (SELECT (p.body->>'net_weight_g')::double precision FROM catalogue_package p
      WHERE p.uuid = s.package_uuid LIMIT 1))";

/// After Connect Local set a spool's remaining weight: `used = max(initial − remaining, 0)`, as
/// Spoolman's create and update do (`database/spool.py:93-100`, `:1083-1086`); unchanged without an
/// initial weight.
pub(super) async fn used_from_remaining(
    c: &mut sqlx::PgConnection,
    ids: &[i64],
) -> sqlx::Result<()> {
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "UPDATE material_spool s SET used_weight_g = GREATEST({INITIAL_SQL} - s.remaining_weight_g, 0)
          WHERE s.id = ANY($1) AND {INITIAL_SQL} IS NOT NULL"
    )))
    .bind(ids)
    .execute(c)
    .await
    .map(drop)
}

// --- the projection: Spoolman's OpenPrintTag path over our spools ---

/// `database/tag.py:294-310`: the ranges a decoded value must be in; `:325-326`: the tolerances of a
/// filament's match.
const DIAMETER_MM: (f64, f64) = (0.5, 5.0);
const DENSITY_G_CM3: (f64, f64) = (0.3, 10.0);
const WEIGHT_G: (f64, f64) = (1.0, 50000.0);
const DIAMETER_TOLERANCE_MM: f64 = 0.01;
const WEIGHT_TOLERANCE_G: f64 = 1.0;

/// `tags/openprinttag.py:28-73`: the material types Spoolman knows; another one is left unset.
const MATERIAL_TYPES: &[&str] = &[
    "PLA", "PETG", "TPU", "ABS", "ASA", "PC", "PCTG", "PP", "PA6", "PA11", "PA12", "PA66", "CPE",
    "TPE", "HIPS", "PHA", "PET", "PEI", "PBT", "PVB", "PVA", "PEKK", "PEEK", "BVOH", "TPC", "PPS",
    "PPSU", "PVC", "PEBA", "PVDF", "PPA", "PCL", "PES", "PMMA", "POM", "PPE", "PS", "PSU", "TPI",
    "SBS", "OBC", "EVA", "PA612",
];

/// `tags/decode.py:226-245`, `APPROXIMATE_DENSITY_BY_MATERIAL` and `_FALLBACK_DENSITY`.
fn density_or_fallback(material: Option<&str>) -> f64 {
    const TABLE: &[(&str, f64)] = &[
        ("PLA", 1.24),
        ("PETG", 1.27),
        ("ABS", 1.04),
        ("ASA", 1.07),
        ("TPU", 1.21),
        ("PA6", 1.14),
        ("PA11", 1.03),
        ("PA12", 1.01),
        ("PA66", 1.15),
        ("PC", 1.20),
        ("PCTG", 1.23),
        ("HIPS", 1.04),
        ("PVA", 1.23),
    ];
    material
        .and_then(|m| {
            let m = m.to_uppercase();
            TABLE.iter().find(|(k, _)| *k == m).map(|(_, d)| *d)
        })
        .unwrap_or(1.24)
}

/// What Spoolman's decoder would read from our spool (`tags/decode.py:303-323`, `DecodedTag`).
#[derive(Debug, Default, Clone, PartialEq)]
struct Decoded {
    material_class: Option<String>,
    material: Option<String>,
    name: Option<String>,
    vendor_name: Option<String>,
    article_number: Option<String>,
    color_hex: Option<String>,
    diameter: Option<f64>,
    density: Option<f64>,
    weight: Option<f64>,
    initial_weight: Option<f64>,
    spool_weight: Option<f64>,
    extruder_temp: Option<i64>,
    bed_temp: Option<i64>,
}

/// One of our spools with what the decoder reads.
struct Source {
    id: i64,
    created_at: String,
    used_weight: f64,
    location: String,
    notes: String,
    archived: bool,
    first_used: Option<String>,
    last_used: Option<String>,
    decoded: Decoded,
}

/// The filament Spoolman would create (`database/tag.py:401-402`, `:450-463`), or why not.
#[derive(Debug, Clone, PartialEq)]
struct Product {
    density: f64,
    diameter: f64,
}

/// `database/tag.py:399-441`: the fallbacks, then the checks that refuse the tag (nothing created).
fn product(d: &Decoded) -> Option<Product> {
    // `api/v1/tag.py:183`: only FFF creates.
    if d.material_class.as_deref() != Some("FFF") {
        return None;
    }
    let density = d
        .density
        .unwrap_or_else(|| density_or_fallback(d.material.as_deref()));
    let diameter = d.diameter.unwrap_or(1.75);
    let finite = [
        Some(density),
        Some(diameter),
        d.weight,
        d.initial_weight,
        d.spool_weight,
    ];
    if finite.iter().flatten().any(|v| !v.is_finite()) {
        return None;
    }
    let within =
        |v: Option<f64>, (low, high): (f64, f64)| v.is_none_or(|v| (low..=high).contains(&v));
    if !within(Some(diameter), DIAMETER_MM)
        || !within(Some(density), DENSITY_G_CM3)
        || !within(d.weight, WEIGHT_G)
        || !within(d.initial_weight, WEIGHT_G)
        || !within(d.spool_weight, WEIGHT_G)
    {
        return None;
    }
    // The parameter models' limits (`VendorParameters`, `FilamentParameters`, `SpoolParameters`).
    let short = |s: &Option<String>| s.as_ref().is_none_or(|s| s.chars().count() <= 64);
    if !short(&d.vendor_name) || !short(&d.name) || !short(&d.material) || !short(&d.article_number)
    {
        return None;
    }
    if d.extruder_temp.is_some_and(|t| t < 0) || d.bed_temp.is_some_and(|t| t < 0) {
        return None;
    }
    Some(Product { density, diameter })
}

fn text_of(body: &Json, key: &str) -> Option<String> {
    body.get(key)
        .and_then(Json::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// Our material, package, container and spool as the decoder's fields.
#[allow(clippy::too_many_arguments)]
fn decode(
    material: &Json,
    brand_name: &str,
    package: &Json,
    package_diameter: Option<f64>,
    container_empty: Option<f64>,
    spool_diameter: Option<f64>,
    full: Option<f64>,
    empty: Option<f64>,
) -> Decoded {
    let number = |v: &Json, k: &str| v.get(k).and_then(Json::as_f64);
    let int = |k: &str| {
        material.get(k).and_then(|v| {
            v.as_i64()
                .or_else(|| v.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64))
        })
    };
    // `decode.py:303-306`: `max or min` (a 0 counts as absent, as Python's `or`).
    let either = |max: Option<i64>, min: Option<i64>| max.filter(|t| *t != 0).or(min);
    Decoded {
        material_class: text_of(material, "class"),
        material: text_of(material, "type").filter(|t| MATERIAL_TYPES.contains(&t.as_str())),
        name: text_of(material, "name"),
        vendor_name: Some(brand_name.to_owned()).filter(|s| !s.is_empty()),
        article_number: text_of(package, "gtin"),
        // `openprinttag.py:191-192`: the first three bytes, lowercase, alpha dropped.
        color_hex: text_of(material, "color_rgba").and_then(|c| {
            let hex = c.strip_prefix('#')?;
            (hex.len() >= 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
                .then(|| hex[..6].to_lowercase())
        }),
        diameter: spool_diameter.or(package_diameter),
        density: number(material, "density"),
        weight: number(package, "net_weight_g"),
        initial_weight: match (full, empty) {
            (Some(f), Some(e)) => Some(f - e),
            (Some(f), None) => Some(f),
            _ => None,
        },
        spool_weight: empty.or(container_empty),
        extruder_temp: either(int("max_print_temp"), int("min_print_temp")),
        bed_temp: either(int("max_bed_temp"), int("min_bed_temp")),
    }
}

const SOURCE_SQL: &str = "SELECT s.id, s.created_at, s.full_weight_g, s.empty_weight_g, s.used_weight_g,
       s.diameter_mm, s.notes, s.archived_at IS NOT NULL AS archived, s.first_used, s.last_used,
       COALESCE(l.name, '') AS location, m.body AS material,
       COALESCE(b.name, m.body->>'brand_name', '') AS brand_name,
       p.body AS package, p.filament_diameter, (k.body->>'empty_weight')::double precision AS container_empty
  FROM material_spool s
  LEFT JOIN material_location l ON l.id = s.location_id
  LEFT JOIN LATERAL ((SELECT body::jsonb AS body, false AS custom FROM catalogue_material WHERE uuid = s.material_uuid)
                     UNION ALL (SELECT body, true FROM material_custom WHERE uuid = s.material_uuid) LIMIT 1) m ON true
  LEFT JOIN LATERAL (SELECT name FROM catalogue_brand WHERE NOT m.custom AND slug = m.body->>'brand_slug' LIMIT 1) b ON true
  LEFT JOIN LATERAL (SELECT body::jsonb AS body, filament_diameter FROM catalogue_package WHERE uuid = s.package_uuid LIMIT 1) p ON true
  LEFT JOIN LATERAL (SELECT body FROM catalogue_container WHERE slug = p.body->>'container_slug' LIMIT 1) k ON true
 ORDER BY s.id";

async fn sources(c: &mut sqlx::PgConnection) -> sqlx::Result<Vec<Source>> {
    use sqlx::Row as _;
    let rows = sqlx::query(SOURCE_SQL).fetch_all(c).await?;
    Ok(rows
        .iter()
        .map(|r| {
            let material: Json = r.get::<Option<Json>, _>("material").unwrap_or_default();
            let package: Json = r.get::<Option<Json>, _>("package").unwrap_or_default();
            Source {
                id: r.get("id"),
                created_at: r.get("created_at"),
                used_weight: r.get("used_weight_g"),
                location: r.get("location"),
                notes: r.get("notes"),
                archived: r.get("archived"),
                first_used: r.get("first_used"),
                last_used: r.get("last_used"),
                decoded: decode(
                    &material,
                    &r.get::<String, _>("brand_name"),
                    &package,
                    r.get("filament_diameter"),
                    r.get("container_empty"),
                    r.get("diameter_mm"),
                    r.get("full_weight_g"),
                    r.get("empty_weight_g"),
                ),
            }
        })
        .collect())
}

/// Spoolman's three lists for one space, each in id order.
#[derive(Debug, Default, Clone, PartialEq)]
pub(super) struct Projection {
    vendors: Vec<(i64, Json)>,
    filaments: Vec<(i64, Json)>,
    spools: Vec<(i64, Json)>,
}

/// Spoolman's datetime: `datetime_to_str`, `isoformat()` with `Z` (`api/v1/models.py:19-23`).
fn spoolman_now(micros: bool) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let iso = crate::dates::iso(now.as_secs() as i64);
    let base = iso.trim_end_matches('Z');
    match now.subsec_micros() {
        // `datetime.utcnow()` for an event; `.replace(microsecond=0)` for a stored time.
        n if micros && n != 0 => format!("{base}.{n:06}Z"),
        _ => format!("{base}Z"),
    }
}

/// Our `created_at` (`…T…:…:….ffffffZ`) as a Spoolman `registered`, which has no microseconds.
fn registered_of(created_at: &str) -> String {
    let whole = created_at.split('.').next().unwrap_or(created_at);
    format!("{}Z", whole.trim_end_matches('Z'))
}

/// `length_from_weight` (`math.py:28-43`).
fn length_from_weight(weight: f64, diameter: f64, density: f64) -> f64 {
    let volume_cm3 = weight / density;
    let volume_mm3 = volume_cm3 * 1000.0;
    volume_mm3 / (std::f64::consts::PI * (diameter / 2.0).powi(2))
}

/// `weight_from_length` (`math.py:8-22`).
fn weight_from_length(length: f64, diameter: f64, density: f64) -> f64 {
    let volume_mm3 = length * std::f64::consts::PI * (diameter / 2.0).powi(2);
    let volume_cm3 = volume_mm3 / 1000.0;
    density * volume_cm3
}

/// A JSON object without its null fields (`exclude_none`).
fn object(pairs: Vec<(&str, Json)>) -> Json {
    Json::Object(
        pairs
            .into_iter()
            .filter(|(_, v)| !v.is_null())
            .map(|(k, v)| (k.to_owned(), v))
            .collect::<Map<_, _>>(),
    )
}

/// `_matches` (`database/tag.py:329-333`): `math.isclose(a, b, abs_tol=tolerance)`, whose
/// `rel_tol` is 1e-9.
fn matches(candidate: Option<f64>, target: Option<f64>, tolerance: f64) -> bool {
    match (candidate, target) {
        (Some(a), Some(b)) => {
            a == b || (a - b).abs() <= (1e-9 * a.abs().max(b.abs())).max(tolerance)
        }
        (a, b) => a.is_none() && b.is_none(),
    }
}

/// The space's spools through Spoolman's path, giving new vendors and filaments their ids. In the
/// transaction `c`; committed by the caller.
async fn project_in(c: &mut sqlx::PgConnection, space: i64) -> sqlx::Result<Projection> {
    use sqlx::Row as _;
    let sources = sources(&mut *c).await?;
    let mut vendor_ids: Vec<(i64, String, String)> =
        sqlx::query_as("SELECT id, name, registered FROM spoolman_vendor ORDER BY id")
            .fetch_all(&mut *c)
            .await?;
    struct FilamentRow {
        id: i64,
        vendor_id: Option<i64>,
        name: Option<String>,
        material: Option<String>,
        color_hex: Option<String>,
        diameter: f64,
        weight: Option<f64>,
        spool_id: Option<i64>,
        registered: String,
    }
    let mut filament_rows: Vec<FilamentRow> = sqlx::query(
        "SELECT id, vendor_id, name, material, color_hex, diameter, weight, spool_id, registered
           FROM spoolman_filament ORDER BY id",
    )
    .fetch_all(&mut *c)
    .await?
    .iter()
    .map(|r| FilamentRow {
        id: r.get("id"),
        vendor_id: r.get("vendor_id"),
        name: r.get("name"),
        material: r.get("material"),
        color_hex: r.get("color_hex"),
        diameter: r.get("diameter"),
        weight: r.get("weight"),
        spool_id: r.get("spool_id"),
        registered: r.get("registered"),
    })
    .collect();

    let mut out = Projection::default();
    let mut vendor_json: HashMap<i64, Json> = HashMap::new();
    let mut filament_json: HashMap<i64, Json> = HashMap::new();
    for s in &sources {
        let d = &s.decoded;
        let Some(p) = product(d) else { continue };
        // `database/tag.py:444-449`: the vendor by exact name, else a new one.
        let vendor_id = match &d.vendor_name {
            None => None,
            Some(name) => match vendor_ids.iter().find(|(_, n, _)| n == name) {
                Some((id, _, _)) => Some(*id),
                None => {
                    let registered = spoolman_now(false);
                    let id: i64 = sqlx::query_scalar(
                        "INSERT INTO spoolman_vendor (space_id, name, registered) VALUES ($1, $2, $3) RETURNING id",
                    )
                    .bind(space)
                    .bind(name)
                    .bind(&registered)
                    .fetch_one(&mut *c)
                    .await?;
                    vendor_ids.push((id, name.clone(), registered));
                    Some(id)
                }
            },
        };
        // `database/tag.py:336-361`: one product; without a name or a material nothing is reused.
        let product_key = d.name.is_some() && d.material.is_some();
        let found = filament_rows.iter().find(|f| {
            if product_key {
                f.spool_id.is_none()
                    && f.name == d.name
                    && f.material == d.material
                    && f.vendor_id == vendor_id
                    && f.color_hex == d.color_hex
                    && matches(Some(f.diameter), Some(p.diameter), DIAMETER_TOLERANCE_MM)
                    && matches(f.weight, d.weight, WEIGHT_TOLERANCE_G)
            } else {
                f.spool_id == Some(s.id)
            }
        });
        let (filament_id, filament_registered) = match found {
            Some(f) => (f.id, f.registered.clone()),
            None => {
                let registered = spoolman_now(false);
                let own = (!product_key).then_some(s.id);
                let id: i64 = sqlx::query_scalar(
                    "INSERT INTO spoolman_filament (space_id, vendor_id, name, material, color_hex, diameter,
                         weight, spool_id, registered)
                     VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) RETURNING id",
                )
                .bind(space)
                .bind(vendor_id)
                .bind(&d.name)
                .bind(&d.material)
                .bind(&d.color_hex)
                .bind(p.diameter)
                .bind(d.weight)
                .bind(own)
                .bind(&registered)
                .fetch_one(&mut *c)
                .await?;
                filament_rows.push(FilamentRow {
                    id,
                    vendor_id,
                    name: d.name.clone(),
                    material: d.material.clone(),
                    color_hex: d.color_hex.clone(),
                    diameter: p.diameter,
                    weight: d.weight,
                    spool_id: own,
                    registered: registered.clone(),
                });
                (id, registered)
            }
        };

        // `Vendor.from_db`.
        let vendor = vendor_id.map(|id| {
            vendor_json
                .entry(id)
                .or_insert_with(|| {
                    let (_, name, registered) = vendor_ids
                        .iter()
                        .find(|(v, _, _)| *v == id)
                        .cloned()
                        .unwrap_or_default();
                    object(vec![
                        ("id", id.into()),
                        ("registered", registered.into()),
                        ("name", name.into()),
                        ("extra", json!({})),
                    ])
                })
                .clone()
        });
        // `Filament.from_db`, its values from the first spool of the filament (ours: live).
        // `_sanitize_color_hex` answers the colour in upper case (`api/v1/models.py:28-40`).
        let filament = filament_json
            .entry(filament_id)
            .or_insert_with(|| {
                object(vec![
                    ("id", filament_id.into()),
                    ("registered", filament_registered.clone().into()),
                    ("name", d.name.clone().into()),
                    ("vendor", vendor.clone().unwrap_or(Json::Null)),
                    ("material", d.material.clone().into()),
                    ("density", p.density.into()),
                    ("diameter", p.diameter.into()),
                    ("weight", d.weight.into()),
                    ("spool_weight", d.spool_weight.into()),
                    ("article_number", d.article_number.clone().into()),
                    ("settings_extruder_temp", d.extruder_temp.into()),
                    ("settings_bed_temp", d.bed_temp.into()),
                    (
                        "color_hex",
                        d.color_hex.as_ref().map(|c| c.to_uppercase()).into(),
                    ),
                    ("extra", json!({})),
                    ("tags", json!([])),
                ])
            })
            .clone();

        // `database/spool.py:85-91` and `Spool.from_db` (`api/v1/models.py:433-481`).
        let weight = filament.get("weight").and_then(Json::as_f64);
        let initial = d.initial_weight.or(weight);
        let spool_weight = d
            .spool_weight
            .or_else(|| filament.get("spool_weight").and_then(Json::as_f64));
        let remaining = initial.map(|i| (i - s.used_weight).max(0.0));
        let length = |w: f64| length_from_weight(w, p.diameter, p.density);
        let spool = object(vec![
            ("id", s.id.into()),
            ("registered", registered_of(&s.created_at).into()),
            ("first_used", s.first_used.clone().into()),
            ("last_used", s.last_used.clone().into()),
            ("filament", filament),
            ("remaining_weight", remaining.into()),
            ("initial_weight", d.initial_weight.or(weight).into()),
            ("spool_weight", spool_weight.into()),
            ("used_weight", s.used_weight.into()),
            ("remaining_length", remaining.map(length).into()),
            ("used_length", length(s.used_weight).into()),
            (
                "location",
                Some(s.location.clone()).filter(|l| !l.is_empty()).into(),
            ),
            (
                "comment",
                Some(s.notes.clone()).filter(|n| !n.is_empty()).into(),
            ),
            ("archived", s.archived.into()),
            ("extra", json!({})),
            ("tags", json!([])),
        ]);
        out.spools.push((s.id, spool));
    }
    let mut vendors: Vec<_> = vendor_json.into_iter().collect();
    vendors.sort_by_key(|(id, _)| *id);
    let mut filaments: Vec<_> = filament_json.into_iter().collect();
    filaments.sort_by_key(|(id, _)| *id);
    out.vendors = vendors;
    out.filaments = filaments;
    Ok(out)
}

/// The space's projection, in a transaction of its own that tells no socket (it changes nothing a
/// socket shows: new ids only for what is new).
pub(super) async fn project(store: &Store, space: i64) -> sqlx::Result<Projection> {
    let mut w = store.work(space).await?;
    let p = project_in(w.c(), space).await?;
    w.tx.commit().await?;
    Ok(p)
}

// --- answers ---

fn message(status: StatusCode, text: &str) -> Response {
    (status, axum::Json(json!({ "message": text }))).into_response()
}

/// Starlette's query: every pair, the last of a name wins (`QueryParams`).
fn query(raw: &Option<String>) -> HashMap<String, String> {
    url::form_urlencoded::parse(raw.as_deref().unwrap_or_default().as_bytes())
        .into_owned()
        .collect()
}

/// `split_filter_terms` (`database/utils.py:140-164`).
fn split_filter_terms(value: &str) -> Vec<String> {
    let mut terms = Vec::new();
    let mut pos = 0;
    loop {
        if value[pos..].starts_with('"') {
            if let Some(end) = value[pos + 1..].find("\",").map(|e| e + pos + 1) {
                terms.push(value[pos..=end].to_owned());
                pos = end + 2;
                continue;
            }
            if pos + 1 < value.len() && value.ends_with('"') {
                terms.push(value[pos..].to_owned());
                return terms;
            }
        }
        match value[pos..].find(',') {
            None => {
                terms.push(value[pos..].to_owned());
                return terms;
            }
            Some(c) => {
                terms.push(value[pos..pos + c].to_owned());
                pos = pos + c + 1;
            }
        }
    }
}

/// `add_where_clause_str_opt` (`optional`) and `add_where_clause_str`.
fn str_filter(field: Option<&str>, value: &str, optional: bool) -> bool {
    split_filter_terms(value).iter().any(|term| {
        if term.is_empty() {
            field == Some("") || (optional && field.is_none())
        } else if term.len() >= 2 && term.starts_with('"') && term.ends_with('"') {
            field == Some(&term[1..term.len() - 1])
        } else {
            field.is_some_and(|f| f.to_lowercase().contains(&term.to_lowercase()))
        }
    })
}

/// A comma-separated list of ids (the routes' pattern `^-?\d+(,-?\d+)*$`).
fn ids(value: &str) -> Option<Vec<i64>> {
    value.split(',').map(|v| v.parse().ok()).collect()
}

/// `add_where_clause_int_opt`: `-1` matches none.
fn id_filter(field: Option<i64>, wanted: &[i64]) -> bool {
    wanted.iter().any(|w| {
        if *w == -1 {
            field.is_none()
        } else {
            field == Some(*w)
        }
    })
}

fn at<'a>(v: &'a Json, path: &str) -> Option<&'a Json> {
    path.split('.')
        .try_fold(v, |v, k| v.get(k))
        .filter(|v| !v.is_null())
}

fn text_at<'a>(v: &'a Json, path: &str) -> Option<&'a str> {
    at(v, path).and_then(Json::as_str)
}

#[derive(Clone, Copy, PartialEq)]
enum Entity {
    Vendor,
    Filament,
    Spool,
}

/// The columns of `database/models.py`.
fn columns(e: Entity) -> (&'static str, &'static [&'static str]) {
    match e {
        Entity::Vendor => (
            "Vendor",
            &[
                "id",
                "registered",
                "name",
                "empty_spool_weight",
                "comment",
                "external_id",
            ],
        ),
        Entity::Filament => (
            "Filament",
            &[
                "id",
                "registered",
                "name",
                "vendor_id",
                "material",
                "price",
                "density",
                "diameter",
                "weight",
                "spool_weight",
                "article_number",
                "comment",
                "settings_extruder_temp",
                "settings_bed_temp",
                "color_hex",
                "multi_color_hexes",
                "multi_color_direction",
                "external_id",
            ],
        ),
        Entity::Spool => (
            "Spool",
            &[
                "id",
                "registered",
                "first_used",
                "last_used",
                "price",
                "filament_id",
                "initial_weight",
                "spool_weight",
                "used_weight",
                "location",
                "lot_nr",
                "comment",
                "archived",
            ],
        ),
    }
}

/// `parse_nested_field` (`database/utils.py:114-137`): the JSON path of a sort field, or its error.
fn sort_path(e: Entity, field: &str) -> Result<String, String> {
    let fields: Vec<&str> = field.split('.').collect();
    if fields[0] == "filament" && e == Entity::Spool {
        if fields.len() == 1 {
            return Err("No field specified for filament".into());
        }
        return sort_path(Entity::Filament, &fields[1..].join("."))
            .map(|p| format!("filament.{p}"));
    }
    if fields[0] == "vendor" && e == Entity::Filament {
        if fields.len() == 1 {
            return Err("No field specified for vendor".into());
        }
        return sort_path(Entity::Vendor, &fields[1..].join(".")).map(|p| format!("vendor.{p}"));
    }
    let (name, cols) = columns(e);
    if !cols.contains(&fields[0]) {
        return Err(format!(
            "Invalid field name '{field}', '{}' is not a valid field on '{name}'.",
            fields[0]
        ));
    }
    if fields.len() > 1 {
        return Err(format!(
            "Field '{}' does not have any nested fields",
            fields[0]
        ));
    }
    // Columns answered under another name.
    Ok(match fields[0] {
        "vendor_id" => "vendor.id".into(),
        "filament_id" => "filament.id".into(),
        f => f.into(),
    })
}

/// `parse_sort` (`database/utils.py:73-111`).
fn parse_sort(sort: Option<&String>) -> Result<Vec<(String, bool)>, String> {
    let mut out: Vec<(String, bool)> = Vec::new();
    for item in sort.map(|s| s.split(',')).into_iter().flatten() {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        let Some((field, direction)) = item.split_once(':') else {
            return Err(format!(
                "Invalid sort '{item}', expected the form 'field:asc' or 'field:desc'."
            ));
        };
        if field.is_empty() {
            return Err(format!("Invalid sort '{item}', no field name was given."));
        }
        let asc = match direction.trim().to_uppercase().as_str() {
            "ASC" => true,
            "DESC" => false,
            _ => {
                return Err(format!(
                    "Invalid sort direction '{direction}' for field '{field}', expected 'asc' or 'desc'."
                ));
            }
        };
        // A dict: a field sorted twice keeps its first place and its last direction.
        match out.iter_mut().find(|(f, _)| f == field) {
            Some(seen) => seen.1 = asc,
            None => out.push((field.to_owned(), asc)),
        }
    }
    Ok(out)
}

/// One value to sort on; `None` sorts last either way (`order_by_clauses`).
fn compare(a: Option<&Json>, b: Option<&Json>, asc: bool) -> Ordering {
    match (a, b) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(a), Some(b)) => {
            let o = match (a, b) {
                (Json::Number(x), Json::Number(y)) => x
                    .as_f64()
                    .partial_cmp(&y.as_f64())
                    .unwrap_or(Ordering::Equal),
                (Json::String(x), Json::String(y)) => x.as_bytes().cmp(y.as_bytes()),
                (Json::Bool(x), Json::Bool(y)) => x.cmp(y),
                _ => Ordering::Equal,
            };
            if asc { o } else { o.reverse() }
        }
    }
}

/// The values a spool sort field sorts on (`database/spool.py:221-249`).
fn spool_sort_values(s: &Json, field: &str) -> Result<Vec<Option<Json>>, String> {
    let n = |p: &str| at(s, p).and_then(Json::as_f64);
    Ok(match field {
        "remaining_weight" => vec![
            n("initial_weight")
                .or(n("filament.weight"))
                .map(|w| json!(w - n("used_weight").unwrap_or(0.0))),
        ],
        "remaining_length" => vec![at(s, "remaining_length").cloned()],
        "used_length" => vec![at(s, "used_length").cloned()],
        "filament.combined_name" => vec![
            at(s, "filament.vendor.name").cloned(),
            at(s, "filament.name").cloned(),
        ],
        "price" => vec![at(s, "price").or(at(s, "filament.price")).cloned()],
        f => vec![at(s, &sort_path(Entity::Spool, f)?).cloned()],
    })
}

/// The values one sort field sorts on, and whether ascending.
type SortKey = (Vec<Option<Json>>, bool);

/// Sorts, counts and pages a list as `find` does; `x-total-count` is the count before the page.
fn answer_list(e: Entity, mut items: Vec<Json>, q: &HashMap<String, String>) -> Response {
    let sort = match parse_sort(q.get("sort")) {
        Ok(s) => s,
        Err(m) => return message(StatusCode::BAD_REQUEST, &m),
    };
    let mut keyed: Vec<(Vec<SortKey>, Json)> = Vec::new();
    for item in items.drain(..) {
        let mut keys = Vec::new();
        for (field, asc) in &sort {
            // Extra fields: none here, so every value is null and the order stays.
            if field.starts_with("extra.") {
                continue;
            }
            let values = match e {
                Entity::Spool => spool_sort_values(&item, field),
                _ => sort_path(e, field).map(|p| vec![at(&item, &p).cloned()]),
            };
            match values {
                Ok(v) => keys.push((v, *asc)),
                Err(m) => return message(StatusCode::BAD_REQUEST, &m),
            }
        }
        keyed.push((keys, item));
    }
    keyed.sort_by(|(a, _), (b, _)| {
        a.iter()
            .zip(b)
            .flat_map(|((va, asc), (vb, _))| {
                va.iter()
                    .zip(vb)
                    .map(move |(x, y)| compare(x.as_ref(), y.as_ref(), *asc))
            })
            .find(|o| *o != Ordering::Equal)
            .unwrap_or(Ordering::Equal)
    });
    let all: Vec<Json> = keyed.into_iter().map(|(_, j)| j).collect();
    let total = all.len();
    // `limit` and `offset` only together (`database/spool.py:251-254`).
    let page: Vec<Json> = match q.get("limit").map(|l| l.parse::<i64>()) {
        None => all,
        Some(Err(_)) => return StatusCode::UNPROCESSABLE_ENTITY.into_response(),
        Some(Ok(limit)) => {
            let Ok(offset) = q.get("offset").map_or(Ok(0), |o| o.parse::<i64>()) else {
                return StatusCode::UNPROCESSABLE_ENTITY.into_response();
            };
            all.into_iter()
                .skip(offset.max(0) as usize)
                .take(limit.max(0) as usize)
                .collect()
        }
    };
    (
        [("x-total-count", total.to_string())],
        axum::Json(Json::Array(page)),
    )
        .into_response()
}

/// Pydantic's bool from a query (`true`/`false`, `1`/`0`, `yes`/`no`, `on`/`off`, `t`/`f`, `y`/`n`).
fn boolean(v: &str) -> Option<bool> {
    match v.to_lowercase().as_str() {
        "true" | "1" | "yes" | "on" | "t" | "y" => Some(true),
        "false" | "0" | "no" | "off" | "f" | "n" => Some(false),
        _ => None,
    }
}

async fn health() -> Response {
    axum::Json(json!({"status": "healthy"})).into_response()
}

/// `GET /vendor` (`api/v1/vendor.py:74-150`, `database/vendor.py:70-110`).
async fn vendors(
    access: Access,
    State(store): State<Store>,
    ws: Upgrade,
    RawQuery(raw): RawQuery,
) -> Response {
    if let Ok(ws) = ws {
        return listen(ws, store, access.space, vec!["vendor".into()]);
    }
    let q = query(&raw);
    let p = match project(&store, access.space).await {
        Ok(p) => p,
        Err(error) => return crate::failed(error),
    };
    let items = p
        .vendors
        .into_iter()
        .map(|(_, v)| v)
        .filter(|v| {
            q.get("name")
                .is_none_or(|f| str_filter(text_at(v, "name"), f, false))
                && q.get("external_id")
                    .is_none_or(|f| str_filter(text_at(v, "external_id"), f, true))
        })
        .collect();
    answer_list(Entity::Vendor, items, &q)
}

/// `GET /filament` (`api/v1/filament.py:210-407`, `database/filament.py:113-170`).
async fn filaments(
    access: Access,
    State(store): State<Store>,
    ws: Upgrade,
    RawQuery(raw): RawQuery,
) -> Response {
    if let Ok(ws) = ws {
        return listen(ws, store, access.space, vec!["filament".into()]);
    }
    let q = query(&raw);
    let vendor_ids = match q.get("vendor.id").or(q.get("vendor_id")).map(|v| ids(v)) {
        Some(None) => return StatusCode::UNPROCESSABLE_ENTITY.into_response(),
        Some(Some(v)) => Some(v),
        None => None,
    };
    let vendor_name = q.get("vendor.name").or(q.get("vendor_name"));
    let p = match project(&store, access.space).await {
        Ok(p) => p,
        Err(error) => return crate::failed(error),
    };
    let items = p
        .filaments
        .into_iter()
        .map(|(_, f)| f)
        .filter(|f| {
            let vendor_id = at(f, "vendor.id").and_then(Json::as_i64);
            vendor_ids.as_ref().is_none_or(|w| id_filter(vendor_id, w))
                && vendor_name.is_none_or(|v| str_filter(text_at(f, "vendor.name"), v, false))
                && q.get("name")
                    .is_none_or(|v| str_filter(text_at(f, "name"), v, true))
                && q.get("material")
                    .is_none_or(|v| str_filter(text_at(f, "material"), v, true))
                && q.get("article_number")
                    .is_none_or(|v| str_filter(text_at(f, "article_number"), v, true))
                && q.get("external_id")
                    .is_none_or(|v| str_filter(text_at(f, "external_id"), v, true))
        })
        .collect();
    answer_list(Entity::Filament, items, &q)
}

/// `GET /spool` (`api/v1/spool.py:183-424`, `database/spool.py:151-400`).
async fn spools(
    access: Access,
    State(store): State<Store>,
    ws: Upgrade,
    RawQuery(raw): RawQuery,
) -> Response {
    if let Ok(ws) = ws {
        return listen(ws, store, access.space, vec!["spool".into()]);
    }
    let q = query(&raw);
    let id_list = |new: &str, old: &str| match q.get(new).or(q.get(old)).map(|v| ids(v)) {
        Some(None) => Err(()),
        Some(Some(v)) => Ok(Some(v)),
        None => Ok(None),
    };
    let (Ok(filament_ids), Ok(vendor_ids)) = (
        id_list("filament.id", "filament_id"),
        id_list("filament.vendor.id", "vendor_id"),
    ) else {
        return StatusCode::UNPROCESSABLE_ENTITY.into_response();
    };
    let allow_archived = match q.get("allow_archived").map(|v| boolean(v)) {
        Some(None) => return StatusCode::UNPROCESSABLE_ENTITY.into_response(),
        Some(Some(b)) => b,
        None => false,
    };
    let text = |new: &str, old: &str| q.get(new).or(q.get(old)).cloned();
    let filament_name = text("filament.name", "filament_name");
    let filament_material = text("filament.material", "filament_material");
    let vendor_name = text("filament.vendor.name", "vendor_name");
    let p = match project(&store, access.space).await {
        Ok(p) => p,
        Err(error) => return crate::failed(error),
    };
    let items = p
        .spools
        .into_iter()
        .map(|(_, s)| s)
        .filter(|s| {
            let filament_id = at(s, "filament.id").and_then(Json::as_i64);
            let vendor_id = at(s, "filament.vendor.id").and_then(Json::as_i64);
            filament_ids
                .as_ref()
                .is_none_or(|w| filament_id.is_some_and(|f| w.contains(&f)))
                && vendor_ids.as_ref().is_none_or(|w| id_filter(vendor_id, w))
                && vendor_name
                    .as_ref()
                    .is_none_or(|v| str_filter(text_at(s, "filament.vendor.name"), v, false))
                && filament_name
                    .as_ref()
                    .is_none_or(|v| str_filter(text_at(s, "filament.name"), v, true))
                && filament_material
                    .as_ref()
                    .is_none_or(|v| str_filter(text_at(s, "filament.material"), v, true))
                && q.get("filament.multi_color_direction").is_none_or(|v| {
                    str_filter(text_at(s, "filament.multi_color_direction"), v, true)
                })
                && q.get("location")
                    .is_none_or(|v| str_filter(text_at(s, "location"), v, true))
                && q.get("lot_nr")
                    .is_none_or(|v| str_filter(text_at(s, "lot_nr"), v, true))
                && (allow_archived || at(s, "archived") != Some(&Json::Bool(true)))
        })
        .collect();
    answer_list(Entity::Spool, items, &q)
}

/// `GET /{resource}/{id}` and its websocket.
async fn one(
    access: Access,
    store: Store,
    ws: Option<WebSocketUpgrade>,
    resource: &'static str,
    id: String,
) -> Response {
    if let Some(ws) = ws {
        return listen(ws, store, access.space, vec![resource.into(), id]);
    }
    let Ok(id) = id.parse::<i64>() else {
        return StatusCode::UNPROCESSABLE_ENTITY.into_response();
    };
    let p = match project(&store, access.space).await {
        Ok(p) => p,
        Err(error) => return crate::failed(error),
    };
    let list = match resource {
        "vendor" => p.vendors,
        "filament" => p.filaments,
        _ => p.spools,
    };
    match list.into_iter().find(|(i, _)| *i == id) {
        Some((_, item)) => axum::Json(item).into_response(),
        // `database/vendor.py:64`, `filament.py:108`, `spool.py:147`.
        None => message(
            StatusCode::NOT_FOUND,
            &format!("No {resource} with ID {id} found."),
        ),
    }
}

async fn vendor(
    access: Access,
    State(store): State<Store>,
    ws: Upgrade,
    Path(id): Path<String>,
) -> Response {
    one(access, store, ws.ok(), "vendor", id).await
}

async fn filament(
    access: Access,
    State(store): State<Store>,
    ws: Upgrade,
    Path(id): Path<String>,
) -> Response {
    one(access, store, ws.ok(), "filament", id).await
}

async fn spool(
    access: Access,
    State(store): State<Store>,
    ws: Upgrade,
    Path(id): Path<String>,
) -> Response {
    one(access, store, ws.ok(), "spool", id).await
}

/// `PUT /spool/{id}/use` (`api/v1/spool.py:948-981`): Spoolman's `used_weight` grows by the weight
/// (at least 0, `database/spool.py:1121-1139`); ours: Connect Local's remaining weight drops by it,
/// at least 0 (design "Consumption: both weights").
async fn use_spool(
    access: Access,
    State(store): State<Store>,
    Path(id): Path<String>,
    body: axum::body::Bytes,
) -> Response {
    let Ok(id) = id.parse::<i64>() else {
        return StatusCode::UNPROCESSABLE_ENTITY.into_response();
    };
    let Ok(sent) = serde_json::from_slice::<Map<String, Json>>(&body) else {
        return StatusCode::UNPROCESSABLE_ENTITY.into_response();
    };
    let number = |k: &str| match sent.get(k) {
        None | Some(Json::Null) => Ok(None),
        Some(v) => v.as_f64().map(Some).ok_or(()),
    };
    let (Ok(use_weight), Ok(use_length)) = (number("use_weight"), number("use_length")) else {
        return StatusCode::UNPROCESSABLE_ENTITY.into_response();
    };
    if use_weight.is_some() && use_length.is_some() {
        return message(
            StatusCode::BAD_REQUEST,
            "Only specify either use_weight or use_length.",
        );
    }
    if use_weight.is_none() && use_length.is_none() {
        return message(
            StatusCode::BAD_REQUEST,
            "Either use_weight or use_length must be specified.",
        );
    }
    let space = access.space;
    let write = crate::stock::in_space!(&store, space, |w| async {
        let p = project_in(w.c(), space).await?;
        let Some((_, before)) = p.spools.iter().find(|(i, _)| *i == id) else {
            return Ok(Err(match use_length {
                Some(_) => "Filament not found for spool.".to_owned(),
                None => format!("No spool with ID {id} found."),
            }));
        };
        let weight = match (use_weight, use_length) {
            (Some(w), _) => w,
            (None, Some(l)) => weight_from_length(
                l,
                at(before, "filament.diameter")
                    .and_then(Json::as_f64)
                    .unwrap_or(1.75),
                at(before, "filament.density")
                    .and_then(Json::as_f64)
                    .unwrap_or(1.24),
            ),
            (None, None) => 0.0,
        };
        let now = spoolman_now(false);
        sqlx::query(
            "UPDATE material_spool SET
                used_weight_g = CASE WHEN used_weight_g + $2 >= 0 THEN used_weight_g + $2 ELSE 0 END,
                remaining_weight_g = GREATEST(remaining_weight_g - $2, 0),
                first_used = COALESCE(first_used, $3),
                last_used = $3
              WHERE id = $1",
        )
        .bind(id)
        .bind(weight)
        .bind(&now)
        .execute(w.c())
        .await?;
        let p = project_in(w.c(), space).await?;
        Ok::<_, sqlx::Error>(Ok(p
            .spools
            .into_iter()
            .find(|(i, _)| *i == id)
            .map(|(_, s)| s)
            .unwrap_or_default()))
    });
    match write.await {
        Ok(Ok(spool)) => axum::Json(spool).into_response(),
        Ok(Err(m)) => message(StatusCode::NOT_FOUND, &m),
        Err(error) => crate::failed(error),
    }
}

// --- websockets (`ws.py`): one socket per pool, events to every level along the path ---

/// `GET /` on the API: only its websocket, "Listen to any changes" (`api/v1/router.py:92-107`).
async fn root(access: Access, State(store): State<Store>, ws: Upgrade) -> Response {
    match ws {
        Ok(ws) => listen(ws, store, access.space, vec![]),
        Err(_) => (
            StatusCode::NOT_FOUND,
            axum::Json(json!({"detail": "Not Found"})),
        )
            .into_response(),
    }
}

/// `/setting` and `/setting/{key}`: their sockets (`api/v1/setting.py:59`, `:151`); settings are not
/// served, so nothing is ever sent but the health answer.
async fn settings_socket(access: Access, State(store): State<Store>, ws: Upgrade) -> Response {
    match ws {
        Ok(ws) => listen(ws, store, access.space, vec!["setting".into()]),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn setting_socket(
    access: Access,
    State(store): State<Store>,
    ws: Upgrade,
    Path(key): Path<String>,
) -> Response {
    match ws {
        Ok(ws) => listen(ws, store, access.space, vec!["setting".into(), key]),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

fn listen(ws: WebSocketUpgrade, store: Store, space: i64, pool: Vec<String>) -> Response {
    ws.on_upgrade(move |socket| session(socket, store, space, pool))
}

/// A resource's own fields, a nested one as its id: an event goes out for the resource that changed,
/// not for those that hold it (`database/filament.py:326`, `vendor.py:167`).
fn shallow(resource: &str, item: &Json) -> Json {
    let mut item = item.clone();
    let nested = match resource {
        "spool" => "filament",
        "filament" => "vendor",
        _ => return item,
    };
    if let Some(Json::Object(m)) = item.as_object_mut().and_then(|m| m.get_mut(nested)) {
        let id = m.get("id").cloned().unwrap_or_default();
        item[nested] = id;
    }
    item
}

type Seen = HashMap<(&'static str, i64), (Json, Json)>;

fn seen_of(p: &Projection) -> Seen {
    let mut out = Seen::new();
    for (resource, list) in [
        ("vendor", &p.vendors),
        ("filament", &p.filaments),
        ("spool", &p.spools),
    ] {
        for (id, item) in list {
            out.insert((resource, *id), (shallow(resource, item), item.clone()));
        }
    }
    out
}

/// The events between two projections, in Spoolman's envelope (`api/v1/models.py:897-921`).
fn events(before: &Seen, after: &Seen) -> Vec<(&'static str, i64, Json)> {
    let date = spoolman_now(true);
    let event = |kind: &str, resource: &str, payload: &Json| json!({"type": kind, "resource": resource, "date": date, "payload": payload});
    let mut out = Vec::new();
    for resource in ["vendor", "filament", "spool"] {
        let mut keys: Vec<i64> = before
            .keys()
            .chain(after.keys())
            .filter(|(r, _)| *r == resource)
            .map(|(_, id)| *id)
            .collect();
        keys.sort_unstable();
        keys.dedup();
        for id in keys {
            match (before.get(&(resource, id)), after.get(&(resource, id))) {
                (None, Some((_, full))) => out.push((resource, id, event("added", resource, full))),
                (Some((_, full)), None) => {
                    out.push((resource, id, event("deleted", resource, full)))
                }
                (Some((a, _)), Some((b, full))) if a != b => {
                    out.push((resource, id, event("updated", resource, full)))
                }
                _ => {}
            }
        }
    }
    out
}

/// Whether an event of `resource` `id` reaches a socket on `pool` (`SubscriptionTree.send`: every
/// level along the path `(resource, id)`).
fn reaches(pool: &[String], resource: &str, id: i64) -> bool {
    match pool {
        [] => true,
        [r] => r == resource,
        [r, i] => r == resource && *i == id.to_string(),
        _ => false,
    }
}

async fn session(mut socket: WebSocket, store: Store, space: i64, pool: Vec<String>) {
    let mut commits = store.subscribe_commits();
    let mut seen = match project(&store, space).await {
        Ok(p) => seen_of(&p),
        Err(_) => return,
    };
    loop {
        tokio::select! {
            incoming = socket.recv() => match incoming {
                // `if await websocket.receive_text(): send_json({"status": "healthy"})`.
                Some(Ok(Message::Text(text))) => {
                    if !text.is_empty()
                        && socket
                            .send(Message::Text(r#"{"status":"healthy"}"#.into()))
                            .await
                            .is_err()
                    {
                        return;
                    }
                }
                Some(Ok(_)) => {}
                _ => return,
            },
            changed = commits.recv() => {
                match changed {
                    Ok(s) if s != space && s != 0 => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
                    _ => {}
                }
                let Ok(p) = project(&store, space).await else { continue };
                let now = seen_of(&p);
                for (resource, id, event) in events(&seen, &now) {
                    if reaches(&pool, resource, id)
                        && socket.send(Message::Text(event.to_string().into())).await.is_err()
                    {
                        return;
                    }
                }
                seen = now;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The checker's cases (`scripts/spoolman-api-audit-check.py`): Spoolman's answers, ours the same.
    #[test]
    fn the_cases_as_spoolman_answers_them() {
        let file: Json =
            serde_json::from_str(include_str!("../../tests/spoolman-api-cases.json")).unwrap();
        let f = |v: &Json| v.as_f64();
        let mut checked = 0;
        for (name, rows) in file["cases"].as_object().unwrap() {
            for row in rows.as_array().unwrap() {
                let (given, written) = (&row[0], &row[1]);
                let ours = match name.as_str() {
                    "split_filter_terms" => json!(split_filter_terms(given.as_str().unwrap())),
                    "parse_sort" => match parse_sort(given.as_str().map(str::to_owned).as_ref()) {
                        Ok(v) => {
                            json!({"ok": v.iter().map(|(k, asc)| json!([k, if *asc { "ASC" } else { "DESC" }])).collect::<Vec<_>>()})
                        }
                        Err(m) => json!({ "err": m }),
                    },
                    "density_or_fallback" => json!(density_or_fallback(given.as_str())),
                    "weight_from_length" => json!(weight_from_length(
                        f(&given[0]).unwrap(),
                        f(&given[1]).unwrap(),
                        f(&given[2]).unwrap()
                    )),
                    "length_from_weight" => json!(length_from_weight(
                        f(&given[0]).unwrap(),
                        f(&given[1]).unwrap(),
                        f(&given[2]).unwrap()
                    )),
                    "matches" => json!(matches(f(&given[0]), f(&given[1]), f(&given[2]).unwrap())),
                    other => panic!("{other}"),
                };
                assert_eq!(&ours, written, "{name}({given})");
                checked += 1;
            }
        }
        assert!(checked > 40, "{checked}");
        assert_eq!(file["material_types"], json!(MATERIAL_TYPES));
        assert_eq!(
            file["ranges"],
            json!({"diameter": DIAMETER_MM, "density": DENSITY_G_CM3, "weight": WEIGHT_G})
        );
        assert_eq!(
            file["tolerances"],
            json!([DIAMETER_TOLERANCE_MM, WEIGHT_TOLERANCE_G])
        );
    }

    /// `split_filter_terms`' docstring: `"Top shelf, Rack 3",Garage` is two terms; `"a,b` splits.
    #[test]
    fn filter_terms_as_spoolman_splits_them() {
        assert_eq!(
            split_filter_terms("\"Top shelf, Rack 3\",Garage"),
            ["\"Top shelf, Rack 3\"", "Garage"]
        );
        assert_eq!(split_filter_terms("\"a,b"), ["\"a", "b"]);
        assert_eq!(split_filter_terms(""), [""]);
        assert_eq!(split_filter_terms("a,"), ["a", ""]);
    }

    #[test]
    fn string_filters_match_as_spoolman_does() {
        assert!(str_filter(Some("Prusament PLA"), "pla", true));
        assert!(!str_filter(Some("Prusament PLA"), "\"pla\"", true));
        assert!(str_filter(Some("PLA"), "\"PLA\"", true));
        assert!(str_filter(None, "", true));
        assert!(!str_filter(None, "", false));
        assert!(str_filter(Some(""), "", false));
    }

    #[test]
    fn sort_is_parsed_as_spoolman_parses_it() {
        assert_eq!(
            parse_sort(Some(&"name".to_owned())).unwrap_err(),
            "Invalid sort 'name', expected the form 'field:asc' or 'field:desc'."
        );
        assert_eq!(
            parse_sort(Some(&"name:sideways".to_owned())).unwrap_err(),
            "Invalid sort direction 'sideways' for field 'name', expected 'asc' or 'desc'."
        );
        assert_eq!(
            sort_path(Entity::Spool, "metadata").unwrap_err(),
            "Invalid field name 'metadata', 'metadata' is not a valid field on 'Spool'."
        );
        assert_eq!(
            sort_path(Entity::Spool, "filament.vendor.name").unwrap(),
            "filament.vendor.name"
        );
    }

    /// `tags/decode.py`: the table, else 1.24; the decoder's `max or min`.
    #[test]
    fn the_decoder_falls_back_as_spoolman_does() {
        assert_eq!(density_or_fallback(Some("petg")), 1.27);
        assert_eq!(density_or_fallback(Some("PP")), 1.24);
        assert_eq!(density_or_fallback(None), 1.24);
        let material = json!({"class": "FFF", "type": "PLA", "name": "PLA Galaxy Black",
            "color_rgba": "#3d3e3dff", "max_print_temp": 0, "min_print_temp": 205,
            "max_bed_temp": 60});
        let package = json!({"gtin": "8594173675032", "net_weight_g": 1000});
        let d = decode(
            &material,
            "Prusament",
            &package,
            Some(1.75),
            Some(193.0),
            None,
            None,
            None,
        );
        assert_eq!(d.color_hex.as_deref(), Some("3d3e3d"));
        assert_eq!(d.extruder_temp, Some(205));
        assert_eq!(d.bed_temp, Some(60));
        assert_eq!(d.article_number.as_deref(), Some("8594173675032"));
        assert_eq!(d.spool_weight, Some(193.0));
        let p = product(&d).unwrap();
        assert_eq!((p.density, p.diameter), (1.24, 1.75));
        // Not FFF, or a diameter outside 0.5–5: nothing.
        let sla = Decoded {
            material_class: Some("SLA".into()),
            ..d.clone()
        };
        assert!(product(&sla).is_none());
        let thick = Decoded {
            diameter: Some(6.0),
            ..d
        };
        assert!(product(&thick).is_none());
    }

    #[test]
    fn length_and_weight_are_spoolmans_formulas() {
        let w = weight_from_length(1000.0, 1.75, 1.24);
        assert!((w - 2.982_549).abs() < 1e-5);
        assert!((length_from_weight(w, 1.75, 1.24) - 1000.0).abs() < 1e-9);
    }

    #[test]
    fn events_go_to_every_level_along_the_path() {
        assert!(reaches(&[], "spool", 3));
        assert!(reaches(&["spool".into()], "spool", 3));
        assert!(reaches(&["spool".into(), "3".into()], "spool", 3));
        assert!(!reaches(&["spool".into(), "4".into()], "spool", 3));
        assert!(!reaches(&["vendor".into()], "spool", 3));
    }

    #[test]
    fn a_changed_vendor_is_one_vendor_event() {
        let vendor = |name: &str| json!({"id": 1, "name": name});
        let filament = |name: &str| json!({"id": 2, "vendor": vendor(name)});
        let before = Projection {
            vendors: vec![(1, vendor("A"))],
            filaments: vec![(2, filament("A"))],
            spools: vec![],
        };
        let after = Projection {
            vendors: vec![(1, vendor("B"))],
            filaments: vec![(2, filament("B"))],
            spools: vec![],
        };
        let e = events(&seen_of(&before), &seen_of(&after));
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].2["type"], "updated");
        assert_eq!(e[0].2["resource"], "vendor");
    }

    /// Through the routes, with an API token in the address as Moonraker sends it: a spool of a
    /// custom PLA without density or package is Spoolman's (density 1.24, 1.75 mm); `use_length`
    /// counts off both weights; Spoolman's refusals.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_spool_answers_as_spoolman(pool: sqlx::PgPool) {
        use axum::body::Body;
        use http_body_util::BodyExt as _;
        use tower::ServiceExt as _;
        let store = Store::for_test(&pool).await;
        let app = crate::app(store.clone());
        let owner = store.create_user("olga", "Olga", "x", false).await.unwrap();
        let (_, space) = store
            .create_organisation("Fablab", "Werkplaats", owner)
            .await
            .unwrap();
        let session = store.create_session(owner, None, "", "").await.unwrap();
        let cookie = format!("{}={session}", crate::auth::COOKIE);
        let send = |request: axum::http::Request<Body>| {
            let app = app.clone();
            async move {
                let response = app.oneshot(request).await.unwrap();
                let status = response.status();
                let total = response
                    .headers()
                    .get("x-total-count")
                    .map(|v| v.to_str().unwrap().to_owned());
                let body = response.into_body().collect().await.unwrap().to_bytes();
                let json = serde_json::from_slice::<Json>(&body).unwrap_or(Json::Null);
                (status, total, json)
            }
        };
        let (status, _, made) = send(
            axum::http::Request::post("/space/tokens")
                .header("cookie", &cookie)
                .header("content-type", "application/x-www-form-urlencoded")
                .header("x-requested-with", "fetch")
                .body(Body::from("name=Moonraker&role=member"))
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{made}");
        let token = made["token"].as_str().unwrap().to_owned();
        let mut w = store.work(space).await.unwrap();
        sqlx::query(
            "INSERT INTO material_custom (space_id, uuid, user_id, body) VALUES ($1, 'm1', $2, $3)",
        )
        .bind(space)
        .bind(owner)
        .bind(
            json!({"uuid": "m1", "class": "FFF", "type": "PLA", "name": "Galaxy Black",
            "brand_name": "Prusament", "color_rgba": "#3d3e3dff", "max_print_temp": 215}),
        )
        .execute(w.c())
        .await
        .unwrap();
        w.tx.commit().await.unwrap();
        let (status, _, _) = send(
            axum::http::Request::post("/api/v1/materials/spools")
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"material_uuid":"m1","quantity":1,"full_weight_g":1250,"empty_weight_g":250,"remaining_weight_g":1000,"notes":""}"#,
                ))
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        let get = |path: String| {
            axum::http::Request::get(format!("/t/{token}/spoolman/api/v1{path}"))
                .body(Body::empty())
                .unwrap()
        };
        let (status, total, list) = send(get("/spool".into())).await;
        assert_eq!(
            (status, total.as_deref()),
            (StatusCode::OK, Some("1")),
            "{list}"
        );
        let spool = &list[0];
        assert_eq!(spool["used_weight"], 0.0);
        assert_eq!(spool["remaining_weight"], 1000.0);
        assert_eq!(spool["initial_weight"], 1000.0);
        assert_eq!(spool["spool_weight"], 250.0);
        assert_eq!(spool["archived"], false);
        assert!(spool.get("location").is_none(), "null fields left out");
        let f = &spool["filament"];
        assert_eq!(
            (&f["name"], &f["material"], &f["density"], &f["diameter"]),
            (
                &json!("Galaxy Black"),
                &json!("PLA"),
                &json!(1.24),
                &json!(1.75)
            )
        );
        assert_eq!(f["color_hex"], "3D3E3D");
        assert_eq!(f["settings_extruder_temp"], 215);
        assert_eq!(f["vendor"]["name"], "Prusament");
        let id = spool["id"].as_i64().unwrap();

        let put = |body: &str| {
            axum::http::Request::put(format!("/t/{token}/spoolman/api/v1/spool/{id}/use"))
                .header("content-type", "application/json")
                .body(Body::from(body.to_owned()))
                .unwrap()
        };
        // The spool socket, as Moonraker listens: the health answer, then the change as an event.
        use futures_util::{SinkExt as _, StreamExt as _};
        use tokio_tungstenite::tungstenite::Message as Ws;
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
        let (mut socket, _) = tokio_tungstenite::connect_async(format!(
            "ws://{addr}/t/{token}/spoolman/api/v1/spool"
        ))
        .await
        .unwrap();
        async fn next(
            socket: &mut (
                     impl futures_util::Stream<Item = Result<Ws, tokio_tungstenite::tungstenite::Error>>
                     + Unpin
                 ),
        ) -> Json {
            loop {
                let m = tokio::time::timeout(std::time::Duration::from_secs(10), socket.next())
                    .await
                    .expect("in time")
                    .unwrap()
                    .unwrap();
                if let Ws::Text(t) = m {
                    return serde_json::from_str::<Json>(t.as_str()).unwrap();
                }
            }
        }
        socket.send(Ws::Text("hi".into())).await.unwrap();
        assert_eq!(next(&mut socket).await, json!({"status": "healthy"}));
        let (status, _, used) = send(put(r#"{"use_length": 1000}"#)).await;
        let event = next(&mut socket).await;
        assert_eq!(
            (&event["type"], &event["resource"]),
            (&json!("updated"), &json!("spool"))
        );
        assert_eq!(event["payload"], used);
        assert_eq!(status, StatusCode::OK, "{used}");
        let grams = weight_from_length(1000.0, 1.75, 1.24);
        assert!((used["used_weight"].as_f64().unwrap() - grams).abs() < 1e-9);
        assert!(used["last_used"].as_str().unwrap().ends_with('Z'));
        let mut w = store.work(space).await.unwrap();
        let remaining: f64 =
            sqlx::query_scalar("SELECT remaining_weight_g FROM material_spool WHERE id = $1")
                .bind(id)
                .fetch_one(w.c())
                .await
                .unwrap();
        w.tx.commit().await.unwrap();
        assert!(
            (remaining - (1000.0 - grams)).abs() < 1e-9,
            "Connect Local's weight too"
        );

        let (status, _, m) = send(put(r#"{"use_length": 1, "use_weight": 1}"#)).await;
        assert_eq!(
            (status, m),
            (
                StatusCode::BAD_REQUEST,
                json!({"message": "Only specify either use_weight or use_length."})
            )
        );
        let (status, _, m) = send(put("{}")).await;
        assert_eq!(
            (status, m),
            (
                StatusCode::BAD_REQUEST,
                json!({"message": "Either use_weight or use_length must be specified."})
            )
        );
        let (status, _, m) = send(get("/spool/999".into())).await;
        assert_eq!(
            (status, m),
            (
                StatusCode::NOT_FOUND,
                json!({"message": "No spool with ID 999 found."})
            )
        );
        let (status, _, m) = send(get("/spool?sort=name".into())).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{m}");
        let (_, total, list) = send(get("/spool?filament.material=PETG".into())).await;
        assert_eq!((total.as_deref(), list), (Some("0"), json!([])));
        let (_, _, vendors) = send(get("/vendor".into())).await;
        assert_eq!(vendors[0]["name"], "Prusament");
        let (status, _, health) = send(get("/health".into())).await;
        assert_eq!(
            (status, health),
            (StatusCode::OK, json!({"status": "healthy"}))
        );
    }
}
