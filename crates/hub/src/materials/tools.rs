//! A printer's tools in Materials (#284, behaviour §6, §7.2; owner 2026-12-05: "alleen een mini en een
//! mk3.5", "één tool"): Connect Local's routes, observed from outside (cases 003–040, 347–462). What a
//! tool reports is its last INFO's `material_package_instance` (Buddy 9.1.0 `render.cpp:517-604`, kept
//! in the machine's details); the printer's state is its last telemetry frame's `state` as sent. What a
//! person or the printer put on a tool is `material_tool`.
//!
//! Not here yet: consumption (§7.1, the MINI and MK3.5 send no odometer), an MMU's slots, the alias
//! groups (§6.4, not in the cases), POST `…/spool` (needs an NFC tag; the MINI and MK3.5 have none).

use super::{MOUNT, not_found, problem, stamp};
use crate::Store;
use crate::access::Access;
use axum::{
    Router,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
};
use serde_json::{Map, Value as Json, json};
use sqlx::Row as _;

pub fn routes() -> Router<Store> {
    Router::new()
        .route(&format!("{MOUNT}/printers/tools"), get(all_tools))
        .route(
            &format!("{MOUNT}/printers/{{device}}/tools"),
            get(printer_tools),
        )
        .route(
            &format!("{MOUNT}/printers/{{device}}/tools/{{tool}}"),
            axum::routing::put(assign).delete(unassign),
        )
}

/// The 43 FFF types of the OpenPrintTag specification (`data/material_type_enum.yaml` at 9794821):
/// a reported name not among them is a custom name and matches any candidate (§6.4).
const FFF_TYPES: [&str; 43] = [
    "PLA", "PETG", "TPU", "ABS", "ASA", "PC", "PCTG", "PP", "PA6", "PA11", "PA12", "PA612", "PA66",
    "CPE", "TPE", "HIPS", "PHA", "PET", "PEI", "PBT", "PVB", "PVA", "PEKK", "PEEK", "BVOH", "TPC",
    "PPS", "PPSU", "PVC", "PEBA", "PVDF", "PPA", "PCL", "PES", "PMMA", "POM", "PPE", "PS", "PSU",
    "TPI", "SBS", "OBC", "EVA",
];

/// What a tool reports (§6.3.1): `None` unknown (no key, or an empty abbreviation in a package),
/// `Some` the `reported` object (every field `""` for an explicit `null`: empty).
fn reported(entry: Option<&Json>) -> Option<Json> {
    let instance = entry?.get("material_package_instance")?;
    let mut out = json!({"abbreviation": "", "type": "", "color_rgba": "", "instance_uuid": "",
        "material_uuid": "", "package_uuid": ""});
    if instance.is_null() {
        return Some(out);
    }
    let material = &instance["package"]["material"];
    let text = |v: &Json| v.as_str().unwrap_or_default().to_owned();
    let (abbreviation, kind) = (text(&material["abbreviation"]), text(&material["type"]));
    if abbreviation.is_empty() && kind.is_empty() {
        return None;
    }
    // §6.3.1: a type without an abbreviation shows as the abbreviation too.
    out["abbreviation"] = (if abbreviation.is_empty() {
        &kind
    } else {
        &abbreviation
    })
    .clone()
    .into();
    out["type"] = kind.into();
    out["color_rgba"] = text(&material["primary_color"]["color_rgba"]).into();
    out["instance_uuid"] = text(&instance["uuid"]).into();
    out["material_uuid"] = text(&material["uuid"]).into();
    out["package_uuid"] = text(&instance["package"]["uuid"]).into();
    if let Some(w) = instance["actual_netto_full_weight"].as_f64() {
        out["full_weight_g"] = w.into();
    }
    Some(out)
}

fn is_empty(r: &Json) -> bool {
    r["abbreviation"] == "" && r["instance_uuid"] == ""
}

