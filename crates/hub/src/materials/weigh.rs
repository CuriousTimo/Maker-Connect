//! A spool weighed into Materials (#134; ours, owner 2026-12-06: "a general feature that any scale can
//! feed"; not in Connect Local, so beside its routes, not in them). A person puts the spool on a scale
//! of the space and presses Weigh: what is left is the scale's weight minus the empty spool. The
//! reading counts only when the scale says it is weighing in grams: status 4, the one for which
//! usbscale prints the weight (`maker_connect_protocol::ScaleReading`), and unit "g". When the spool's
//! empty weight is not known, the person gives it and it is kept on the spool (owner, 2026-12-08:
//! "Vragen bij het wegen").

use super::spools::{SPOOL_SQL, spool_json};
use super::{MOUNT, not_found, problem, stamp};
use crate::Store;
use crate::access::Access;
use axum::{
    Router,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use maker_connect_protocol::{MachineKind, ScaleReading};
use serde_json::{Value as Json, json};

pub fn routes() -> Router<Store> {
    Router::new()
        .route(&format!("{MOUNT}/scales"), get(scales))
        .route(&format!("{MOUNT}/spools/{{id}}/weigh"), post(weigh))
}

fn invalid(detail: &str) -> Response {
    problem(
        StatusCode::UNPROCESSABLE_ENTITY,
        "materials/WEIGH_INVALID",
        "the spool was not weighed",
        detail,
    )
}

/// The scale's reading, while it is online.
fn reading(machine: &crate::store::Machine) -> Option<&ScaleReading> {
    machine
        .telemetry
        .as_ref()
        .filter(|_| machine.online)
        .and_then(|t| t.scale.as_ref())
}

/// The grams a reading says, or why it does not count.
fn grams(reading: Option<&ScaleReading>) -> Result<f64, &'static str> {
    let r = reading.ok_or("the scale is not online")?;
    if r.status != 4 {
        return Err("the scale is not weighing yet; wait until it shows a steady weight");
    }
    if r.unit_name != "g" {
        return Err("the scale does not weigh in grams; set it to g");
    }
    Ok(r.weight)
}

/// The space's scales with what each says now.
async fn scales(access: Access, State(store): State<Store>) -> Response {
    let machines = match store.machines(access.space).await {
        Ok(m) => m,
        Err(error) => return crate::failed(error),
    };
    let out: Vec<Json> = machines
        .iter()
        .filter(|m| m.kind == MachineKind::Scale)
        .map(|m| {
            let r = reading(m);
            json!({"id": m.id, "name": m.name, "online": m.online,
                "line": r.map(crate::pages::machine_page::scale_line),
                "grams": grams(r).ok()})
        })
        .collect();
    axum::Json(json!({"scales": out})).into_response()
}

/// `{"machine", "empty_weight_g"?}`: the spool's weight left from that scale now; answers the spool.
async fn weigh(
    access: Access,
    State(store): State<Store>,
    Path(id): Path<i64>,
    body: axum::body::Bytes,
) -> Response {
    let Ok(Json::Object(sent)) = serde_json::from_slice::<Json>(&body) else {
        return invalid("the body is not a JSON object");
    };
    let machine = sent
        .get("machine")
        .and_then(Json::as_str)
        .unwrap_or_default();
    let empty_sent = match sent.get("empty_weight_g") {
        None | Some(Json::Null) => None,
        Some(v) => match v
            .as_f64()
            .filter(|e| e.is_finite() && (0.0..=100_000.0).contains(e))
        {
            Some(e) => Some(e),
            None => return invalid("empty_weight_g is 0 to 100000"),
        },
    };
    let scale = match store.machine(access.space, machine).await {
        Ok(Some(m)) if m.kind == MachineKind::Scale => m,
        Ok(_) => return invalid("there is no such scale"),
        Err(error) => return crate::failed(error),
    };
    let gross = match grams(reading(&scale)) {
        Ok(g) => g,
        Err(why) => return invalid(why),
    };
    enum Out {
        Row(sqlx::postgres::PgRow),
        NotFound,
        Refused(String),
    }
    let write = crate::stock::in_space!(&store, access.space, |w| async {
        let there: Option<Option<f64>> =
            sqlx::query_scalar("SELECT empty_weight_g FROM material_spool WHERE id = $1")
                .bind(id)
                .fetch_optional(w.c())
                .await?;
        let Some(known) = there else {
            return Ok(Out::NotFound);
        };
        let Some(empty) = empty_sent.or(known) else {
            return Ok(Out::Refused(
                "the empty spool's weight is not known; give it".into(),
            ));
        };
        let left = gross - empty;
        if left < 0.0 {
            return Ok(Out::Refused(format!(
                "the scale says {gross} g, less than the empty spool's {empty} g"
            )));
        }
        sqlx::query(
            "UPDATE material_spool SET remaining_weight_g = $2, empty_weight_g = $3, updated_at = $4
              WHERE id = $1",
        )
        .bind(id)
        .bind(left)
        .bind(empty)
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
        Ok(Out::Refused(d)) => invalid(&d),
        Err(error) => crate::failed(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(status: u8, unit: &str, weight: f64) -> ScaleReading {
        ScaleReading {
            status,
            status_text: String::new(),
            unit: 2,
            unit_name: unit.into(),
            exponent: 0,
            raw: 0,
            weight,
        }
    }

    #[test]
    fn only_a_steady_weight_in_grams_counts() {
        assert_eq!(grams(Some(&r(4, "g", 1234.0))), Ok(1234.0));
        assert!(grams(Some(&r(3, "g", 1234.0))).is_err());
        assert!(grams(Some(&r(4, "oz", 12.0))).is_err());
        assert!(grams(None).is_err());
    }
}
