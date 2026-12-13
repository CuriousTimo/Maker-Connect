//! SpaceAPI (#335, docs/design/spaceapi.md): a space's status as SpaceAPI v15 JSON, so SpaceAPI apps,
//! bots and the directory read a Maker Connect space. The reference is the schema itself:
//! `SpaceApi/schema` `15.json` at `f62c6cf`; the test validates our output against it.
//!
//! What goes out is only what the space filled in for it, its name, its time zone and the Open /
//! Closed switch. Off (nothing filled in, or *Publish* unticked): 404.

use crate::access::Access;
use crate::store::pg::Bypass;
use crate::{Store, failed};
use axum::{
    Form, Json, Router,
    extract::{Path, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub fn routes() -> Router<Store> {
    Router::new()
        .route("/spaces/{uid}/spaceapi.json", get(endpoint))
        .route("/space/spaceapi", post(save))
        .route("/space/open", post(set_open))
}

/// What the space fills in for SpaceAPI (`spaces.spaceapi`); each field as `15.json` names it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub logo: String,
    pub url: String,
    /// `contact`: `email`, `phone`, `matrix`, `mastodon`, `ml`, `irc`; empty ones left out.
    #[serde(default)]
    pub contact: serde_json::Map<String, Value>,
    #[serde(default)]
    pub address: String,
    #[serde(default)]
    pub lat: Option<f64>,
    #[serde(default)]
    pub lon: Option<f64>,
    #[serde(default)]
    pub country_code: String,
}

/// The `contact` keys the settings form offers (all strings in `15.json`).
pub const CONTACT_KEYS: [&str; 6] = ["email", "phone", "matrix", "mastodon", "ml", "irc"];

/// One space's SpaceAPI state, as stored.
#[derive(Debug, Clone, Default)]
pub struct Stored {
    pub name: String,
    pub time_zone: String,
    pub settings: Option<Settings>,
    pub open: Option<bool>,
    /// Unix seconds of the last Open / Closed change.
    pub lastchange: Option<i64>,
}

/// The SpaceAPI v15 document; `None` when the space does not publish.
pub fn document(s: &Stored) -> Option<Value> {
    let set = s.settings.as_ref()?;
    let mut location = serde_json::Map::new();
    if !set.address.is_empty() {
        location.insert("address".into(), json!(set.address));
    }
    if let (Some(lat), Some(lon)) = (set.lat, set.lon) {
        location.insert("lat".into(), json!(lat));
        location.insert("lon".into(), json!(lon));
    }
    if !set.country_code.is_empty() {
        location.insert("country_code".into(), json!(set.country_code));
    }
    location.insert("timezone".into(), json!(s.time_zone));
    // `15.json`: "A missing 'open' property carries the semantics of a temporary unavailability".
    let mut state = serde_json::Map::new();
    if let Some(open) = s.open {
        state.insert("open".into(), json!(open));
    }
    if let Some(t) = s.lastchange {
        state.insert("lastchange".into(), json!(t));
    }
    let contact: serde_json::Map<String, Value> = set
        .contact
        .iter()
        .filter(|(k, v)| {
            CONTACT_KEYS.contains(&k.as_str()) && v.as_str().is_some_and(|v| !v.is_empty())
        })
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    Some(json!({
        "api_compatibility": ["15"],
        "space": s.name,
        "logo": set.logo,
        "url": set.url,
        "location": location,
        "state": state,
        "contact": contact,
    }))
}

/// A `spaces` row as read: name, time zone, settings, open, last change (epoch seconds).
type Row = (String, String, Option<Value>, Option<bool>, Option<i64>);

impl Store {
    /// A space's SpaceAPI state by its uid. The admin pool (allowlist #1): the uid is what the public
    /// address presents, as a secret is; the answer is only what SpaceAPI publishes.
    pub async fn spaceapi_by_uid(&self, uid: &str) -> sqlx::Result<Option<Stored>> {
        let row: Option<Row> = sqlx::query_as(
            "SELECT name, time_zone, spaceapi, open, extract(epoch FROM open_changed)::bigint
             FROM spaces WHERE uid = $1",
        )
        .bind(uid)
        .fetch_optional(self.pg().admin(Bypass::Secret))
        .await?;
        Ok(
            row.map(|(name, time_zone, settings, open, lastchange)| Stored {
                name,
                time_zone,
                settings: settings.and_then(|v| serde_json::from_value(v).ok()),
                open,
                lastchange,
            }),
        )
    }

    /// A space's SpaceAPI state, in its own transaction (its Space page).
    pub async fn spaceapi(&self, space: i64) -> sqlx::Result<Stored> {
        let mut tx = self.pg().space(space).await?;
        let row: Option<Row> = sqlx::query_as(
            "SELECT name, time_zone, spaceapi, open, extract(epoch FROM open_changed)::bigint
             FROM spaces WHERE id = $1",
        )
        .bind(space)
        .fetch_optional(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(row.map_or_else(
            Stored::default,
            |(name, time_zone, settings, open, lastchange)| Stored {
                name,
                time_zone,
                settings: settings.and_then(|v| serde_json::from_value(v).ok()),
                open,
                lastchange,
            },
        ))
    }

    /// What the space publishes; `None`: it stops publishing.
    pub async fn set_spaceapi(&self, space: i64, settings: Option<&Settings>) -> sqlx::Result<()> {
        let mut tx = self.pg().space(space).await?;
        sqlx::query("UPDATE spaces SET spaceapi = $2 WHERE id = $1")
            .bind(space)
            .bind(settings.map(|s| serde_json::to_value(s).unwrap_or(Value::Null)))
            .execute(&mut *tx)
            .await?;
        tx.commit().await
    }

    /// The Open / Closed switch; the time changes only when the state does.
    pub async fn set_space_open(&self, space: i64, open: bool) -> sqlx::Result<()> {
        let mut tx = self.pg().space(space).await?;
        sqlx::query(
            "UPDATE spaces SET open = $2,
                 open_changed = CASE WHEN open IS DISTINCT FROM $2 THEN now() ELSE open_changed END
             WHERE id = $1",
        )
        .bind(space)
        .bind(open)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        self.changed();
        Ok(())
    }
}

async fn endpoint(State(store): State<Store>, Path(uid): Path<String>) -> Response {
    let stored = match store.spaceapi_by_uid(&uid).await {
        Ok(Some(s)) => s,
        Ok(None) => return (StatusCode::NOT_FOUND, "no such space").into_response(),
        Err(error) => return failed(error),
    };
    match document(&stored) {
        Some(doc) => ([(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")], Json(doc)).into_response(),
        None => (
            StatusCode::NOT_FOUND,
            "this space does not publish SpaceAPI",
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
struct SettingsForm {
    publish: Option<String>,
    #[serde(default)]
    logo: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    address: String,
    #[serde(default)]
    lat: String,
    #[serde(default)]
    lon: String,
    #[serde(default)]
    country_code: String,
    #[serde(default)]
    email: String,
    #[serde(default)]
    phone: String,
    #[serde(default)]
    matrix: String,
    #[serde(default)]
    mastodon: String,
    #[serde(default)]
    ml: String,
    #[serde(default)]
    irc: String,
}

async fn save(access: Access, State(store): State<Store>, Form(f): Form<SettingsForm>) -> Response {
    let settings = if f.publish.is_none() {
        None
    } else {
        let t = |s: &str| s.trim().chars().take(300).collect::<String>();
        let num = |s: &str| s.trim().parse::<f64>().ok().filter(|v| v.is_finite());
        let (lat, lon) = (num(&f.lat), num(&f.lon));
        if lat.is_some_and(|v| v.abs() > 90.0) || lon.is_some_and(|v| v.abs() > 180.0) {
            return (
                StatusCode::BAD_REQUEST,
                "latitude or longitude out of range",
            )
                .into_response();
        }
        let contact = [
            ("email", &f.email),
            ("phone", &f.phone),
            ("matrix", &f.matrix),
            ("mastodon", &f.mastodon),
            ("ml", &f.ml),
            ("irc", &f.irc),
        ]
        .into_iter()
        .filter(|(_, v)| !v.trim().is_empty())
        .map(|(k, v)| (k.to_owned(), json!(t(v))))
        .collect();
        Some(Settings {
            logo: t(&f.logo),
            url: t(&f.url),
            contact,
            address: t(&f.address),
            lat,
            lon,
            country_code: t(&f.country_code).to_uppercase(),
        })
    };
    match store.set_spaceapi(access.space, settings.as_ref()).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => failed(error),
    }
}

#[derive(Deserialize)]
struct OpenForm {
    open: String,
}

async fn set_open(access: Access, State(store): State<Store>, Form(f): Form<OpenForm>) -> Response {
    let open = match f.open.as_str() {
        "1" => true,
        "0" => false,
        _ => return (StatusCode::BAD_REQUEST, "open is 1 or 0").into_response(),
    };
    match store.set_space_open(access.space, open).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => failed(error),
    }
}

/// The SpaceAPI card on the Space page's General tab: Open / Closed for who may switch it, the
/// settings for an admin.
pub fn card(s: &Stored, uid: &str, admin: bool, may_switch: bool) -> String {
    let esc = crate::escape;
    let state = match s.open {
        Some(true) => "Open",
        Some(false) => "Closed",
        None => "Not set",
    };
    let switch = if may_switch {
        let (to, label) = if s.open == Some(true) {
            ("0", "Close the space")
        } else {
            ("1", "Open the space")
        };
        format!(
            r#"<form method="post" action="space/open" data-async data-then="reload" data-done="Saved" class="row"><input type="hidden" name="open" value="{to}"><span class="fw"><button class="btn small">{label}</button></span></form>"#
        )
    } else {
        String::new()
    };
    let settings = if admin {
        let set = s.settings.clone().unwrap_or_default();
        let c = |k: &str| esc(set.contact.get(k).and_then(Value::as_str).unwrap_or(""));
        let n = |v: Option<f64>| v.map(|v| v.to_string()).unwrap_or_default();
        format!(
            r#"<form method="post" action="space/spaceapi" data-async data-then="reload" data-done="Saved" style="margin-top:12px">
<label><input type="checkbox" name="publish" value="1"{checked}> Publish SpaceAPI</label>
<div class="row"><label class="muted">Logo URL <input name="logo" value="{logo}" maxlength="300" placeholder="https://…/logo.png"></label><label class="muted">Website <input name="url" value="{url}" maxlength="300" placeholder="https://…"></label></div>
<div class="row"><label class="muted">Email <input name="email" value="{email}" maxlength="300"></label><label class="muted">Phone <input name="phone" value="{phone}" maxlength="300"></label><label class="muted">Matrix <input name="matrix" value="{matrix}" maxlength="300"></label><label class="muted">Mastodon <input name="mastodon" value="{mastodon}" maxlength="300"></label><label class="muted">Mailing list <input name="ml" value="{ml}" maxlength="300"></label><label class="muted">IRC <input name="irc" value="{irc}" maxlength="300"></label></div>
<div class="row"><label class="muted">Address <input name="address" value="{address}" maxlength="300"></label><label class="muted">Latitude <input name="lat" value="{lat}" inputmode="decimal"></label><label class="muted">Longitude <input name="lon" value="{lon}" inputmode="decimal"></label><label class="muted">Country code <input name="country_code" value="{cc}" maxlength="2" placeholder="NL"></label></div>
<span class="fw"><button class="btn small ghost">Save</button></span></form>"#,
            checked = if s.settings.is_some() { " checked" } else { "" },
            logo = esc(&set.logo),
            url = esc(&set.url),
            email = c("email"),
            phone = c("phone"),
            matrix = c("matrix"),
            mastodon = c("mastodon"),
            ml = c("ml"),
            irc = c("irc"),
            address = esc(&set.address),
            lat = n(set.lat),
            lon = n(set.lon),
            cc = esc(&set.country_code),
        )
    } else {
        String::new()
    };
    let link = if s.settings.is_some() {
        format!(
            r#" Published at <a href="spaces/{u}/spaceapi.json">spaces/{u}/spaceapi.json</a>."#,
            u = esc(uid)
        )
    } else {
        String::new()
    };
    format!(
        r#"<section class="card"><h3>SpaceAPI</h3><p class="muted">The space's status for SpaceAPI apps, bots and the directory (spaceapi.io).{link}</p><p>Now: <b>{state}</b></p>{switch}{settings}</section>"#
    )
}

#[cfg(test)]
mod tests {
    /// The guard lets the document through without a session (it gave 401 on .7, #336).
    #[test]
    fn the_document_needs_no_sign_in() {
        assert!(crate::auth::public("/spaces/abc/spaceapi.json"));
        assert!(!crate::auth::public("/space/spaceapi"));
    }

    use super::*;

    /// `SpaceApi/schema` `15.json` at `f62c6cf` (2025-08-07), unchanged.
    const SCHEMA_15: &str = include_str!("../tests/data/spaceapi-15.json");

    fn valid(doc: &Value) -> Result<(), String> {
        let schema: Value = serde_json::from_str(SCHEMA_15).unwrap();
        let v = jsonschema::validator_for(&schema).unwrap();
        let errors: Vec<String> = v.iter_errors(doc).map(|e| e.to_string()).collect();
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("; "))
        }
    }

    fn filled() -> Settings {
        Settings {
            logo: "https://example.org/logo.png".into(),
            url: "https://example.org".into(),
            contact: [
                ("email".to_owned(), json!("info@example.org")),
                ("matrix".to_owned(), json!("#space:example.org")),
            ]
            .into_iter()
            .collect(),
            address: "Irisbuurt 1, Utrecht".into(),
            lat: Some(52.09),
            lon: Some(5.12),
            country_code: "NL".into(),
        }
    }

    #[test]
    fn off_publishes_nothing() {
        assert_eq!(
            document(&Stored {
                name: "S".into(),
                ..Default::default()
            }),
            None
        );
    }

    #[test]
    fn every_state_validates_against_15_json() {
        let base = Stored {
            name: "Irisbuurt".into(),
            time_zone: "Europe/Amsterdam".into(),
            settings: Some(filled()),
            ..Default::default()
        };
        let cases = [
            ("not set", base.clone()),
            (
                "open",
                Stored {
                    open: Some(true),
                    lastchange: Some(1_797_000_000),
                    ..base.clone()
                },
            ),
            (
                "closed",
                Stored {
                    open: Some(false),
                    lastchange: Some(1_797_000_000),
                    ..base.clone()
                },
            ),
            (
                "bare",
                Stored {
                    settings: Some(Settings {
                        logo: "l".into(),
                        url: "u".into(),
                        ..Default::default()
                    }),
                    ..base.clone()
                },
            ),
        ];
        for (what, s) in cases {
            let doc = document(&s).unwrap();
            valid(&doc).unwrap_or_else(|e| panic!("{what}: {e}\n{doc:#}"));
        }
    }

    #[test]
    fn open_and_contact_as_set() {
        let doc = document(&Stored {
            name: "S".into(),
            time_zone: "UTC".into(),
            settings: Some(filled()),
            open: Some(true),
            lastchange: Some(5),
        })
        .unwrap();
        assert_eq!(doc["api_compatibility"], json!(["15"]));
        assert_eq!(doc["state"], json!({"open": true, "lastchange": 5}));
        assert_eq!(
            doc["contact"],
            json!({"email": "info@example.org", "matrix": "#space:example.org"})
        );
        assert_eq!(doc["location"]["timezone"], json!("UTC"));
        // "not set": `open` left out, as the schema's "temporary unavailability".
        let unset = document(&Stored {
            name: "S".into(),
            settings: Some(filled()),
            ..Default::default()
        })
        .unwrap();
        assert!(unset["state"].get("open").is_none());
    }
}