/// §6.5, §6.6: why a tool cannot be given a material now (`""` allowed), the first that holds of
/// `printing`, `busy`, `nfc`, `reported-empty`; `reported-loaded` depends on the candidate.
fn refusal(state: &str, reported: Option<&Json>, unassign: bool) -> &'static str {
    match state {
        "PRINTING" | "PAUSED" => return "printing",
        "ATTENTION" | "ERROR" => return "busy",
        "BUSY" | "MANIPULATING" if reported.is_some() => return "busy",
        _ => {}
    }
    if unassign {
        return "";
    }
    match reported {
        Some(r) if r["instance_uuid"] != "" => "nfc",
        Some(r) if is_empty(r) => "reported-empty",
        _ => "",
    }
}

/// §6.5: a candidate's type against what the tool reports; a custom name matches anything.
fn matches(reported: Option<&Json>, candidate: &str) -> bool {
    let Some(name) = reported.and_then(|r| r["abbreviation"].as_str()) else {
        return true;
    };
    let known = FFF_TYPES.iter().any(|t| t.eq_ignore_ascii_case(name));
    !known || name.eq_ignore_ascii_case(candidate)
}

fn refused(reason: &str, state: &str) -> Response {
    let mut r = problem(
        StatusCode::CONFLICT,
        "materials/TOOL_REFUSED",
        "the material on this tool cannot be changed now",
        &format!("the tool cannot be changed now: {reason}"),
    );
    // params as observed (§6.5): the reason and the printer's state.
    if let Ok(body) = serde_json::to_vec(&json!({"type": "about:blank", "status": 409,
        "code": "materials/TOOL_REFUSED", "title": "the material on this tool cannot be changed now",
        "detail": format!("the tool cannot be changed now: {reason}"),
        "params": {"reason": reason, "state": state}, "retryable": false}))
    {
        *r.body_mut() = body.into();
    }
    r
}

/// A printer of the space as the routes need it: its name, model, state as sent, and each tool's report.
struct Printer {
    id: String,
    name: String,
    model: String,
    state: String,
    nozzle: Option<f64>,
    tools: Map<String, Json>,
}

async fn printer(store: &Store, space: i64, id: &str) -> Result<Option<Printer>, Box<Response>> {
    let machine = match store.machine(space, id).await {
        Ok(Some(m)) if m.kind == maker_connect_protocol::MachineKind::Fdm => m,
        Ok(_) => return Ok(None),
        Err(error) => return Err(Box::new(crate::failed(error))),
    };
    let state = store
        .lock()
        .unwrap()
        .connect_tools
        .get(&machine.id)
        .and_then(|s| s.state.clone())
        .unwrap_or_default();
    let details = machine.details.unwrap_or_default();
    let tools = details.tool_reports.unwrap_or_default();
    Ok(Some(Printer {
        model: details.printer_type.unwrap_or_default(),
        nozzle: details.nozzle_mm,
        id: machine.id,
        name: machine.name,
        state,
        tools,
    }))
}

/// The spool a person or the printer put on a printer's tool, for Controls' `Preheat <material>`
/// (owner, 2026-12-08, item 1: "Loaded spool, bed = min"): its material's name, its OpenPrintTag
/// preheat temperature for the nozzle and its minimum bed temperature. The first tool that has
/// both; none when no tool has.
pub(crate) async fn spool_preheat(
    store: &Store,
    space: i64,
    device: &str,
) -> sqlx::Result<Option<(String, f64, f64)>> {
    let rows = crate::stock::in_space!(store, space, |w| async {
        sqlx::query(
            "SELECT m.body AS material
               FROM material_tool t
               LEFT JOIN LATERAL ((SELECT body::jsonb AS body FROM catalogue_material WHERE uuid = t.material_uuid)
                                  UNION ALL (SELECT body FROM material_custom WHERE uuid = t.material_uuid) LIMIT 1) m ON true
              WHERE t.device_id = $1
              ORDER BY t.tool_id",
        )
        .bind(device)
        .fetch_all(w.c())
        .await
    })
    .await?;
    Ok(rows.iter().find_map(|r| {
        let m: Json = r.get::<Option<Json>, _>("material")?;
        let nozzle = m["preheat_temp"].as_f64()?;
        let bed = m["min_bed_temp"].as_f64()?;
        let name = m["name"]
            .as_str()
            .filter(|n| !n.is_empty())
            .unwrap_or("spool");
        Some((name.to_owned(), nozzle, bed))
    }))
}

