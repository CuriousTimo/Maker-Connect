//! Laser materials (owner, 2026-12-08, item 8 of the comparison with other projects;
//! docs/notes/hub-extras.md: "Per material per laser model, shown"; not in Connect Local): sheets the
//! space lasers (name, thickness, note) and per sheet the settings that work on a laser model, by its
//! profile: operation (cut, engrave, score), power %, speed mm/min, passes, note. Shown in Materials
//! and on a laser's Control tab; nothing goes to a laser.

use super::{MOUNT, not_found, problem, spools::notes_ok};
use crate::Store;
use crate::access::Access;
use crate::escape;
use axum::{
    Router,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use maker_connect_protocol::MachineKind;
use serde_json::{Value as Json, json};

pub fn routes() -> Router<Store> {
    Router::new()
        .route(&format!("{MOUNT}/laser-sheets"), get(list).post(add_sheet))
        .route(
            &format!("{MOUNT}/laser-sheets/{{id}}"),
            delete(remove_sheet),
        )
        .route(
            &format!("{MOUNT}/laser-sheets/{{id}}/settings"),
            post(add_setting),
        )
        .route(
            &format!("{MOUNT}/laser-settings/{{id}}"),
            delete(remove_setting),
        )
}

const OPERATIONS: [&str; 3] = ["cut", "engrave", "score"];

fn invalid(detail: &str) -> Response {
    problem(
        StatusCode::UNPROCESSABLE_ENTITY,
        "materials/LASER_SHEET_INVALID",
        "the laser material was not accepted",
        detail,
    )
}

/// The laser profiles, `brand/model` with their name.
fn laser_models() -> Vec<(String, String)> {
    crate::profiles::all()
        .iter()
        .filter(|p| p.kind == MachineKind::Laser)
        .map(|p| (p.id.clone(), format!("{} {}", p.brand, p.model)))
        .collect()
}

/// A setting: (id, sheet, profile, operation, power %, speed mm/min, passes, notes).
type Setting = (i64, i64, String, String, f64, f64, i32, String);

async fn read(
    store: &Store,
    space: i64,
) -> sqlx::Result<(Vec<(i64, String, f64, String)>, Vec<Setting>)> {
    crate::stock::in_space!(store, space, |w| async {
        let sheets = sqlx::query_as::<_, (i64, String, f64, String)>(
            "SELECT id, name, thickness_mm, notes FROM material_laser_sheet ORDER BY lower(name), thickness_mm, id",
        )
        .fetch_all(w.c())
        .await?;
        let settings = sqlx::query_as::<_, Setting>(
            "SELECT id, sheet_id, profile, operation, power_pct, speed_mm_min, passes, notes
               FROM material_laser_setting ORDER BY profile, operation, id",
        )
        .fetch_all(w.c())
        .await?;
        Ok::<_, sqlx::Error>((sheets, settings))
    })
    .await
}

/// The sheets with their settings, and the laser models to choose from.
async fn list(access: Access, State(store): State<Store>) -> Response {
    let (sheets, settings) = match read(&store, access.space).await {
        Ok(r) => r,
        Err(error) => return crate::failed(error),
    };
    let models = laser_models();
    let sheets: Vec<Json> = sheets
        .into_iter()
        .map(|(id, name, thickness, notes)| {
            let mine: Vec<Json> = settings
                .iter()
                .filter(|s| s.1 == id)
                .map(|(sid, _, profile, op, power, speed, passes, notes)| {
                    let model = models
                        .iter()
                        .find(|(p, _)| p == profile)
                        .map_or(profile.clone(), |(_, n)| n.clone());
                    json!({"id": sid, "profile": profile, "model": model, "operation": op,
                        "power_pct": super::spools::num(*power), "speed_mm_min": super::spools::num(*speed),
                        "passes": passes, "notes": notes})
                })
                .collect();
            json!({"id": id, "name": name, "thickness_mm": super::spools::num(thickness), "notes": notes, "settings": mine})
        })
        .collect();
    let lasers: Vec<Json> = models
        .into_iter()
        .map(|(id, name)| json!({"profile": id, "name": name}))
        .collect();
    axum::Json(json!({"sheets": sheets, "lasers": lasers})).into_response()
}

fn object(body: &[u8]) -> Option<serde_json::Map<String, Json>> {
    match serde_json::from_slice::<Json>(body) {
        Ok(Json::Object(o)) => Some(o),
        _ => None,
    }
}

fn positive(sent: &serde_json::Map<String, Json>, key: &str) -> Option<f64> {
    sent.get(key)
        .and_then(Json::as_f64)
        .filter(|x| x.is_finite() && *x > 0.0)
}

/// `{"name", "thickness_mm", "notes"?}`; answers its id.
async fn add_sheet(
    access: Access,
    State(store): State<Store>,
    body: axum::body::Bytes,
) -> Response {
    let Some(sent) = object(&body) else {
        return invalid("the body is not a JSON object");
    };
    let name = sent
        .get("name")
        .and_then(Json::as_str)
        .unwrap_or_default()
        .trim()
        .to_owned();
    if name.is_empty() || name.len() > 200 {
        return invalid("a name of 1 to 200 bytes");
    }
    let Some(thickness) = positive(&sent, "thickness_mm") else {
        return invalid("thickness_mm is a number above 0");
    };
    let Some(notes) = sent.get("notes").map_or(Some(String::new()), notes_ok) else {
        return invalid("notes are text of at most 2000 bytes");
    };
    let made = crate::stock::in_space!(&store, access.space, |w| async {
        let space = w.space;
        sqlx::query_scalar::<_, i64>(
            "INSERT INTO material_laser_sheet (space_id, name, thickness_mm, notes) VALUES ($1, $2, $3, $4) RETURNING id",
        )
        .bind(space)
        .bind(&name)
        .bind(thickness)
        .bind(&notes)
        .fetch_one(w.c())
        .await
    })
    .await;
    match made {
        Ok(id) => (StatusCode::CREATED, axum::Json(json!({"id": id}))).into_response(),
        Err(error) => crate::failed(error),
    }
}

async fn remove_sheet(access: Access, State(store): State<Store>, Path(id): Path<i64>) -> Response {
    remove(
        &store,
        access.space,
        "DELETE FROM material_laser_sheet WHERE id = $1",
        id,
    )
    .await
}

async fn remove_setting(
    access: Access,
    State(store): State<Store>,
    Path(id): Path<i64>,
) -> Response {
    remove(
        &store,
        access.space,
        "DELETE FROM material_laser_setting WHERE id = $1",
        id,
    )
    .await
}

async fn remove(store: &Store, space: i64, sql: &'static str, id: i64) -> Response {
    let gone = crate::stock::in_space!(store, space, |w| async {
        sqlx::query(sql).bind(id).execute(w.c()).await
    })
    .await;
    match gone {
        Ok(r) if r.rows_affected() > 0 => StatusCode::NO_CONTENT.into_response(),
        Ok(_) => not_found(),
        Err(error) => crate::failed(error),
    }
}

/// `{"profile", "operation", "power_pct", "speed_mm_min", "passes", "notes"?}`; answers its id.
async fn add_setting(
    access: Access,
    State(store): State<Store>,
    Path(sheet): Path<i64>,
    body: axum::body::Bytes,
) -> Response {
    let Some(sent) = object(&body) else {
        return invalid("the body is not a JSON object");
    };
    let text = |k: &str| {
        sent.get(k)
            .and_then(Json::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let profile = text("profile");
    if !laser_models().iter().any(|(p, _)| *p == profile) {
        return invalid("no laser profile has that id");
    }
    let operation = text("operation");
    if !OPERATIONS.contains(&operation.as_str()) {
        return invalid("operation is cut, engrave or score");
    }
    let Some(power) = positive(&sent, "power_pct").filter(|p| *p <= 100.0) else {
        return invalid("power_pct is above 0 and at most 100");
    };
    let Some(speed) = positive(&sent, "speed_mm_min") else {
        return invalid("speed_mm_min is a number above 0");
    };
    let Some(passes) = sent
        .get("passes")
        .and_then(Json::as_i64)
        .filter(|p| (1..=1000).contains(p))
    else {
        return invalid("passes is 1 to 1000");
    };
    let Some(notes) = sent.get("notes").map_or(Some(String::new()), notes_ok) else {
        return invalid("notes are text of at most 2000 bytes");
    };
    let made = crate::stock::in_space!(&store, access.space, |w| async {
        let space = w.space;
        let there: Option<i64> =
            sqlx::query_scalar("SELECT id FROM material_laser_sheet WHERE id = $1")
                .bind(sheet)
                .fetch_optional(w.c())
                .await?;
        if there.is_none() {
            return Ok(None);
        }
        sqlx::query_scalar::<_, i64>(
            "INSERT INTO material_laser_setting
                 (space_id, sheet_id, profile, operation, power_pct, speed_mm_min, passes, notes)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING id",
        )
        .bind(space)
        .bind(sheet)
        .bind(&profile)
        .bind(&operation)
        .bind(power)
        .bind(speed)
        .bind(passes as i32)
        .bind(&notes)
        .fetch_one(w.c())
        .await
        .map(Some)
    })
    .await;
    match made {
        Ok(Some(id)) => (StatusCode::CREATED, axum::Json(json!({"id": id}))).into_response(),
        Ok(None) => not_found(),
        Err(error) => crate::failed(error),
    }
}

/// "1.5" for 1.5, "3" for 3.0.
fn short(x: f64) -> String {
    format!("{x}")
}

/// The *Laser materials* card of a laser's Control tab: the settings for its profile. Empty when it
/// has no profile or no sheet has a setting for it.
pub(crate) async fn control_card(store: &Store, space: i64, machine: &str) -> sqlx::Result<String> {
    let profile: Option<String> = crate::stock::in_space!(store, space, |w| async {
        sqlx::query_scalar::<_, Option<String>>("SELECT profile FROM machines WHERE id = $1")
            .bind(machine)
            .fetch_optional(w.c())
            .await
    })
    .await?
    .flatten();
    let Some(profile) = profile else {
        return Ok(String::new());
    };
    let (sheets, settings) = read(store, space).await?;
    let rows: String = sheets
        .iter()
        .flat_map(|(id, name, thickness, _)| {
            let profile = &profile;
            settings
                .iter()
                .filter(move |s| s.1 == *id && s.2 == *profile)
                .map(move |(_, _, _, op, power, speed, passes, notes)| {
                    format!(
                        "<tr><td>{name} · {t} mm</td><td>{op}</td><td class=\"num\">{p} %</td><td class=\"num\">{s} mm/min</td><td class=\"num\">{passes}</td><td>{notes}</td></tr>",
                        name = escape(name),
                        t = short(*thickness),
                        op = escape(op),
                        p = short(*power),
                        s = short(*speed),
                        notes = escape(notes),
                    )
                })
        })
        .collect();
    if rows.is_empty() {
        return Ok(String::new());
    }
    Ok(format!(
        r#"<div class="card"><div class="card-head"><div class="card-title"><h3>Laser materials</h3><p class="card-sub">For this model, from <a href="../stock#laser">Materials</a>; set these in your design, nothing is sent from here</p></div></div><div class="table-wrap"><table><thead><tr><th>Sheet</th><th>Operation</th><th>Power</th><th>Speed</th><th>Passes</th><th>Note</th></tr></thead><tbody>{rows}</tbody></table></div></div>"#
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A setting for a laser's profile shows on its Control tab; one for another model does not.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_lasers_settings_show_for_its_model(pool: sqlx::PgPool) {
        let models = laser_models();
        assert!(models.len() >= 2, "{models:?}");
        let (mine, other) = (models[0].0.clone(), models[1].0.clone());
        let store = crate::store::Store::for_test(&pool).await;
        let (space, m, _) = store.add_test_machine(&mine, None).await;
        assert_eq!(control_card(&store, space, &m).await.unwrap(), "");
        crate::stock::in_space!(&store, space, |w| async {
            let sheet: i64 = sqlx::query_scalar(
                "INSERT INTO material_laser_sheet (space_id, name, thickness_mm, notes) VALUES ($1, 'Plywood', 3, '') RETURNING id",
            )
            .bind(space)
            .fetch_one(w.c())
            .await?;
            for (profile, power) in [(&mine, 80.0), (&other, 55.0)] {
                sqlx::query(
                    "INSERT INTO material_laser_setting (space_id, sheet_id, profile, operation, power_pct, speed_mm_min, passes, notes)
                     VALUES ($1, $2, $3, 'cut', $4, 300, 2, 'air assist')",
                )
                .bind(space)
                .bind(sheet)
                .bind(profile)
                .bind(power)
                .execute(w.c())
                .await?;
            }
            Ok::<_, sqlx::Error>(())
        })
        .await
        .unwrap();
        let card = control_card(&store, space, &m).await.unwrap();
        assert!(card.contains("<td>Plywood · 3 mm</td><td>cut</td><td class=\"num\">80 %</td><td class=\"num\">300 mm/min</td><td class=\"num\">2</td><td>air assist</td>"), "{card}");
        assert!(!card.contains("55 %"), "{card}");
    }
}
