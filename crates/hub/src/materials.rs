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
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::{Map, Value as Json, json};
use serde_norway::Value as Yaml;
use std::collections::{HashMap, HashSet};
use std::io::Read as _;
use std::sync::atomic::{AtomicBool, Ordering};

const MOUNT: &str = "/api/v1/materials";

pub fn routes() -> Router<Store> {
    Router::new()
        .route(&format!("{MOUNT}/catalogue"), get(state))
        .route(&format!("{MOUNT}/catalogue/download"), post(download))
        .route(&format!("{MOUNT}/catalogue/brands"), get(brands))
        .route(&format!("{MOUNT}/types"), get(types))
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

async fn types(access: Access, State(store): State<Store>) -> Response {
    // Behaviour §2.3, cases 002a and 115: distinct, byte order, the empty type left out. Custom
    // materials join them in step 2.
    let read = crate::stock::in_space!(&store, access.space, |w| async {
        sqlx::query_scalar::<_, String>(
            "SELECT json_build_object('types', COALESCE(json_agg(t ORDER BY t COLLATE \"C\"), '[]'))::text
               FROM (SELECT DISTINCT body->>'type' AS t FROM catalogue_material) d WHERE t <> ''",
        )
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
            "SELECT COALESCE(meta->>'data_hash' = $1, false) FROM catalogue_state",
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
                "INSERT INTO catalogue_package (uuid, material_slug, body)
              SELECT e->>'uuid', e->>'material_slug', e FROM json_array_elements($1::json) e",
                &c.packages,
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
        Ok(()) => Ok(()),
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