/// The assignments of a printer's tools, by tool id.
async fn assignments(store: &Store, space: i64, device: &str) -> sqlx::Result<Map<String, Json>> {
    let rows = crate::stock::in_space!(store, space, |w| async {
        sqlx::query(
            "SELECT t.tool_id, t.by, t.material_uuid, t.spool_id, t.abbreviation, t.type, t.updated_at,
                    m.body AS material, m.custom, COALESCE(b.name, m.body->>'brand_name', '') AS brand_name
               FROM material_tool t
               LEFT JOIN LATERAL ((SELECT body::jsonb AS body, false AS custom FROM catalogue_material WHERE uuid = t.material_uuid)
                                  UNION ALL (SELECT body, true FROM material_custom WHERE uuid = t.material_uuid) LIMIT 1) m ON true
               LEFT JOIN LATERAL (SELECT name FROM catalogue_brand WHERE NOT m.custom AND slug = m.body->>'brand_slug' LIMIT 1) b ON true
              WHERE t.device_id = $1",
        )
        .bind(device)
        .fetch_all(w.c())
        .await
    })
    .await?;
    Ok(rows
        .iter()
        .map(|r| {
            let material: Json = r.get::<Option<Json>, _>("material").unwrap_or_default();
            let text = |k: &str| material[k].as_str().unwrap_or_default().to_owned();
            let custom: Option<bool> = r.get("custom");
            let mut a = json!({"device_id": device, "tool_id": r.get::<String, _>("tool_id"),
                "by": r.get::<String, _>("by"), "material_uuid": r.get::<String, _>("material_uuid"),
                "material_name": text("name"),
                "material_source": match custom { Some(true) => "custom", Some(false) => "catalogue", None => "" },
                "brand_name": r.get::<String, _>("brand_name"), "type": r.get::<String, _>("type"),
                "abbreviation": r.get::<String, _>("abbreviation"), "color_rgba": text("color_rgba"),
                "updated_at": r.get::<String, _>("updated_at")});
            if let Some(s) = r.get::<Option<i64>, _>("spool_id") {
                a["spool_id"] = s.into();
            }
            (r.get::<String, _>("tool_id"), a)
        })
        .collect())
}

/// §6.10: one printer and its tools, as GET `/printers/{device}/tools` answers.
async fn printer_json(store: &Store, space: i64, p: &Printer) -> sqlx::Result<Json> {
    let mut assigned = assignments(store, space, &p.id).await?;
    let mut ids: Vec<&String> = p.tools.keys().collect();
    ids.sort();
    let tools: Vec<Json> = ids
        .into_iter()
        .map(|id| {
            let r = reported(p.tools.get(id));
            let mut assignment = assigned.remove(id).unwrap_or(Json::Null);
            // §7.2: an explicit empty drops the assignment; a report that differs from the person's
            // is the printer's.
            if let Some(r) = &r {
                if is_empty(r) {
                    assignment = Json::Null;
                } else if assignment.is_null()
                    || (assignment["by"] == "person" && !matches(Some(r), assignment["type"].as_str().unwrap_or_default()))
                {
                    assignment = json!({"device_id": p.id, "tool_id": id, "by": "printer",
                        "material_uuid": r["material_uuid"], "material_name": "", "material_source": "",
                        "brand_name": "", "type": r["type"], "abbreviation": r["abbreviation"],
                        "color_rgba": r["color_rgba"], "updated_at": ""});
                }
            }
            json!({"id": id, "kind": "head", "active": true,
                "nozzle": p.nozzle.map(|d| json!({"diameter_mm": d})).unwrap_or(Json::Null),
                "reported": r.clone().unwrap_or(Json::Null),
                "from_nfc": r.as_ref().is_some_and(|r| r["instance_uuid"] != ""),
                "assign": refusal(&p.state, r.as_ref(), false),
                "unassign": refusal(&p.state, r.as_ref(), true),
                "assignment": assignment})
        })
        .collect();
    Ok(
        json!({"id": p.id, "name": p.name, "model": p.model, "state": p.state,
        "connected": !p.state.is_empty(), "may_operate": true, "tools": tools}),
    )
}

fn no_printer(device: &str) -> Response {
    let mut r = not_found();
    if let Ok(body) = serde_json::to_vec(&json!({"type": "about:blank", "status": 404,
        "code": "materials/NOT_FOUND", "title": "there is nothing here with that id",
        "detail": format!("there is no printer {device}"), "params": {"device_id": device}, "retryable": false}))
    {
        *r.body_mut() = body.into();
    }
    r
}

async fn printer_tools(
    access: Access,
    State(store): State<Store>,
    Path(device): Path<String>,
) -> Response {
    match printer(&store, access.space, &device).await {
        Err(r) => *r,
        Ok(None) => no_printer(&device),
        Ok(Some(p)) => match printer_json(&store, access.space, &p).await {
            Ok(j) => axum::Json(j).into_response(),
            Err(error) => crate::failed(error),
        },
    }
}

/// §6.10: every printer's tools as flat rows; `total` counts printers.
async fn all_tools(access: Access, State(store): State<Store>) -> Response {
    let machines = match store.machines(access.space).await {
        Ok(m) => m,
        Err(error) => return crate::failed(error),
    };
    let mut rows = Vec::new();
    let mut total = 0;
    for m in machines
        .iter()
        .filter(|m| m.kind == maker_connect_protocol::MachineKind::Fdm)
    {
        let Ok(Some(p)) = printer(&store, access.space, &m.id).await else {
            continue;
        };
        let Ok(j) = printer_json(&store, access.space, &p).await else {
            continue;
        };
        total += 1;
        for t in j["tools"].as_array().into_iter().flatten() {
            let mut row = json!({"device_id": p.id, "tool_id": t["id"], "from_nfc": t["from_nfc"]});
            if let Some(a) = t["assignment"].as_object() {
                for k in [
                    "by",
                    "material_uuid",
                    "material_name",
                    "brand_name",
                    "type",
                    "abbreviation",
                    "color_rgba",
                    "spool_id",
                ] {
                    if a.get(k).is_some_and(|v| v != "" && !v.is_null()) {
                        row[k] = a[k].clone();
                    }
                }
            }
            rows.push(row);
        }
    }
    axum::Json(json!({"tools": rows, "total": total})).into_response()
}

/// PUT `{"material_uuid"}` or `{"spool_id"}` (§6.5).
async fn assign(
    access: Access,
    State(store): State<Store>,
    Path((device, tool)): Path<(String, String)>,
    body: axum::body::Bytes,
) -> Response {
    let p = match printer(&store, access.space, &device).await {
        Err(r) => return *r,
        Ok(None) => return no_printer(&device),
        Ok(Some(p)) => p,
    };
    if !p.tools.contains_key(&tool) {
        return not_found();
    }
    let sent: Json = serde_json::from_slice(&body).unwrap_or_default();
    let (material, spool) = (sent["material_uuid"].as_str(), sent["spool_id"].as_i64());
    if material.is_some() == spool.is_some() {
        return problem(
            StatusCode::UNPROCESSABLE_ENTITY,
            "materials/TOOL_INVALID",
            "the tool was not changed",
            "give material_uuid or spool_id: invalid",
        );
    }
    let r = reported(p.tools.get(&tool));
    let reason = refusal(&p.state, r.as_ref(), false);
    if !reason.is_empty() {
        return refused(reason, &p.state);
    }
    let space = access.space;
    let found = crate::stock::in_space!(&store, space, |w| async {
        let uuid: Option<String> = match spool {
            Some(s) => sqlx::query_scalar("SELECT material_uuid FROM material_spool WHERE id = $1 AND archived_at IS NULL")
                .bind(s)
                .fetch_optional(w.c())
                .await?,
            None => material.map(str::to_owned),
        };
        let Some(uuid) = uuid else { return Ok(None) };
        let kind: Option<String> = sqlx::query_scalar(
            "(SELECT body->>'type' FROM catalogue_material WHERE uuid = $1) UNION ALL (SELECT body->>'type' FROM material_custom WHERE uuid = $1) LIMIT 1",
        )
        .bind(&uuid)
        .fetch_optional(w.c())
        .await?;
        Ok::<_, sqlx::Error>(kind.map(|k| (uuid, k)))
    })
    .await;
    let (uuid, kind) = match found {
        Ok(Some(x)) => x,
        Ok(None) => return not_found(),
        Err(error) => return crate::failed(error),
    };
    if !matches(r.as_ref(), &kind) {
        return refused("reported-loaded", &p.state);
    }
    let write = crate::stock::in_space!(&store, space, |w| async {
        let space = w.space;
        sqlx::query(
            "INSERT INTO material_tool (space_id, device_id, tool_id, by, material_uuid, spool_id, abbreviation, type, updated_at)
             VALUES ($1, $2, $3, 'person', $4, $5, '', $6, $7)
             ON CONFLICT (device_id, tool_id) DO UPDATE SET by = 'person', material_uuid = $4, spool_id = $5,
                 abbreviation = '', type = $6, updated_at = $7",
        )
        .bind(space)
        .bind(&device)
        .bind(&tool)
        .bind(&uuid)
        .bind(spool)
        .bind(&kind)
        .bind(stamp())
        .execute(w.c())
        .await
    });
    if let Err(error) = write.await {
        return crate::failed(error);
    }
    match printer_json(&store, space, &p).await {
        Ok(j) => {
            let row = j["tools"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|t| t["id"] == tool.as_str());
            axum::Json(row.cloned().unwrap_or_default()).into_response()
        }
        Err(error) => crate::failed(error),
    }
}

/// DELETE (§6.6): only the printer's state refuses; the report stays.
async fn unassign(
    access: Access,
    State(store): State<Store>,
    Path((device, tool)): Path<(String, String)>,
) -> Response {
    let p = match printer(&store, access.space, &device).await {
        Err(r) => return *r,
        Ok(None) => return no_printer(&device),
        Ok(Some(p)) => p,
    };
    let reason = refusal(&p.state, reported(p.tools.get(&tool)).as_ref(), true);
    if !reason.is_empty() {
        return refused(reason, &p.state);
    }
    let write = crate::stock::in_space!(&store, access.space, |w| async {
        sqlx::query("DELETE FROM material_tool WHERE device_id = $1 AND tool_id = $2")
            .bind(&device)
            .bind(&tool)
            .execute(w.c())
            .await
    });
    match write.await {
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => crate::failed(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// §6.3.1's five reports, and the refusal order of §6.5 / §6.6 (cases 003, 347–462).
    #[test]
    fn reports_and_refusals_as_observed() {
        let r = |v: Json| reported(Some(&v));
        assert_eq!(r(json!({})), None);
        assert!(is_empty(
            &r(json!({"material_package_instance": null})).unwrap()
        ));
        assert_eq!(r(json!({"material_package_instance": {"package": {"material": {"abbreviation": "PETG"}}}})).unwrap()["abbreviation"], "PETG");
        assert_eq!(
            r(
                json!({"material_package_instance": {"package": {"material": {"abbreviation": ""}}}})
            ),
            None
        );
        assert_eq!(
            r(json!({"material_package_instance": {"package": {"material": {"type": "ASA"}}}}))
                .unwrap()["abbreviation"],
            "ASA"
        );
        let petg = r(
            json!({"material_package_instance": {"package": {"material": {"abbreviation": "PETG"}}}}),
        );
        let nfc = r(
            json!({"material_package_instance": {"uuid": "a", "package": {"material": {"abbreviation": "PLA"}}}}),
        );
        let empty = r(json!({"material_package_instance": null}));
        assert_eq!(refusal("PRINTING", nfc.as_ref(), false), "printing");
        assert_eq!(refusal("BUSY", empty.as_ref(), false), "busy");
        assert_eq!(refusal("BUSY", None, false), "");
        assert_eq!(refusal("ERROR", None, false), "busy");
        assert_eq!(refusal("IDLE", nfc.as_ref(), false), "nfc");
        assert_eq!(refusal("IDLE", empty.as_ref(), false), "reported-empty");
        assert_eq!(refusal("IDLE", nfc.as_ref(), true), "");
        assert!(!matches(petg.as_ref(), "PLA"));
        assert!(matches(petg.as_ref(), "petg"));
        assert!(matches(None, "PLA"));
    }
}
