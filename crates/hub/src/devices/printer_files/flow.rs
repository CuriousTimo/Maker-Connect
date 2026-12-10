use super::*;
use crate::store::{Legacy, now};
use axum::body::Body;
use axum::http::{HeaderMap, Request};
use http_body_util::BodyExt;

use tower::ServiceExt;

async fn call(app: &Router, request: Request<Body>) -> (StatusCode, HeaderMap, Vec<u8>) {
    let response = app.clone().oneshot(request).await.unwrap();
    let (status, headers) = (response.status(), response.headers().clone());
    let body = response
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes()
        .to_vec();
    (status, headers, body)
}

/// The printer's next command past the hub's reading of its stick (owner, 2026-11-24, B5:
/// the folder looked at first; `prefetch` reads a listed file ahead): each SEND_FILE_INFO is
/// answered as Buddy answers it (FILE_INFO, `render.cpp:667-699`), the root as `listing`.
async fn past_the_look(
    app: &Router,
    token: &str,
    state: &str,
    listing: &Value,
) -> (StatusCode, HeaderMap, Vec<u8>) {
    let send = |path: &str, body: String| {
        Request::post(path.to_owned())
            .header("Token", token)
            .body(Body::from(body))
            .unwrap()
    };
    for _ in 0..10 {
        let answer = call(
            app,
            send("/p/telemetry", format!(r#"{{"state":"{state}"}}"#)),
        )
        .await;
        let Ok(command) = serde_json::from_slice::<Value>(&answer.2) else {
            return answer;
        };
        if command["command"] != "SEND_FILE_INFO" {
            return answer;
        }
        let id: u64 = answer.1["command-id"].to_str().unwrap().parse().unwrap();
        let path = command["kwargs"]["path"].as_str().unwrap_or("").to_owned();
        let data = if path == "/usb" {
            listing.clone()
        } else {
            json!({"path": path, "type": "PRINT_FILE", "read_only": false, "size": 1})
        };
        let event = json!({"event": "FILE_INFO", "command_id": id, "state": state, "data": data});
        call(app, send("/p/events", event.to_string())).await;
    }
    panic!("only reads of the stick came");
}

/// Deleting on a MINI's stick as Buddy answers it (9.1.0: "File is being transferred",
/// `marlin_printer.cpp:626`): not while a file is still
/// arriving, shown as being deleted until FILE_CHANGED (which settles the command, as
/// Buddy sends no FINISHED for it), then gone from the listing; a folder is read once
/// however often the page asks meanwhile.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn deleting_on_the_stick(pool: sqlx::PgPool) {
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    let (space, mini, token) = store
        .add_test_machine("prusa/mini", Some("prusa-connect"))
        .await;
    crate::auth::tester_may_operate(&store, &mini).await;
    let report = || {
        Request::post("/p/telemetry")
            .header("Token", &token)
            .body(Body::from(r#"{"state":"IDLE"}"#))
            .unwrap()
    };
    let event = |body: Value| {
        Request::post("/p/events")
            .header("Token", &token)
            .body(Body::from(body.to_string()))
            .unwrap()
    };
    let look = |app: Router| {
        let mini = mini.clone();
        async move {
            let (_, _, body) = call(
                &app,
                Request::get(format!("/api/machines/{mini}/usb?path=/usb"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
            serde_json::from_slice::<Value>(&body).unwrap()
        }
    };
    let delete = |path: &str| {
        Request::post(format!("/machines/{mini}/usb/delete"))
            .header("content-type", "application/x-www-form-urlencoded")
            .header("x-requested-with", "fetch")
            .body(Body::from(format!("path={path}")))
            .unwrap()
    };
    let reads = |s: &Legacy| {
        s.open_path_commands(&mini)
            .iter()
            .filter(|(p, c)| p == "/usb" && c == "SEND_FILE_INFO")
            .count()
    };
    call(&app, report()).await;

    // Asked for the folder twice before it answers: one read queued.
    look(app.clone()).await;
    sqlx::query("UPDATE printer_files SET asked_at = at_unix(0)")
        .execute(&pool)
        .await
        .unwrap();
    look(app.clone()).await;
    assert_eq!(reads(&store.lock().unwrap()), 1, "read once");
    let (_, headers, _) = call(&app, report()).await;
    let read: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
    call(&app, event(json!({"event": "FILE_INFO", "command_id": read, "state": "IDLE", "data": {
        "path": "/usb", "type": "FOLDER", "file_count": 2, "children": [
            {"name": "BENCHY~1.BGC", "display_name": "Benchy.bgcode", "size": 812345, "m_timestamp": 0, "read_only": false, "type": "PRINT_FILE"},
            {"name": "BOX~1.BGC", "display_name": "Box.bgcode", "size": 1000, "m_timestamp": 0, "read_only": true, "type": "PRINT_FILE"}
        ]}})))
    .await;

    // Still arriving: refused here, before the printer is asked.
    let (status, _, body) = call(&app, delete("/usb/BOX~1.BGC")).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(String::from_utf8_lossy(&body).contains("still arriving"));

    // Deleted: shown as being deleted, and not asked twice.
    assert_eq!(
        call(&app, delete("/usb/BENCHY~1.BGC")).await.0,
        StatusCode::NO_CONTENT
    );
    let listed = look(app.clone()).await;
    assert_eq!(listed["data"]["children"][0]["deleting"], true);
    assert_eq!(
        call(&app, delete("/usb/BENCHY~1.BGC")).await.0,
        StatusCode::CONFLICT
    );
    let (_, headers, body) = call(&app, report()).await;
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap(),
        json!({"command": "DELETE_FILE", "kwargs": {"path": "/usb/BENCHY~1.BGC"}})
    );
    let id: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();

    // Buddy answers with FILE_CHANGED only: the command is done and the file is gone.
    call(
        &app,
        event(
            json!({"event": "FILE_CHANGED", "command_id": id, "state": "IDLE",
        "data": {"free_space": 1, "old_path": "/usb/BENCHY~1.BGC", "file": {}}}),
        ),
    )
    .await;
    {
        let m = store.machine(space, &mini).await.unwrap().unwrap();
        let done = m.commands.iter().find(|c| c.id == id as u32).unwrap();
        assert_eq!(done.state, crate::store::CommandState::Finished);
    }
    let listed = look(app.clone()).await;
    let names: Vec<&str> = listed["data"]["children"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| c["name"].as_str())
        .collect();
    assert_eq!(names, vec!["BOX~1.BGC"]);
    // And the next command goes at once, not two minutes later.
    let (status, headers, _) = call(&app, report()).await;
    assert_eq!(status, StatusCode::OK, "the folder read follows");
    let read: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
    call(
        &app,
        event(
            json!({"event": "FILE_INFO", "command_id": read, "state": "IDLE", "data": {
        "path": "/usb", "type": "FOLDER", "file_count": 0, "children": []}}),
        ),
    )
    .await;

    // A command the printer is still carrying out (its id in the telemetry) is taken on,
    // not given up on, and nothing else is sent meanwhile.
    let link = store.link_of(space, &mini).await.unwrap();
    let busy = store
        .lock()
        .unwrap()
        .queue_connect_command(
            link.as_deref(),
            &mini,
            "Home",
            &json!({"command": "SEND_INFO"}),
            false,
        )
        .unwrap();
    let (_, headers, _) = call(&app, report()).await;
    assert_eq!(headers["command-id"].to_str().unwrap(), busy.to_string());
    let running = Request::post("/p/telemetry")
        .header("Token", &token)
        .body(Body::from(format!(
            r#"{{"state":"BUSY","command_id":{busy}}}"#
        )))
        .unwrap();
    assert_eq!(call(&app, running).await.0, StatusCode::NO_CONTENT);
    let m = store.machine(space, &mini).await.unwrap().unwrap();
    let c = m.commands.iter().find(|c| c.id == busy).unwrap();
    assert_eq!(c.state, crate::store::CommandState::Accepted);
}

/// A cutter on the agent (part 13): it registers as `silhouette.cutter`, a cutting plotter; a cut
/// job (`.json`) goes to the agent's `cuts` storage as a Marlin's file does, then `START_PRINT`,
/// and `FINISHED` ends the job done. A `.json` that is no cut job is not kept.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_cutter_on_the_agent_cuts_from_its_storage(pool: sqlx::PgPool) {
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    let (_, headers, _) = call(
        &app,
        Request::post("/p/register")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"sn":"MC00112233445566CC","fingerprint":"fp","printer_type":"silhouette.cutter","firmware":"0.3.0"}"#,
            ))
            .unwrap(),
    )
    .await;
    let code = headers["code"].to_str().unwrap().to_owned();
    let space = store.default_space().await.unwrap().0;
    assert!(store.pair(space, &code).await.unwrap().is_some());
    let (_, headers, _) = call(
        &app,
        Request::get("/p/register")
            .header("Code", &code)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    let token = headers["token"].to_str().unwrap().to_owned();
    let cutter = store.machines(space).await.unwrap()[0].clone();
    assert_eq!(
        (cutter.name.as_str(), cutter.kind),
        (
            "Silhouette cutter 66CC",
            maker_connect_protocol::MachineKind::Cutter
        )
    );
    let id = cutter.id.clone();
    crate::auth::tester_may_operate(&store, &id).await;
    let report = |state: &str| {
        Request::post("/p/telemetry")
            .header("Token", &token)
            .body(Body::from(format!(r#"{{"state":"{state}"}}"#)))
            .unwrap()
    };
    let event = |body: Value| {
        Request::post("/p/events")
            .header("Token", &token)
            .body(Body::from(body.to_string()))
            .unwrap()
    };
    call(&app, report("IDLE")).await;
    // Its INFO names the type (`type`, as the SDK's `get_info`), and the model (part 13).
    call(&app, event(json!({"event": "INFO", "state": "IDLE", "data": {"type": "silhouette.cutter", "sn": "MC00112233445566CC", "firmware": "0.3.0", "firmware_info": {"MODEL": "Silhouette_Portrait4"}}}))).await;
    assert!(crate::prusa_connect::cutter_agent(
        &store.machine(space, &id).await.unwrap().unwrap()
    ));

    let (status, _, _) = call(
        &app,
        Request::post("/api/files?name=other.json")
            .body(Body::from(r#"{"a": 1}"#))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // As our Inkscape extension sends it (`crates/silhouette/inkscape`, `send_to_hub`): an API
    // token of the space, the job into Files, then onto the cutter.
    let tester = crate::auth::TESTER.with(|t| t.get());
    let api = store
        .create_token(space, tester, "Inkscape", crate::access::Role::Member)
        .await
        .unwrap();
    let bearer = format!("Bearer {api}");
    let by_token = crate::app(store.clone());
    let job_file = br#"{"setup": {"media": 300}, "plot": {"pathlist": []}}"#.to_vec();
    let (status, _, body) = call(
        &by_token,
        Request::post("/api/files?name=Sticker.json")
            .header("authorization", &bearer)
            .header("content-type", "application/json")
            .body(Body::from(job_file.clone()))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let file = serde_json::from_slice::<Value>(&body).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (status, _, body) = call(
        &by_token,
        Request::post(format!("/files/{file}/print"))
            .header("authorization", &bearer)
            .header("content-type", "application/x-www-form-urlencoded")
            .header("x-requested-with", "inkscape")
            .body(Body::from(format!("machine={id}")))
            .unwrap(),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "{}",
        String::from_utf8_lossy(&body)
    );
    let (_, headers, body) = call(&app, report("IDLE")).await;
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap(),
        json!({"command": "START_CONNECT_DOWNLOAD", "kwargs": {
            "path": "/cuts/Sticker.json", "team_id": space, "hash": file, "printing": false,
        }})
    );
    let download_id: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
    let (status, _, bytes) = call(
        &app,
        Request::get(format!("/p/teams/{space}/files/{file}/raw"))
            .header("Token", &token)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!((status, bytes), (StatusCode::OK, job_file));
    call(&app, event(json!({"event": "TRANSFER_FINISHED", "state": "IDLE", "data": {"start_cmd_id": download_id}}))).await;
    let (_, headers, body) = call(&app, report("IDLE")).await;
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap(),
        json!({"command": "START_PRINT", "kwargs": {"path": "/cuts/Sticker.json"}})
    );
    let cut_id: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
    call(
        &app,
        event(json!({"event": "FINISHED", "state": "PRINTING", "command_id": cut_id})),
    )
    .await;
    let job = || async { store.machine(space, &id).await.unwrap().unwrap().job };
    let job_id = job().await.unwrap().id;
    call(&app, report("PRINTING")).await;
    call(&app, report("FINISHED")).await;
    assert!(job().await.is_none(), "ended");
    assert_eq!(
        store.job(space, job_id).await.unwrap().unwrap().state,
        JobState::Finished
    );
}

/// A Marlin printer on the agent (`docs/design/prusa-sdk-extension.md`, part 9): it registers
/// as `marlin.fdm`, is named a Marlin printer with no profile, and a job's file goes to the
/// agent's `gcodes` storage by the SDK's `START_CONNECT_DOWNLOAD` (`printing` off), fetched
/// with its token; then `START_PRINT`, and the job follows the printer's state.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_marlin_on_the_agent_prints_from_its_storage(pool: sqlx::PgPool) {
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    let (status, headers, _) = call(
        &app,
        Request::post("/p/register")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"sn":"MC00112233445566AA","fingerprint":"fp","printer_type":"marlin.fdm","firmware":"0.3.0"}"#,
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let code = headers["code"].to_str().unwrap().to_owned();
    let space = store.default_space().await.unwrap().0;
    assert!(store.pair(space, &code).await.unwrap().is_some());
    let (_, headers, _) = call(
        &app,
        Request::get("/p/register")
            .header("Code", &code)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    let token = headers["token"].to_str().unwrap().to_owned();
    let printer = store.machines(space).await.unwrap()[0].clone();
    assert_eq!(
        (
            printer.name.as_str(),
            printer.kind,
            printer.profile.as_deref()
        ),
        (
            "Marlin printer 66AA",
            maker_connect_protocol::MachineKind::Fdm,
            None
        )
    );
    assert!(printer.agent_version.starts_with("Maker Connect agent"));
    assert!(crate::prusa_connect::marlin_agent(&printer));
    let id = printer.id.clone();
    crate::auth::tester_may_operate(&store, &id).await;
    let report = |state: &str| {
        Request::post("/p/telemetry")
            .header("Token", &token)
            .body(Body::from(format!(r#"{{"state":"{state}"}}"#)))
            .unwrap()
    };
    let event = |body: Value| {
        Request::post("/p/events")
            .header("Token", &token)
            .body(Body::from(body.to_string()))
            .unwrap()
    };
    call(
        &app,
        Request::post("/p/telemetry")
            .header("Token", &token)
            .header("User-Agent-Version", "v0.3.0")
            .body(Body::from(r#"{"state":"IDLE"}"#))
            .unwrap(),
    )
    .await;
    // The version it sends is the agent's, not a Prusa firmware's.
    assert_eq!(
        store
            .machine(space, &id)
            .await
            .unwrap()
            .unwrap()
            .telemetry
            .and_then(|t| t.firmware)
            .as_deref(),
        Some("Maker Connect agent v0.3.0")
    );
    // Its INFO names the type as the SDK's `get_info` does (`type`): still a Marlin.
    call(&app, event(json!({"event": "INFO", "state": "IDLE", "data": {"type": "marlin.fdm", "sn": "MC00112233445566AA", "firmware": "0.3.0"}}))).await;
    assert!(crate::prusa_connect::marlin_agent(
        &store.machine(space, &id).await.unwrap().unwrap()
    ));

    let gcode = b"G28\nG1 X10 Y10\n".to_vec();
    let (status, _, body) = call(
        &app,
        Request::post("/api/files?name=Big%20part.gcode")
            .body(Body::from(gcode.clone()))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let file = serde_json::from_slice::<Value>(&body).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (status, _, body) = call(
        &app,
        Request::post(format!("/files/{file}/print"))
            .header("content-type", "application/x-www-form-urlencoded")
            .header("x-requested-with", "fetch")
            .body(Body::from(format!("machine={id}")))
            .unwrap(),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "{}",
        String::from_utf8_lossy(&body)
    );
    let (_, headers, body) = call(&app, report("IDLE")).await;
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap(),
        json!({"command": "START_CONNECT_DOWNLOAD", "kwargs": {
            "path": "/gcodes/Big_part.gcode", "team_id": space, "hash": file, "printing": false,
        }})
    );
    let download_id: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
    // Fetched as the SDK fetches it, with the printer's token.
    let (status, _, bytes) = call(
        &app,
        Request::get(format!("/p/teams/{space}/files/{file}/raw"))
            .header("Token", &token)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!((status, bytes), (StatusCode::OK, gcode));

    call(&app, event(json!({"event": "TRANSFER_FINISHED", "state": "IDLE", "data": {"start_cmd_id": download_id}}))).await;
    let (_, headers, body) = call(&app, report("IDLE")).await;
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap(),
        json!({"command": "START_PRINT", "kwargs": {"path": "/gcodes/Big_part.gcode"}})
    );
    let print_id: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
    call(
        &app,
        event(json!({"event": "FINISHED", "state": "PRINTING", "command_id": print_id})),
    )
    .await;
    let job = || async { store.machine(space, &id).await.unwrap().unwrap().job };
    let job_id = job().await.unwrap().id;
    call(&app, report("PRINTING")).await;
    assert_eq!(job().await.unwrap().state, JobState::Printing);
    call(&app, report("FINISHED")).await;
    assert!(job().await.is_none(), "ended");
    assert_eq!(
        store.job(space, job_id).await.unwrap().unwrap().state,
        JobState::Finished
    );

    // Its page (docs/design/ui.md, "A Marlin printer on the agent"): through the agent,
    // its storage in Files, Mesh bed leveling in Controls.
    let (status, _, page) = call(
        &app,
        Request::get(format!("/machines/{id}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    let page = String::from_utf8_lossy(&page);
    assert_eq!(status, StatusCode::OK);
    for shown in [
        "Maker Connect agent",
        r#"data-usb-root="/gcodes""#,
        "agent's storage",
        crate::devices::legacy_gcode::MESH_BED_LEVELING.0,
    ] {
        assert!(page.contains(shown), "{shown}");
    }
    for not in [
        "Built-in Prusa Connect",
        "Its own firmware",
        "data-usb-crumbs>USB stick",
    ] {
        assert!(!page.contains(not), "{not}");
    }

    // Speed, flow and the targets as the SDK's SET_VALUE, not G-code.
    for (form, kwargs) in [
        ("action=set-speed&speed=150", json!({"speed": 150})),
        ("action=set-flow&flow=95", json!({"flow": 95})),
        (
            "action=set-nozzle&nozzle=212.6",
            json!({"nozzle_temperature": 213}),
        ),
        ("action=set-bed&bed=0", json!({"bed_temperature": 0})),
    ] {
        let (status, _, body) = call(
            &app,
            Request::post(format!("/machines/{id}/command"))
                .header("content-type", "application/x-www-form-urlencoded")
                .header("x-requested-with", "fetch")
                .body(Body::from(form))
                .unwrap(),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::NO_CONTENT,
            "{form}: {}",
            String::from_utf8_lossy(&body)
        );
        let (_, headers, body) = call(&app, report("IDLE")).await;
        assert_eq!(
            serde_json::from_slice::<Value>(&body).unwrap(),
            json!({"command": "SET_VALUE", "kwargs": kwargs}),
            "{form}"
        );
        let cmd: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
        call(
            &app,
            event(json!({"event": "FINISHED", "state": "IDLE", "command_id": cmd})),
        )
        .await;
    }

    // Its model by its M115 name in INFO (extension part 9, `firmware_info`): a custom
    // build (the owner's Crearibo) and an old Creality's (OctoPrint's test, comm.rs) find
    // none; a model's own name finds its profile; a profile the space chose stays.
    let info = |name: &str| {
        event(json!({"event": "INFO", "state": "IDLE", "data": {
            "type": "marlin.fdm", "sn": "MC00112233445566AA", "firmware_info": {"MACHINE_TYPE": name}}}))
    };
    let profile = || async { store.machine(space, &id).await.unwrap().unwrap().profile };
    for none in ["Crearibo CR10", "www.cxsw3d.com"] {
        call(&app, info(none)).await;
        assert_eq!(profile().await, None, "{none}");
    }
    call(&app, info("Ender-5 Pro")).await;
    assert_eq!(profile().await.as_deref(), Some("creality/ender-5-pro"));
    assert!(
        store
            .set_profile(space, &id, Some("creality/cr-10"))
            .await
            .unwrap()
    );
    call(&app, info("Ender-5 Pro")).await;
    assert_eq!(profile().await.as_deref(), Some("creality/cr-10"));

    // Its Cap lines (part 9, `firmware_capabilities`): the bed mesh and Probe bed only when
    // it says it keeps a mesh and measures (ui.md "Bed level").
    let machine = || async { store.machine(space, &id).await.unwrap().unwrap() };
    let page = |m: &crate::store::Machine| crate::pages::machine_page::settings(m, &[], false);
    assert!(crate::probe_gcode(&machine().await).is_err());
    // Its caps not told yet: no "Last read" (nothing says it does not report).
    assert!(!crate::pages::machine_page::reads_position(
        &machine().await
    ));
    assert!(!crate::pages::machine_page::shows_bed_mesh(
        &machine().await
    ));
    call(&app, event(json!({"event": "INFO", "state": "IDLE", "data": {
        "type": "marlin.fdm", "sn": "MC00112233445566AA", "firmware": "Marlin 2.0.9.3",
        "firmware_info": {"MACHINE_TYPE": "AtomX MK3", "EXTRUDER_COUNT": "1"},
        "firmware_capabilities": {"AUTOLEVEL": true, "LEVELING_DATA": true, "AUTOREPORT_POS": false, "EEPROM": false}}})))
    .await;
    let m = machine().await;
    assert!(crate::pages::machine_page::shows_bed_mesh(&m));
    // Built without AUTO_REPORT_POSITION: X, Y and Z are its last M114's, read on a press.
    assert!(crate::pages::machine_page::reads_position(&m));
    assert_eq!(
        crate::devices::legacy_gcode::action("read-position"),
        Some(("Read position", "M114"))
    );
    assert_eq!(
        crate::probe_gcode(&m).map(|(_, gcode)| gcode),
        Ok("G28\nG29\nM420 V")
    );
    let page = page(&m);
    assert!(!page.contains("<dt>Serial number</dt>"), "{page}");
    for told in [
        "<dt>Firmware</dt><dd>Marlin 2.0.9.3</dd>",
        "<dt>MACHINE_TYPE</dt><dd>AtomX MK3</dd>",
        "<dt>Supports</dt><dd>AUTOLEVEL, LEVELING_DATA</dd>",
        "<dt>Does not support</dt><dd>AUTOREPORT_POS, EEPROM</dd>",
        // the agent's `sn` with the connection, not as the printer's
        "<dt>Serial (made by the agent)</dt><dd>MC00112233445566AA</dd>",
    ] {
        assert!(page.contains(told), "{told}");
    }
    // No profile of that name (the space chose none): one from its firmware, as a laser's
    // from its controller; no `area:` line, so no bed size.
    assert!(store.set_profile(space, &id, None).await.unwrap());
    let m = machine().await;
    assert_eq!(m.profile, None);
    let page = crate::pages::machine_page::settings(&m, &[], false);
    for shown in [
        "<b> AtomX MK3</b>",
        "From its firmware (M115)",
        "<dt>Extruders</dt><dd>1</dd>",
    ] {
        assert!(page.contains(shown), "{shown}: {page}");
    }
    assert!(!page.contains("0 × 0"));
    assert!(page.contains(r#"action="{id}/bed""#.replace("{id}", &m.id).as_str()));
    // #152: built with M115_GEOMETRY_REPORT, its `area:` line says the bed (`work`).
    call(&app, event(json!({"event": "INFO", "state": "IDLE", "data": {
        "type": "marlin.fdm", "sn": "MC00112233445566AA", "firmware": "Marlin 2.0.9.3",
        "firmware_info": {"MACHINE_TYPE": "AtomX MK3", "EXTRUDER_COUNT": "1"},
        "firmware_area": {"full": {"min": {"x": -4.0, "y": -26.0, "z": 0.0}, "max": {"x": 112.0, "y": 112.0, "z": 180.0}},
                          "work": {"min": {"x": 0.0, "y": 0.0, "z": 0.0}, "max": {"x": 110.0, "y": 110.0, "z": 180.0}}}}})))
    .await;
    let page = crate::pages::machine_page::settings(&machine().await, &[], false);
    assert!(page.contains("110 × 110 × 180 mm"), "{page}");
    // Its bed as the space says it: the profile from its firmware has it then, whatever M115 said.
    assert!(
        store
            .set_bed_mm(space, &id, Some([235.0, 235.0, 250.0]))
            .await
            .unwrap()
    );
    let page = crate::pages::machine_page::settings(&machine().await, &[], false);
    assert!(page.contains("235 × 235 × 250 mm"), "{page}");
}

/// #153 (seen on .67, 2026-11-21): the agent took START_PRINT, its port then refused the
/// file, and the printer stayed IDLE with the transfer at `starting`. Stop then: the job
/// ends as Stopped and holds the machine no longer.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_stop_before_the_print_started_ends_the_job(pool: sqlx::PgPool) {
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    let (_, headers, _) = call(
        &app,
        Request::post("/p/register")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"sn":"MC00112233445566AA","fingerprint":"fp","printer_type":"marlin.fdm","firmware":"0.3.0"}"#,
            ))
            .unwrap(),
    )
    .await;
    let code = headers["code"].to_str().unwrap().to_owned();
    let space = store.default_space().await.unwrap().0;
    store.pair(space, &code).await.unwrap();
    let (_, headers, _) = call(
        &app,
        Request::get("/p/register")
            .header("Code", &code)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    let token = headers["token"].to_str().unwrap().to_owned();
    let id = store.machines(space).await.unwrap()[0].id.clone();
    crate::auth::tester_may_operate(&store, &id).await;
    let report = |state: &str| {
        Request::post("/p/telemetry")
            .header("Token", &token)
            .body(Body::from(format!(r#"{{"state":"{state}"}}"#)))
            .unwrap()
    };
    let form = |path: String, body: String| {
        Request::post(path)
            .header("content-type", "application/x-www-form-urlencoded")
            .header("x-requested-with", "fetch")
            .body(Body::from(body))
            .unwrap()
    };
    call(&app, report("IDLE")).await;
    let (status, _, body) = call(
        &app,
        Request::post("/api/files?name=part.gcode")
            .body(Body::from("G28\n"))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let file = serde_json::from_slice::<Value>(&body).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (status, _, _) = call(
        &app,
        form(format!("/files/{file}/print"), format!("machine={id}")),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, headers, _) = call(&app, report("IDLE")).await;
    let download: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
    call(
        &app,
        Request::post("/p/events")
            .header("Token", &token)
            .body(Body::from(
                json!({"event": "TRANSFER_FINISHED", "state": "IDLE", "data": {"start_cmd_id": download}})
                    .to_string(),
            ))
            .unwrap(),
    )
    .await;
    let (_, _, body) = call(&app, report("IDLE")).await;
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap()["command"],
        json!("START_PRINT")
    );
    let job = || async { store.machine(space, &id).await.unwrap().unwrap().job };
    let job_id = job().await.unwrap().id;
    // The agent answered FINISHED, the printer stays IDLE: still waiting for it to start.
    call(&app, report("IDLE")).await;
    assert_eq!(job().await.unwrap().state, JobState::Printing);
    let (status, _, _) = call(
        &app,
        form(format!("/machines/{id}/job"), "action=stop".into()),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    call(&app, report("IDLE")).await;
    assert_eq!(
        store.job(space, job_id).await.unwrap().unwrap().state,
        JobState::Stopped
    );
    assert!(job().await.is_none(), "it holds the machine no longer");
}

/// #153: a printer that refuses the print it was told to start (REJECTED to START_PRINT, the
/// transfer at `starting`): the job fails with the printer's reason, the machine holds no job.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_rejected_start_print_fails_its_job(pool: sqlx::PgPool) {
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    let (_, headers, _) = call(
        &app,
        Request::post("/p/register")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"sn":"MC00112233445566AB","fingerprint":"fp","printer_type":"marlin.fdm","firmware":"0.3.0"}"#,
            ))
            .unwrap(),
    )
    .await;
    let code = headers["code"].to_str().unwrap().to_owned();
    let space = store.default_space().await.unwrap().0;
    store.pair(space, &code).await.unwrap();
    let (_, headers, _) = call(
        &app,
        Request::get("/p/register")
            .header("Code", &code)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    let token = headers["token"].to_str().unwrap().to_owned();
    let id = store.machines(space).await.unwrap()[0].id.clone();
    crate::auth::tester_may_operate(&store, &id).await;
    let report = |state: &str| {
        Request::post("/p/telemetry")
            .header("Token", &token)
            .body(Body::from(format!(r#"{{"state":"{state}"}}"#)))
            .unwrap()
    };
    let form = |path: String, body: String| {
        Request::post(path)
            .header("content-type", "application/x-www-form-urlencoded")
            .header("x-requested-with", "fetch")
            .body(Body::from(body))
            .unwrap()
    };
    call(&app, report("IDLE")).await;
    let (status, _, body) = call(
        &app,
        Request::post("/api/files?name=part.gcode")
            .body(Body::from("G28\n"))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let file = serde_json::from_slice::<Value>(&body).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (status, _, _) = call(
        &app,
        form(format!("/files/{file}/print"), format!("machine={id}")),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, headers, _) = call(&app, report("IDLE")).await;
    let download: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
    call(
        &app,
        Request::post("/p/events")
            .header("Token", &token)
            .body(Body::from(
                json!({"event": "TRANSFER_FINISHED", "state": "IDLE", "data": {"start_cmd_id": download}})
                    .to_string(),
            ))
            .unwrap(),
    )
    .await;
    let (_, headers, body) = call(&app, report("IDLE")).await;
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap()["command"],
        json!("START_PRINT")
    );
    let start: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
    // The printer refuses to start the print: its job fails, with the printer's reason.
    call(
        &app,
        Request::post("/p/events")
            .header("Token", &token)
            .body(Body::from(
                json!({"event": "REJECTED", "command_id": start, "reason": "No file", "state": "IDLE"})
                    .to_string(),
            ))
            .unwrap(),
    )
    .await;
    let job: (String, Option<String>) =
        sqlx::query_as("SELECT state, reason FROM jobs WHERE file_id = $1")
            .bind(&file)
            .fetch_one(store.pg().admin_in_tests())
            .await
            .unwrap();
    assert_eq!(job, ("failed".to_owned(), Some("No file".to_owned())));
    let job = store.machine(space, &id).await.unwrap().unwrap().job;
    assert!(job.is_none(), "it holds the machine no longer");
}

/// A Marlin printer's SD card (#274): the storage the SDK's MEDIUM_INSERTED carries is
/// one more on its Files tab, read only (listed, nothing made, sent or deleted there), and
/// gone with MEDIUM_EJECTED (`files.py:398-419`).
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_marlin_sd_card_is_a_storage_of_its_own(pool: sqlx::PgPool) {
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    let (_, headers, _) = call(
        &app,
        Request::post("/p/register")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"sn":"MC00112233445566AA","fingerprint":"fp","printer_type":"marlin.fdm","firmware":"0.3.0"}"#,
            ))
            .unwrap(),
    )
    .await;
    let code = headers["code"].to_str().unwrap().to_owned();
    let space = store.default_space().await.unwrap().0;
    store.pair(space, &code).await.unwrap();
    let (_, headers, _) = call(
        &app,
        Request::get("/p/register")
            .header("Code", &code)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    let token = headers["token"].to_str().unwrap().to_owned();
    let id = store.machines(space).await.unwrap()[0].id.clone();
    crate::auth::tester_may_operate(&store, &id).await;
    let event = |body: Value| {
        Request::post("/p/events")
            .header("Token", &token)
            .body(Body::from(body.to_string()))
            .unwrap()
    };
    let local = json!({"mountpoint": "/gcodes", "name": "gcodes", "type": "LOCAL",
        "read_only": false, "free_space": 1000});
    // As the SDK sends PrusaLink's card: no `read_only` (no path on the disk,
    // `files.py:322-323`); its tree's root says it.
    let sd = json!({"mountpoint": "/SD Card", "name": "SD Card", "type": "SD_CARD",
        "is_sfn": false});
    // Its INFO, sent before the card was there: only its own storage.
    let (status, _, _) = call(
        &app,
        event(json!({"event": "INFO", "state": "IDLE", "data": {
        "type": "marlin.fdm", "sn": "MC00112233445566AA", "storages": [local]}})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let storages = || async { storages_of(&store.machine(space, &id).await.unwrap().unwrap()) };
    let gcodes = Root {
        path: "/gcodes".into(),
        read_only: false,
    };
    let card = Root {
        path: "/SD Card".into(),
        read_only: false,
    };
    assert_eq!(storages().await, vec![gcodes.clone()]);

    let (status, _, _) = call(
        &app,
        event(json!({"event": "MEDIUM_INSERTED", "state": "IDLE", "data": sd})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(storages().await, vec![gcodes.clone(), card.clone()]);
    // Inserted again (comm mounts it again): still one.
    call(
        &app,
        event(json!({"event": "MEDIUM_INSERTED", "state": "IDLE", "data": sd})),
    )
    .await;
    assert_eq!(storages().await, vec![gcodes.clone(), card.clone()]);

    // The card's root as the agent lists it (`sd_card.rs` `get_root`): read only.
    let (status, _, _) = call(
        &app,
        event(json!({"event": "FILE_INFO", "state": "IDLE", "data": {
            "path": "/SD Card", "type": "FOLDER", "read_only": true, "children": []}})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    // The tab: both storages, the card's folder read only.
    let (status, _, body) = call(
        &app,
        Request::get(format!("/api/machines/{id}/usb?path=%2FSD%20Card%2FPARTS"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    let look = serde_json::from_slice::<Value>(&body).unwrap();
    assert_eq!(look["path"], "/SD Card/PARTS");
    assert_eq!(look["read_only"], true);
    assert_eq!(
        look["storages"],
        json!([{"path": "/gcodes", "read_only": false}, {"path": "/SD Card", "read_only": false}])
    );
    // Nothing deleted, made or sent there.
    for (what, form) in [
        ("delete", "path=%2FSD%20Card%2FA.GCO"),
        ("folder", "path=%2FSD%20Card&name=New"),
    ] {
        let (status, _, body) = call(
            &app,
            Request::post(format!("/machines/{id}/usb/{what}"))
                .header("content-type", "application/x-www-form-urlencoded")
                .header("x-requested-with", "fetch")
                .body(Body::from(form))
                .unwrap(),
        )
        .await;
        assert_eq!(
            (status, String::from_utf8_lossy(&body).as_ref()),
            (StatusCode::CONFLICT, "SD Card is read only"),
            "{what}"
        );
    }
    // Its own storage as before.
    let (status, _, body) = call(
        &app,
        Request::get(format!("/api/machines/{id}/usb"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let look = serde_json::from_slice::<Value>(&body).unwrap();
    assert_eq!(
        (look["path"].as_str(), look["read_only"].as_bool()),
        (Some("/gcodes"), Some(false))
    );

    // Taken out.
    let (status, _, _) = call(
        &app,
        event(json!({"event": "MEDIUM_EJECTED", "state": "IDLE",
            "data": {"mountpoint": "/SD Card"}})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(storages().await, vec![gcodes]);
}

/// What a Marlin printer answered a G-code reaches the terminal: `gcode_output` in its
/// `FINISHED` (extension part 9, `gcode.output`) is the command's output.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_marlin_answer_reaches_the_terminal(pool: sqlx::PgPool) {
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    let (_, headers, _) = call(
        &app,
        Request::post("/p/register")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"sn":"MC00112233445566AA","fingerprint":"fp","printer_type":"marlin.fdm","firmware":"0.3.0"}"#,
            ))
            .unwrap(),
    )
    .await;
    let code = headers["code"].to_str().unwrap().to_owned();
    let space = store.default_space().await.unwrap().0;
    store.pair(space, &code).await.unwrap();
    let (_, headers, _) = call(
        &app,
        Request::get("/p/register")
            .header("Code", &code)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    let token = headers["token"].to_str().unwrap().to_owned();
    let id = store.machines(space).await.unwrap()[0].id.clone();
    let link = store.link_of(space, &id).await.unwrap();
    let command = store
        .lock()
        .unwrap()
        .queue_command(link.as_deref(), &id, "Terminal", "M115")
        .unwrap();
    let (_, headers, _) = call(
        &app,
        Request::post("/p/telemetry")
            .header("Token", &token)
            .body(Body::from(r#"{"state":"IDLE"}"#))
            .unwrap(),
    )
    .await;
    assert_eq!(headers["command-id"], command.to_string().as_str());
    let answer = [
        "FIRMWARE_NAME:Marlin 2.0.9.3 (Nov 21 2026) MACHINE_TYPE:AtomX MK3",
        "Cap:EEPROM:1",
        "ok",
    ];
    let finished = Request::post("/p/events")
        .header("Token", &token)
        .body(Body::from(
            json!({"event": "FINISHED", "command_id": command, "state": "IDLE",
                "data": {"gcode_output": answer}})
            .to_string(),
        ))
        .unwrap();
    assert_eq!(call(&app, finished).await.0, StatusCode::NO_CONTENT);
    let machine = store.machine(space, &id).await.unwrap().unwrap();
    let done = machine.commands.iter().find(|c| c.id == command).unwrap();
    assert_eq!(done.state, crate::store::CommandState::Finished);
    assert_eq!(done.output, answer);
    // A G-code's answer fills no mesh (a `M420 V` typed in the terminal neither, as in
    // OctoPrint); Probe bed's does: its lines through BedLevelVisualizer (#107).
    assert!(machine.mesh.is_none());
    let probe = store
        .lock()
        .unwrap()
        .queue_command(
            link.as_deref(),
            &id,
            crate::devices::legacy_gcode::PROBE_LABEL,
            "G28\nG29\nM420 V",
        )
        .unwrap();
    let (_, headers, _) = call(
        &app,
        Request::post("/p/telemetry")
            .header("Token", &token)
            .body(Body::from(r#"{"state":"IDLE"}"#))
            .unwrap(),
    )
    .await;
    assert_eq!(headers["command-id"], probe.to_string().as_str());
    let answer = [
        "ok",
        "Bilinear Leveling Grid:",
        "      0      1      2      3",
        " 0 +0.648 +0.151 +0.232 +0.080",
        " 1 +0.629 +0.210 +0.250 +0.131",
        " 2 +0.631 +0.184 +0.142 -0.049",
        " 3 +0.725 +0.085 -0.133 -0.336",
        "ok",
        "echo:Bed Leveling ON",
        "ok",
    ];
    let finished = Request::post("/p/events")
        .header("Token", &token)
        .body(Body::from(
            json!({"event": "FINISHED", "command_id": probe, "state": "IDLE",
                "data": {"gcode_output": answer}})
            .to_string(),
        ))
        .unwrap();
    assert_eq!(call(&app, finished).await.0, StatusCode::NO_CONTENT);
    let mesh = store
        .machine(space, &id)
        .await
        .unwrap()
        .unwrap()
        .mesh
        .unwrap();
    assert_eq!(
        mesh.rows,
        vec![
            vec![Some(0.648), Some(0.151), Some(0.232), Some(0.080)],
            vec![Some(0.629), Some(0.210), Some(0.250), Some(0.131)],
            vec![Some(0.631), Some(0.184), Some(0.142), Some(-0.049)],
            vec![Some(0.725), Some(0.085), Some(-0.133), Some(-0.336)],
        ]
    );
}

/// A MINI, as it talks: its stick looked through (with a file's picture), a file
/// printed from it, and a file of the space sent to it (its two segments served by
/// `segment`, called directly), printed, and its job followed to the end.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_mini_and_its_usb_stick(pool: sqlx::PgPool) {
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    // A MINI registered and in the space.
    let (space, mini, token) = store
        .add_test_machine("prusa/mini", Some("prusa-connect"))
        .await;
    crate::auth::tester_may_operate(&store, &mini).await;
    let report = |state: &str| {
        Request::post("/p/telemetry")
            .header("Token", &token)
            .body(Body::from(format!(r#"{{"state":"{state}"}}"#)))
            .unwrap()
    };
    let event = |body: Value| {
        Request::post("/p/events")
            .header("Token", &token)
            .body(Body::from(body.to_string()))
            .unwrap()
    };
    let get = |path: String| Request::get(path).body(Body::empty()).unwrap();
    let post = |path: String, form: String| {
        Request::post(path)
            .header("content-type", "application/x-www-form-urlencoded")
            .header("x-requested-with", "fetch")
            .body(Body::from(form))
            .unwrap()
    };
    call(&app, report("IDLE")).await;

    // Looking at the stick asks the printer; its answer comes as the next telemetry's.
    let (_, _, body) = call(&app, get(format!("/api/machines/{mini}/usb?path=/usb"))).await;
    let look: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        (look["asking"].as_bool(), look["data"].is_null()),
        (Some(true), true)
    );
    let (status, headers, body) = call(&app, report("IDLE")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["content-type"], "application/json");
    let command: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        command,
        json!({"command": "SEND_FILE_INFO", "kwargs": {"path": "/usb"}})
    );
    let id: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
    // Not again while the answer is on its way.
    call(&app, get(format!("/api/machines/{mini}/usb?path=/usb"))).await;
    assert_eq!(call(&app, report("IDLE")).await.0, StatusCode::NO_CONTENT);
    let listing = json!({"event": "FILE_INFO", "command_id": id, "state": "IDLE", "data": {
    "path": "/usb", "type": "FOLDER", "read_only": false, "display_name": "usb", "file_count": 2,
    "children": [
        {"name": "BENCHY~1.BGC", "display_name": "Benchy 0.2mm PLA.bgcode", "size": 812345, "m_timestamp": 1730000000, "read_only": false, "type": "PRINT_FILE"},
        {"name": "PARTS", "display_name": "parts", "size": 0, "m_timestamp": 0, "read_only": false, "type": "FOLDER"}
    ]}});
    assert_eq!(call(&app, event(listing)).await.0, StatusCode::NO_CONTENT);
    // Its printable file is read ahead, in the background (not listed with someone's commands).
    {
        let m = store.machine(space, &mini).await.unwrap().unwrap();
        assert!(
            m.commands.iter().all(|c| !c.label.contains("BENCHY")),
            "background: not listed"
        );
        let (_, asked) = store
            .printer_file(space, &mini, "/usb/BENCHY~1.BGC")
            .await
            .unwrap();
        assert!(asked.is_some(), "asked ahead");
    }
    let (_, _, body) = call(&app, get(format!("/api/machines/{mini}/usb?path=/usb"))).await;
    let look: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        look["data"]["children"][0]["display_name"],
        "Benchy 0.2mm PLA.bgcode"
    );
    // A listed file's time as the printer gave it (render.cpp:1269), for the page to show
    // (machine.js: `date(c.m_timestamp)`).
    assert_eq!(look["data"]["children"][0]["m_timestamp"], 1730000000);
    assert_eq!(look["asking"], false, "fresh: not asked again");
    // A file's picture.
    let png = {
        let mut l = maker_connect_label::Label::blank(20, 20);
        l.set(1, 1, true);
        l.to_png()
    };
    let file_info = json!({"event": "FILE_INFO", "state": "IDLE", "data": {
        "path": "/usb/BENCHY~1.BGC", "preview": base64::engine::general_purpose::STANDARD.encode(&png),
        "filament_type": "PLA", "estimated printing time (normal mode)": "1h 12m 3s",
        "layer_height": 0.2,
        "size": 812345, "type": "PRINT_FILE", "display_name": "Benchy 0.2mm PLA.bgcode"}});
    call(&app, event(file_info)).await;
    let (_, _, body) = call(
        &app,
        get(format!("/api/machines/{mini}/usb?path=/usb/BENCHY~1.BGC")),
    )
    .await;
    let look: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        (
            look["data"]["picture"].as_bool(),
            look["data"]["material"].as_str()
        ),
        (Some(true), Some("PLA"))
    );
    assert_eq!(look["data"]["time"], "1h 12m 3s");
    // The layer height from the G-code metadata (`render.cpp:941`), shown by the hub (D8).
    assert_eq!(look["data"]["layer_mm"], "0.2");
    // The folder's listing carries it too, and nothing is still to come.
    let (_, _, body) = call(&app, get(format!("/api/machines/{mini}/usb?path=/usb"))).await;
    let folder: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(folder["data"]["children"][0]["details"]["picture"], true);
    assert_eq!(folder["pending"], 0);
    assert!(
        look["data"].get("preview").is_none(),
        "the picture comes on its own"
    );
    let (status, _, picture) = call(
        &app,
        get(format!(
            "/machines/{mini}/usb/preview?path=/usb/BENCHY~1.BGC"
        )),
    )
    .await;
    assert_eq!((status, &picture[..4]), (StatusCode::OK, &b"\x89PNG"[..]));

    // Printed from the stick.
    assert_eq!(
        call(
            &app,
            post(
                format!("/machines/{mini}/usb/print"),
                "path=/usb/BENCHY~1.BGC".into()
            )
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    let (_, headers, body) = call(&app, report("IDLE")).await;
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap(),
        json!({"command": "START_PRINT", "kwargs": {"path": "/usb/BENCHY~1.BGC"}})
    );
    // (It says no: the stick was taken out meanwhile. One command at a time, so it answers.)
    let print_id: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
    call(&app, event(json!({"event": "REJECTED", "command_id": print_id, "reason": "File not found", "state": "IDLE"}))).await;
    // Nothing outside the stick.
    assert_eq!(
        call(
            &app,
            post(
                format!("/machines/{mini}/usb/delete"),
                "path=/usb/../etc".into()
            )
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );

    // A file of the space, printed on it: to the stick first.
    let gcode: Vec<u8> = (0..1000u32)
        .flat_map(|i| format!("G1 X{} Y{}\n", i % 180, i % 170).into_bytes())
        .collect();
    let (status, _, body) = call(
        &app,
        Request::post("/api/files?name=Big%20part.gcode")
            .body(Body::from(gcode.clone()))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let file = serde_json::from_slice::<Value>(&body).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (status, _, body) = call(
        &app,
        post(format!("/files/{file}/print"), format!("machine={mini}")),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "{}",
        String::from_utf8_lossy(&body)
    );
    // The stick looked at first (B5): listed without the file.
    let empty = json!({"path": "/usb", "type": "FOLDER", "read_only": false, "children": []});
    let (status, headers, body) = past_the_look(&app, &token, "IDLE", &empty).await;
    assert_eq!(status, StatusCode::OK);
    let download: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        download,
        json!({"command": "START_CONNECT_DOWNLOAD", "kwargs": {"path": "/usb/Big_part.gcode",
            "orig_size": gcode.len(), "team_id": space, "hash": file}})
    );
    let download_id: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
    // The segments as Buddy asks for them (`segment` called directly, not through the
    // socket): the first names the file, the next only its file_id; each comes back as
    // T frames of the chunk it asked for.
    use crate::devices::inline_download::Request as Segment;
    let mut downloads = Default::default();
    let first = crate::prusa_connect::segment(
        &store,
        &token,
        &mut downloads,
        Ok(Segment {
            file_id: 9,
            start: 0,
            end: 9999,
            chunk: 4096,
            first: Some((file.clone(), space)),
        }),
    )
    .await;
    assert_eq!(
        first.iter().map(Vec::len).collect::<Vec<_>>(),
        [4105, 4105, 1817]
    );
    assert!(first.iter().all(|f| f.starts_with(b"T00000009")));
    let rest = crate::prusa_connect::segment(
        &store,
        &token,
        &mut downloads,
        Ok(Segment {
            file_id: 9,
            start: 10000,
            end: gcode.len() as u64 - 1,
            chunk: 4096,
            first: None,
        }),
    )
    .await;
    let fetched: Vec<u8> = first
        .iter()
        .chain(&rest)
        .flat_map(|f| f[9..].to_vec())
        .collect();
    assert_eq!(fetched, gcode, "the file, byte for byte");
    let other = crate::prusa_connect::segment(
        &store,
        &token,
        &mut downloads,
        Ok(Segment {
            file_id: 9,
            start: 0,
            end: 9,
            chunk: 4096,
            first: Some((file.clone(), space + 1)),
        }),
    )
    .await;
    assert_eq!(other, [b"T00000009".to_vec()], "another space's: failed");
    // On the stick: printed, and the job follows the printer.
    call(&app, event(json!({"event": "TRANSFER_FINISHED", "state": "IDLE", "data": {"start_cmd_id": download_id}}))).await;
    let (_, first_start, body) = call(&app, report("IDLE")).await;
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap(),
        json!({"command": "START_PRINT", "kwargs": {"path": "/usb/Big_part.gcode"}})
    );
    let job = || async { store.machine(space, &mini).await.unwrap().unwrap().job };
    let job_id = job().await.unwrap().id;
    assert_eq!(job().await.unwrap().state, JobState::Printing);
    call(&app, report("PRINTING")).await;
    assert_eq!(job().await.unwrap().state, JobState::Printing);
    call(&app, report("FINISHED")).await;
    assert!(job().await.is_none(), "ended");
    let ended = store.job(space, job_id).await.unwrap().unwrap();
    assert_eq!(ended.state, JobState::Finished);

    // The printer said it started that print (as a real one does).
    let first_start: u64 = first_start["command-id"].to_str().unwrap().parse().unwrap();
    call(
        &app,
        event(json!({"event": "FINISHED", "command_id": first_start, "state": "IDLE"})),
    )
    .await;
    // Printed again: the hub's own copy. The stick is looked at first (B5; the finished
    // download made its listing old); listed with the same size, it is printed, no download.
    call(&app, post(format!("/machines/{mini}/taken"), String::new())).await;
    let (status, _, body) = call(
        &app,
        post(format!("/files/{file}/print"), format!("machine={mini}")),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "{}",
        String::from_utf8_lossy(&body)
    );
    // The command goes out with the printer's next report, after the Set ready that
    // "taken" sent, as Prusa Connect sends it (owner, 2026-11-30).
    let mut answer = call(&app, report("IDLE")).await;
    for _ in 0..10 {
        if !answer.2.is_empty()
            && serde_json::from_slice::<Value>(&answer.2).unwrap()
                != json!({"command": "SET_PRINTER_READY"})
        {
            break;
        }
        // Buddy answers SET_PRINTER_READY with STATE_CHANGED (`planner.cpp:787-791`).
        if let Some(id) = answer.1.get("command-id") {
            let id: u64 = id.to_str().unwrap().parse().unwrap();
            call(
                &app,
                event(json!({"event": "STATE_CHANGED", "command_id": id, "state": "READY"})),
            )
            .await;
        }
        answer = call(&app, report("IDLE")).await;
    }
    assert_eq!(
        serde_json::from_slice::<Value>(&answer.2).unwrap(),
        json!({"command": "SEND_FILE_INFO", "kwargs": {"path": "/usb"}}),
        "the stick looked at first"
    );
    let read: u64 = answer.1["command-id"].to_str().unwrap().parse().unwrap();
    call(
        &app,
        event(
            json!({"event": "FILE_INFO", "command_id": read, "state": "IDLE", "data": {
        "path": "/usb", "type": "FOLDER", "read_only": false, "children": [
            {"name": "BIG_PA~1.GCO", "display_name": "Big_part.gcode", "size": gcode.len(),
             "m_timestamp": 1730000000, "read_only": false, "type": "PRINT_FILE"}]}}),
        ),
    )
    .await;
    let mut answer = call(&app, report("IDLE")).await;
    while serde_json::from_slice::<Value>(&answer.2)
        .ok()
        .is_some_and(|c| c["command"] == "SEND_FILE_INFO")
    {
        // The hub reading the listed file ahead (`prefetch`), answered as Buddy does.
        let id: u64 = answer.1["command-id"].to_str().unwrap().parse().unwrap();
        call(
            &app,
            event(
                json!({"event": "FILE_INFO", "command_id": id, "state": "IDLE",
            "data": {"path": "/usb/BIG_PA~1.GCO", "type": "PRINT_FILE", "size": gcode.len(),
                "m_timestamp": 1730000000, "read_only": false, "display_name": "Big_part.gcode"}}),
            ),
        )
        .await;
        answer = call(&app, report("IDLE")).await;
    }
    let (_, headers, body) = answer;
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap(),
        json!({"command": "START_PRINT", "kwargs": {"path": "/usb/Big_part.gcode"}}),
        "the copy on the stick"
    );
    let start_id: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
    // The printer starts it.
    call(
        &app,
        event(json!({"event": "FINISHED", "command_id": start_id, "state": "IDLE"})),
    )
    .await;
    // It asks something on its screen: shown as it says it, until it no longer asks.
    call(&app, event(json!({"event": "STATE_CHANGED", "state": "ATTENTION", "dialog_id": 7, "data": {
        "code": "17630", "title": "Sliced for another printer", "text": "The G-code was sliced for MINIIS.", "buttons": ["Continue", "Abort"]
    }}))).await;
    // Its buttons, pressed from the website: DIALOG_ACTION with the dialog and the name.
    let buttons = store.machine(space, &mini).await.unwrap().unwrap().buttons;
    assert_eq!(buttons, ["Continue", "Abort"]);
    let (status, _, _) = call(
        &app,
        post(format!("/machines/{mini}/answer"), "button=1".into()),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, _, body) = call(&app, report("ATTENTION")).await;
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap(),
        json!({"command": "DIALOG_ACTION", "kwargs": {"dialog_id": 7, "button": "Abort"}})
    );
    let (status, _, _) = call(
        &app,
        post(format!("/machines/{mini}/answer"), "button=5".into()),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "no such button");
    let asking = || async { store.machine(space, &mini).await.unwrap().unwrap().asking };
    assert_eq!(
        asking().await,
        Some((
            "Sliced for another printer".to_owned(),
            "The G-code was sliced for MINIIS. (#17630, prusa.io/17630)".to_owned()
        ))
    );
    call(&app, report("PRINTING")).await;
    assert_eq!(asking().await, None, "answered on the printer");
    let _ = now();
}

/// A file by that name on the MINI's stick (owner, 2026-11-24, #212 c, B5): the stick is
/// looked at first; a name that is there waits for the user, who replaces it (DELETE_FILE,
/// then the download); Buddy's FILE_EXISTS on a download (`planner.cpp:830-831`) waits the
/// same way, and so does its job (A).
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_name_on_the_stick_waits_until_it_is_replaced(pool: sqlx::PgPool) {
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    let (space, mini, token) = store
        .add_test_machine("prusa/mini", Some("prusa-connect"))
        .await;
    crate::auth::tester_may_operate(&store, &mini).await;
    let report = || {
        Request::post("/p/telemetry")
            .header("Token", &token)
            .body(Body::from(r#"{"state":"IDLE"}"#))
            .unwrap()
    };
    let event = |body: Value| {
        Request::post("/p/events")
            .header("Token", &token)
            .body(Body::from(body.to_string()))
            .unwrap()
    };
    let post = |path: String, form: String| {
        Request::post(path)
            .header("content-type", "application/x-www-form-urlencoded")
            .header("x-requested-with", "fetch")
            .body(Body::from(form))
            .unwrap()
    };
    let upload = |name: &str, body: &'static str| {
        Request::post(format!("/api/files?name={name}"))
            .body(Body::from(body))
            .unwrap()
    };
    let id_of = |body: &[u8]| {
        serde_json::from_slice::<Value>(body).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    // The next command, past the hub's own reading ahead of a listed file (`prefetch`),
    // which is answered as Buddy answers it.
    let next = || async {
        let mut tries = 0;
        loop {
            let (_, headers, body) = call(&app, report()).await;
            // Nothing to give yet: the next report.
            if body.is_empty() {
                tries += 1;
                assert!(tries < 10, "no command came");
                continue;
            }
            let id: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
            let command = serde_json::from_slice::<Value>(&body).unwrap();
            let path = command["kwargs"]["path"].as_str().unwrap_or("").to_owned();
            if command["command"] == "SEND_FILE_INFO" && path != "/usb" {
                call(&app, event(json!({"event": "FILE_INFO", "command_id": id, "state": "IDLE",
                    "data": {"path": path, "type": "PRINT_FILE", "size": 900, "m_timestamp": 1730000000,
                        "read_only": false, "display_name": "cube.gcode"}}))).await;
                continue;
            }
            return (id, command);
        }
    };
    call(&app, report()).await;

    // Sent by hand: the stick is not known yet, so it is looked at first.
    let cube = id_of(&call(&app, upload("cube.gcode", "G28\n")).await.2);
    let (status, _, body) = call(
        &app,
        post(
            format!("/machines/{mini}/usb/send"),
            format!("file={cube}&folder=/usb"),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap(),
        json!({"path": "/usb/cube.gcode", "looking": true})
    );
    let (read, command) = next().await;
    assert_eq!(
        command,
        json!({"command": "SEND_FILE_INFO", "kwargs": {"path": "/usb"}})
    );
    // A cube.gcode of someone else's is there: nothing is sent, the user is asked.
    call(&app, event(json!({"event": "FILE_INFO", "command_id": read, "state": "IDLE", "data": {
        "path": "/usb", "type": "FOLDER", "read_only": false, "children": [
            {"name": "CUBE~1.GCO", "display_name": "cube.gcode", "size": 900, "m_timestamp": 1730000000, "read_only": false, "type": "PRINT_FILE"}]}}))).await;
    let taken = || async {
        store
            .machine(space, &mini)
            .await
            .unwrap()
            .unwrap()
            .name_taken
    };
    let waiting = taken().await;
    assert_eq!(
        waiting
            .iter()
            .map(|t| (t.path.as_str(), t.file_name.as_str()))
            .collect::<Vec<_>>(),
        [("/usb/cube.gcode", "cube.gcode")]
    );
    // Replaced: deleted first, then the download once Buddy says it is gone (FILE_CHANGED
    // with the delete's id, `planner.cpp:911-914`).
    let form = format!("transfer={}", waiting[0].transfer);
    let (status, _, _) = call(&app, post(format!("/machines/{mini}/usb/replace"), form)).await;
    assert_eq!(status, StatusCode::OK);
    let (delete, command) = next().await;
    assert_eq!(
        command,
        json!({"command": "DELETE_FILE", "kwargs": {"path": "/usb/cube.gcode"}})
    );
    assert!(taken().await.is_empty(), "no longer waiting");
    call(
        &app,
        event(
            json!({"event": "FILE_CHANGED", "command_id": delete, "state": "IDLE",
        "data": {"old_path": "/usb/cube.gcode"}}),
        ),
    )
    .await;
    // Gone from the stick's listing too, by its long name.
    let listed = listed_in(&store, space, &mini, "/usb").await.unwrap();
    assert!(
        !listed
            .iter()
            .any(|n| n == "cube.gcode" || n == "CUBE~1.GCO"),
        "{listed:?}"
    );
    let (download, command) = next().await;
    assert_eq!(command["command"], "START_CONNECT_DOWNLOAD");
    assert_eq!(command["kwargs"]["path"], "/usb/cube.gcode");
    call(
        &app,
        event(
            json!({"event": "TRANSFER_INFO", "command_id": download, "state": "BUSY",
        "data": {"start_cmd_id": download}}),
        ),
    )
    .await;

    // A job: the stick was listed just now, so its download goes at once; Buddy refuses
    // it (a file by that name after all), and the job waits for the user.
    let boxed = id_of(&call(&app, upload("box.gcode", "G28\nG1 X1\n")).await.2);
    let (status, _, _) = call(
        &app,
        post(format!("/files/{boxed}/print"), format!("machine={mini}")),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (download, command) = next().await;
    assert_eq!(command["kwargs"]["path"], "/usb/box.gcode");
    call(
        &app,
        event(
            json!({"event": "REJECTED", "command_id": download, "state": "IDLE",
        "reason": "File already exists", "machine_reason": "FILE_EXISTS"}),
        ),
    )
    .await;
    assert_eq!(
        taken()
            .await
            .iter()
            .map(|t| t.path.as_str())
            .collect::<Vec<_>>(),
        ["/usb/box.gcode"]
    );
    let job = || async { store.machine(space, &mini).await.unwrap().unwrap().job };
    assert_eq!(
        job().await.map(|j| j.state),
        Some(JobState::Queued),
        "it waits"
    );
    // Replaced: the job goes on with the download.
    let form = format!("transfer={}", taken().await[0].transfer);
    let (status, _, _) = call(&app, post(format!("/machines/{mini}/usb/replace"), form)).await;
    assert_eq!(status, StatusCode::OK);
    let (delete, command) = next().await;
    assert_eq!(command["command"], "DELETE_FILE");
    call(
        &app,
        event(
            json!({"event": "FILE_CHANGED", "command_id": delete, "state": "IDLE",
        "data": {"old_path": "/usb/box.gcode"}}),
        ),
    )
    .await;
    let (download, command) = next().await;
    assert_eq!(command["kwargs"]["path"], "/usb/box.gcode");
    assert_eq!(job().await.map(|j| j.state), Some(JobState::Printing));
    call(&app, event(json!({"event": "TRANSFER_FINISHED", "state": "IDLE", "data": {"start_cmd_id": download}}))).await;
    let (print, command) = next().await;
    assert_eq!(
        command,
        json!({"command": "START_PRINT", "kwargs": {"path": "/usb/box.gcode"}})
    );
    call(
        &app,
        event(json!({"event": "FINISHED", "state": "PRINTING", "command_id": print})),
    )
    .await;
    store
        .set_job(space, job().await.unwrap().id, JobState::Stopped, None)
        .await
        .unwrap();
    store.print_taken(space, &mini).await.unwrap();

    // A file of the OctoPrint upload overwrites without asking, as OctoPrint does
    // (`files.py:701`; owner, 2026-11-30): Buddy's FILE_EXISTS, then DELETE_FILE at once.
    let tube = id_of(&call(&app, upload("tube.gcode", "G28\nG1 X2\n")).await.2);
    store.file_overwrites(space, &tube).await.unwrap();
    let (status, _, _) = call(
        &app,
        post(format!("/files/{tube}/print"), format!("machine={mini}")),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    // The stick's listing is old by now: looked at again, and tube.gcode is not listed.
    let (read, command) = next().await;
    if command == json!({"command": "SEND_FILE_INFO", "kwargs": {"path": "/usb"}}) {
        call(
            &app,
            event(
                json!({"event": "FILE_INFO", "command_id": read, "state": "IDLE", "data": {
            "path": "/usb", "type": "FOLDER", "read_only": false, "children": []}}),
            ),
        )
        .await;
    }
    let (download, command) = next().await;
    assert_eq!(command["kwargs"]["path"], "/usb/tube.gcode");
    call(
        &app,
        event(
            json!({"event": "REJECTED", "command_id": download, "state": "IDLE",
        "reason": "File already exists", "machine_reason": "FILE_EXISTS"}),
        ),
    )
    .await;
    assert!(taken().await.is_empty(), "nobody is asked");
    let (_, command) = next().await;
    assert_eq!(
        command,
        json!({"command": "DELETE_FILE", "kwargs": {"path": "/usb/tube.gcode"}})
    );
}

/// No stick in the MINI: its INFO lists no storage (`render.cpp:403-419`), so the Files tab
/// says so and nothing is asked; a stick put in sends INFO again with `/usb`
/// (`connect/printer.cpp:259`, `planner.cpp:440-444`), and the stick is read.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn no_stick_in_the_mini_is_said_on_its_files_tab(pool: sqlx::PgPool) {
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    let (_, mini, token) = store
        .add_test_machine("prusa/mini", Some("prusa-connect"))
        .await;
    crate::auth::tester_may_operate(&store, &mini).await;
    let report = || {
        Request::post("/p/telemetry")
            .header("Token", &token)
            .body(Body::from(r#"{"state":"IDLE"}"#))
            .unwrap()
    };
    let info = |storages: Value| {
        Request::post("/p/events")
            .header("Token", &token)
            .body(Body::from(
                json!({"event": "INFO", "state": "IDLE", "data": {"firmware": "8.0.2+0.LOCAL",
                    "printer_type": "2.1.0", "sn": "CZPX1234X017XC12345", "appendix": false,
                    "fingerprint": "f", "transfer_paused": false, "storages": storages,
                    "network_info": {"hostname": "mini"}, "tools": {}, "tool_count": 1}})
                .to_string(),
            ))
            .unwrap()
    };
    let look = || {
        Request::get(format!("/api/machines/{mini}/usb?path=/usb"))
            .body(Body::empty())
            .unwrap()
    };
    call(&app, report()).await;
    assert_eq!(call(&app, info(json!([]))).await.0, StatusCode::NO_CONTENT);
    let (_, _, body) = call(&app, look()).await;
    let answer: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(answer["no_stick"], true);
    assert_eq!(
        call(&app, report()).await.0,
        StatusCode::NO_CONTENT,
        "nothing asked"
    );
    // The stick put in.
    let usb = json!([{"mountpoint": "/usb", "type": "USB", "read_only": false,
        "free_space": 1000, "is_sfn": true}]);
    assert_eq!(call(&app, info(usb)).await.0, StatusCode::NO_CONTENT);
    let (_, _, body) = call(&app, look()).await;
    let answer: Value = serde_json::from_slice(&body).unwrap();
    assert!(answer.get("no_stick").is_none());
    let (_, _, body) = call(&app, report()).await;
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap(),
        json!({"command": "SEND_FILE_INFO", "kwargs": {"path": "/usb"}})
    );
}

/// The stick's answers settle a file that waits (owner, 2026-11-24, points 3 and 4): a
/// folder Buddy cannot read (REJECTED "File not found", `render.cpp:353-356`) fails the
/// transfer; a Replace whose DELETE_FILE finds nothing there (`planner.cpp:905-906`) tries the
/// download, and Buddy decides.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn the_sticks_answers_settle_a_waiting_file(pool: sqlx::PgPool) {
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    let (space, mini, token) = store
        .add_test_machine("prusa/mini", Some("prusa-connect"))
        .await;
    crate::auth::tester_may_operate(&store, &mini).await;
    let report = || {
        Request::post("/p/telemetry")
            .header("Token", &token)
            .body(Body::from(r#"{"state":"IDLE"}"#))
            .unwrap()
    };
    let event = |body: Value| {
        Request::post("/p/events")
            .header("Token", &token)
            .body(Body::from(body.to_string()))
            .unwrap()
    };
    let post = |path: String, form: String| {
        Request::post(path)
            .header("content-type", "application/x-www-form-urlencoded")
            .header("x-requested-with", "fetch")
            .body(Body::from(form))
            .unwrap()
    };
    let send = |name: &'static str| {
        let app = app.clone();
        let mini = mini.clone();
        async move {
            let (_, _, body) = call(
                &app,
                Request::post(format!("/api/files?name={name}"))
                    .body(Body::from("G28\n"))
                    .unwrap(),
            )
            .await;
            let file = serde_json::from_slice::<Value>(&body).unwrap()["id"]
                .as_str()
                .unwrap()
                .to_owned();
            let (status, _, _) = call(
                &app,
                Request::post(format!("/machines/{mini}/usb/send"))
                    .header("content-type", "application/x-www-form-urlencoded")
                    .header("x-requested-with", "fetch")
                    .body(Body::from(format!("file={file}&folder=/usb")))
                    .unwrap(),
            )
            .await;
            assert_eq!(status, StatusCode::OK);
        }
    };
    // The next command, past the hub's own reading ahead of a listed file (`prefetch`).
    let next = || async {
        let mut tries = 0;
        loop {
            let (_, headers, body) = call(&app, report()).await;
            // Nothing to give yet: the next report.
            if body.is_empty() {
                tries += 1;
                assert!(tries < 10, "no command came");
                continue;
            }
            let id: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
            let command = serde_json::from_slice::<Value>(&body).unwrap();
            let path = command["kwargs"]["path"].as_str().unwrap_or("").to_owned();
            if command["command"] == "SEND_FILE_INFO" && path != "/usb" {
                call(&app, event(json!({"event": "FILE_INFO", "command_id": id, "state": "IDLE",
                    "data": {"path": path, "type": "PRINT_FILE", "size": 999, "m_timestamp": 1730000000,
                        "read_only": false, "display_name": "b.gcode"}}))).await;
                continue;
            }
            return (id, command);
        }
    };
    let state_of = |path: &'static str| {
        let pool = store.pg().admin_in_tests().clone();
        async move {
            sqlx::query_scalar::<_, String>("SELECT state FROM printer_transfers WHERE path = $1")
                .bind(path)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    call(&app, report()).await;

    // No stick: the folder cannot be read, and the file waits no longer.
    send("a.gcode").await;
    let (read, command) = next().await;
    assert_eq!(
        command,
        json!({"command": "SEND_FILE_INFO", "kwargs": {"path": "/usb"}})
    );
    call(
        &app,
        event(
            json!({"event": "REJECTED", "command_id": read, "state": "IDLE",
        "reason": "File not found"}),
        ),
    )
    .await;
    assert_eq!(state_of("/usb/a.gcode").await, "failed");

    // A name taken, and gone by the time it is replaced: the download is tried.
    send("b.gcode").await;
    let (read, command) = next().await;
    assert_eq!(command["command"], "SEND_FILE_INFO");
    call(
        &app,
        event(
            json!({"event": "FILE_INFO", "command_id": read, "state": "IDLE", "data": {
        "path": "/usb", "type": "FOLDER", "read_only": false, "children": [
            {"name": "B~1.GCO", "display_name": "b.gcode", "size": 999, "m_timestamp": 1730000000,
             "read_only": false, "type": "PRINT_FILE"}]}}),
        ),
    )
    .await;
    assert_eq!(state_of("/usb/b.gcode").await, "taken");
    let waiting = store
        .machine(space, &mini)
        .await
        .unwrap()
        .unwrap()
        .name_taken;
    let form = format!("transfer={}", waiting[0].transfer);
    let (status, _, _) = call(&app, post(format!("/machines/{mini}/usb/replace"), form)).await;
    assert_eq!(status, StatusCode::OK);
    let (delete, command) = next().await;
    assert_eq!(command["command"], "DELETE_FILE");
    call(
        &app,
        event(
            json!({"event": "REJECTED", "command_id": delete, "state": "IDLE",
        "reason": "File not found"}),
        ),
    )
    .await;
    let (_, command) = next().await;
    assert_eq!(command["command"], "START_CONNECT_DOWNLOAD");
    assert_eq!(command["kwargs"]["path"], "/usb/b.gcode");
}

/// A MINI on Buddy 9.1.0 over its socket, as Buddy links (`connect.cpp:160-173`: `/p/ws`
/// with `Fingerprint`, `Token` and the `prusa-connect` protocol): its report and events go
/// as text frames, a command comes as a `J` frame, and a file it is sent comes in `T`
/// frames for each segment it asks for (`render.cpp:107-125`, `connect.cpp:515-516`).
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_mini_fetches_a_file_over_its_socket(pool: sqlx::PgPool) {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::{Message as Ws, client::IntoClientRequest};
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    let (space, mini, token) = store
        .add_test_machine("prusa/mini", Some("prusa-connect"))
        .await;
    crate::auth::tester_may_operate(&store, &mini).await;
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
    let mut request = format!("ws://{addr}/p/ws").into_client_request().unwrap();
    let h = request.headers_mut();
    h.insert("Fingerprint", "f".parse().unwrap());
    h.insert("Token", token.parse().unwrap());
    h.insert("Sec-WebSocket-Protocol", "prusa-connect".parse().unwrap());
    let (mut ws, answer) = tokio_tungstenite::connect_async(request).await.unwrap();
    assert_eq!(answer.headers()["sec-websocket-protocol"], "prusa-connect");
    let say = |v: Value| Ws::Text(v.to_string().into());
    // The next command: `J`, its id in 8 hex digits, the body (`connect.cpp:362-365`).
    async fn command(
        ws: &mut (impl StreamExt<Item = Result<Ws, tokio_tungstenite::tungstenite::Error>> + Unpin),
    ) -> (u64, Value) {
        loop {
            let message = tokio::time::timeout(std::time::Duration::from_secs(30), ws.next())
                .await
                .expect("in time")
                .unwrap()
                .unwrap();
            if let Ws::Text(text) = message
                && let Some(rest) = text.as_str().strip_prefix('J')
            {
                let id = u64::from_str_radix(&rest[..8], 16).unwrap();
                return (id, serde_json::from_str(&rest[8..]).unwrap());
            }
        }
    }
    ws.send(say(json!({"state": "IDLE"}))).await.unwrap();
    // Online once the link has taken it (`Attached`).
    let mut online = false;
    for _ in 0..50 {
        if store.machine(space, &mini).await.unwrap().unwrap().online {
            online = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert!(online, "linked");
    // Asked for its INFO first, as Connect asks a printer that connects (`link.go:153-162`).
    let (info, asked) = command(&mut ws).await;
    assert_eq!(asked["command"], "SEND_INFO");
    ws.send(say(
        json!({"event": "INFO", "command_id": info, "state": "IDLE", "data": {}}),
    ))
    .await
    .unwrap();

    let gcode = "G1 X1\n".repeat(2000);
    let (_, _, body) = call(
        &app,
        Request::post("/api/files?name=part.gcode")
            .body(Body::from(gcode.clone()))
            .unwrap(),
    )
    .await;
    let file = serde_json::from_slice::<Value>(&body).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (status, _, _) = call(
        &app,
        Request::post(format!("/machines/{mini}/usb/send"))
            .header("content-type", "application/x-www-form-urlencoded")
            .header("x-requested-with", "fetch")
            .body(Body::from(format!("file={file}&folder=/usb")))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    // The stick looked at first (B5), answered as an event frame.
    let (read, asked) = command(&mut ws).await;
    assert_eq!(asked["command"], "SEND_FILE_INFO");
    ws.send(say(
        json!({"event": "FILE_INFO", "command_id": read, "state": "IDLE",
        "data": {"path": "/usb", "type": "FOLDER", "read_only": false, "children": []}}),
    ))
    .await
    .unwrap();
    let (download, asked) = command(&mut ws).await;
    assert_eq!(
        asked,
        json!({"command": "START_CONNECT_DOWNLOAD", "kwargs": {"path": "/usb/part.gcode",
            "orig_size": gcode.len(), "team_id": space, "hash": file}})
    );
    ws.send(say(
        json!({"event": "TRANSFER_INFO", "command_id": download, "state": "BUSY",
        "transfer_id": 5, "data": {"start_cmd_id": download}}),
    ))
    .await
    .unwrap();
    // Two segments, the first with the file's details (`download.cpp:566-573`).
    let mut fetched = Vec::new();
    for (start, end, first) in [(0, 9999, true), (10000, gcode.len() - 1, false)] {
        let mut ask = json!({"transfer": "inline", "chunk": 4096, "file_id": 3_000_000_000u32,
            "start": start, "end": end});
        if first {
            ask["hash"] = json!(file);
            ask["team_id"] = json!(space);
            ask["transfer_id"] = json!(5);
        }
        ws.send(say(ask)).await.unwrap();
        let mut got = 0;
        while got < end - start + 1 {
            let message = tokio::time::timeout(std::time::Duration::from_secs(30), ws.next())
                .await
                .expect("in time")
                .unwrap()
                .unwrap();
            let Ws::Binary(frame) = message else { continue };
            assert_eq!(&frame[..9], b"Tb2d05e00", "T and the file_id in hex");
            assert!(frame.len() - 9 <= 4096 && frame.len() > 9);
            got += frame.len() - 9;
            fetched.extend_from_slice(&frame[9..]);
        }
        assert_eq!(got, end - start + 1, "no byte past `end`");
    }
    assert_eq!(fetched, gcode.as_bytes(), "the file, byte for byte");
    ws.send(say(
        json!({"event": "TRANSFER_FINISHED", "state": "IDLE", "transfer_id": 5,
        "data": {"start_cmd_id": download}}),
    ))
    .await
    .unwrap();
    let mut finished = false;
    for _ in 0..50 {
        let state: Option<String> = sqlx::query_scalar("SELECT state FROM printer_transfers")
            .fetch_optional(store.pg().admin_in_tests())
            .await
            .unwrap();
        if state.as_deref() == Some("finished") {
            finished = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert!(finished, "the transfer is on the stick");
}

/// A MINI that links again while its old socket is still open (gone without closing it):
/// the new socket ends the old one, which takes no command (owner, 2026-11-24: "ja, nieuwe
/// verbinding sluit de oude"; Buddy keeps one socket, `connect.cpp:560-570`).
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_new_socket_of_the_mini_ends_its_old_one(pool: sqlx::PgPool) {
    use futures_util::StreamExt;
    use tokio_tungstenite::tungstenite::{Message as Ws, client::IntoClientRequest};
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    let (space, mini, token) = store
        .add_test_machine("prusa/mini", Some("prusa-connect"))
        .await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .await
        .unwrap();
    });
    let link = || {
        let mut request = format!("ws://{addr}/p/ws").into_client_request().unwrap();
        let h = request.headers_mut();
        h.insert("Fingerprint", "f".parse().unwrap());
        h.insert("Token", token.parse().unwrap());
        h.insert("Sec-WebSocket-Protocol", "prusa-connect".parse().unwrap());
        tokio_tungstenite::connect_async(request)
    };
    // The next text frame on a socket.
    async fn text(
        ws: &mut (impl StreamExt<Item = Result<Ws, tokio_tungstenite::tungstenite::Error>> + Unpin),
    ) -> String {
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            loop {
                if let Some(Ok(Ws::Text(text))) = ws.next().await {
                    return text.to_string();
                }
            }
        })
        .await
        .expect("a frame in time")
    }
    let (mut old, _) = link().await.unwrap();
    // A command goes into the old socket, and no answer comes (the socket died).
    let path = store.link_of(space, &mini).await.unwrap();
    let fan = store
        .lock()
        .unwrap()
        .queue_command(path.as_deref(), &mini, "Fan", "M106 S255")
        .unwrap();
    let lost = text(&mut old).await;
    assert!(
        lost.starts_with('G') && lost.ends_with("M106 S255"),
        "{lost}"
    );
    // The printer links again: the unanswered command goes again, with the same id, on the
    // new socket only (owner, 2026-11-24: "ja, opnieuw sturen met hetzelfde nummer").
    let (mut new, _) = link().await.unwrap();
    let again = text(&mut new).await;
    assert_eq!(again, lost, "the same command, the same id");
    assert_eq!(&again[1..9], format!("{fan:08x}"));
    // The old socket is closed by the hub: it ends (or says Close), and no command comes.
    let ended = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            match old.next().await {
                None | Some(Err(_)) | Some(Ok(Ws::Close(_))) => return true,
                Some(Ok(Ws::Text(text))) => panic!("a command on the old socket: {text}"),
                Some(Ok(_)) => continue,
            }
        }
    })
    .await;
    assert_eq!(ended, Ok(true), "the old socket ends");
}

/// A download Buddy stops or aborts (`planner.cpp:475-493`): TRANSFER_STOPPED or
/// TRANSFER_ABORTED, the command only in `data.start_cmd_id` (`render.cpp:739-744`), an
/// abort's `machine_reason` at the top (`render.cpp:382`, set at `planner.cpp:481-488`). The transfer fails, and its job
/// with it, worded by the reason.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_download_buddy_stops_or_aborts_fails_its_job(pool: sqlx::PgPool) {
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    for (name, reason, why) in [
        (
            "TRANSFER_STOPPED",
            None,
            "the printer stopped the download (TRANSFER_STOPPED)",
        ),
        (
            "TRANSFER_ABORTED",
            Some("STORAGE_FAILURE"),
            "the printer stopped the download (TRANSFER_ABORTED): it could not write to its USB stick",
        ),
        (
            "TRANSFER_ABORTED",
            Some("NETWORK_FAILURE"),
            "the printer stopped the download (TRANSFER_ABORTED): it could not reach the hub",
        ),
        // `ErrorOther`: aborted without a machine reason (`planner.cpp:489-490`).
        (
            "TRANSFER_ABORTED",
            None,
            "the printer stopped the download (TRANSFER_ABORTED)",
        ),
    ] {
        // A MINI of its own each time: a failed job holds the next one back until cleared.
        let (_, mini, token) = store
            .add_test_machine("prusa/mini", Some("prusa-connect"))
            .await;
        crate::auth::tester_may_operate(&store, &mini).await;
        let report = || {
            Request::post("/p/telemetry")
                .header("Token", &token)
                .body(Body::from(r#"{"state":"IDLE"}"#))
                .unwrap()
        };
        let event = |body: Value| {
            Request::post("/p/events")
                .header("Token", &token)
                .body(Body::from(body.to_string()))
                .unwrap()
        };
        call(&app, report()).await;
        let (_, _, body) = call(
            &app,
            Request::post(format!("/api/files?name={}.gcode", why.len()))
                .body(Body::from("G28\n"))
                .unwrap(),
        )
        .await;
        let file = serde_json::from_slice::<Value>(&body).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let (status, _, _) = call(
            &app,
            Request::post(format!("/files/{file}/print"))
                .header("content-type", "application/x-www-form-urlencoded")
                .header("x-requested-with", "fetch")
                .body(Body::from(format!("machine={mini}")))
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        // The stick looked at, then the download.
        let mut download = None;
        for _ in 0..4 {
            let (_, headers, body) = call(&app, report()).await;
            if body.is_empty() {
                continue;
            }
            let id: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
            let command: Value = serde_json::from_slice(&body).unwrap();
            if command["command"] == "SEND_FILE_INFO" {
                call(&app, event(json!({"event": "FILE_INFO", "command_id": id, "state": "IDLE",
                    "data": {"path": "/usb", "type": "FOLDER", "read_only": false, "children": []}}))).await;
            } else {
                assert_eq!(command["command"], "START_CONNECT_DOWNLOAD");
                download = Some(id);
                break;
            }
        }
        let download = download.expect("the download went out");
        call(
            &app,
            event(
                json!({"event": "TRANSFER_INFO", "command_id": download, "state": "BUSY",
            "data": {"start_cmd_id": download}}),
            ),
        )
        .await;
        let mut end = json!({"event": name, "state": "IDLE", "transfer_id": 5,
            "data": {"start_cmd_id": download}});
        if let Some(reason) = reason {
            end["machine_reason"] = json!(reason);
        }
        call(&app, event(end)).await;
        let job: (String, Option<String>) =
            sqlx::query_as("SELECT state, reason FROM jobs WHERE file_id = $1")
                .bind(&file)
                .fetch_one(store.pg().admin_in_tests())
                .await
                .unwrap();
        assert_eq!(
            job,
            ("failed".to_owned(), Some(why.to_owned())),
            "{name} {reason:?}"
        );
    }
}

/// A print the MINI runs itself (from its stick, or its screen) is recorded as a job when
/// it ends, as it says; what is left on its bed then holds a queued job back until it is
/// taken off. Seen missing on the MINI (2026-11-08): a stopped Benchy was not known to be
/// on the bed, so a queued job could have started on top of it.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_print_the_mini_runs_itself_holds_the_queue_when_it_ends(pool: sqlx::PgPool) {
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    let (space, mini, token) = store
        .add_test_machine("prusa/mini", Some("prusa-connect"))
        .await;
    crate::auth::tester_may_operate(&store, &mini).await;
    let report = |body: &str| {
        Request::post("/p/telemetry")
            .header("Token", &token)
            .body(Body::from(body.to_owned()))
            .unwrap()
    };
    let jobs = async || -> (i64, Option<String>, Option<String>) {
        sqlx::query_as(
            "SELECT COUNT(*), MAX(state), MAX(file_name) FROM jobs WHERE machine_id = $1",
        )
        .bind(&mini)
        .fetch_one(store.pg().admin_in_tests())
        .await
        .unwrap()
    };
    // What `files::fit` holds a job back by: a finished print on the bed, or the last job
    // stopped or failed and not said to be cleared.
    let held = || async {
        let machine = store.machine(space, &mini).await.unwrap().unwrap();
        (machine.on_bed.is_some(), machine.queue_held.clone())
    };
    call(&app, report(r#"{"state":"IDLE"}"#)).await;
    // Its own print, its file said by JOB_INFO: no job while it runs.
    store
        .lock()
        .unwrap()
        .printing_file
        .insert(token.clone(), (Some(29), "Benchy.bgcode".into()));
    call(
        &app,
        report(r#"{"state":"PRINTING","job_id":29,"progress":40,"time_printing":600}"#),
    )
    .await;
    call(&app, report(r#"{"state":"ATTENTION","job_id":29}"#)).await;
    assert_eq!(jobs().await.0, 0, "a question on its screen is no end");
    call(
        &app,
        report(r#"{"state":"PRINTING","job_id":29,"progress":45,"time_printing":700}"#),
    )
    .await;
    // Stopped on the printer: a stopped job, and the queue waits until the bed is clear.
    call(&app, report(r#"{"state":"STOPPED"}"#)).await;
    assert_eq!(
        jobs().await,
        (1, Some("stopped".into()), Some("Benchy.bgcode".into()))
    );
    assert_eq!(held().await, (false, Some("stopped".into())));
    call(&app, report(r#"{"state":"IDLE"}"#)).await;
    assert_eq!(jobs().await.0, 1, "recorded once");
    store.print_taken(space, &mini).await.unwrap();
    assert_eq!(held().await, (false, None), "taken off: free again");
    // Finished on the printer: on its bed until taken.
    call(
        &app,
        report(r#"{"state":"PRINTING","job_id":30,"progress":99,"time_printing":60}"#),
    )
    .await;
    call(&app, report(r#"{"state":"FINISHED"}"#)).await;
    assert_eq!(jobs().await.0, 2);
    assert!(held().await.0, "a finished print on its bed");
}

/// From this computer (D-J #225), as Prusa Connect Local keeps such a file (`incoming.go`): a
/// temporary copy, never in Files; gone once stopped or sent (`sendSettled`); one whose send
/// failed stays until the sweep after an hour (`incomingKeep`), and the copies left from before
/// go at start.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_file_from_this_computer_is_a_temporary_copy(pool: sqlx::PgPool) {
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    let (_, mini, token) = store
        .add_test_machine("prusa/mini", Some("prusa-connect"))
        .await;
    crate::auth::tester_may_operate(&store, &mini).await;
    let space = store.default_space().await.unwrap().0;
    let event = |body: Value| {
        Request::post("/p/events")
            .header("Token", &token)
            .body(Body::from(body.to_string()))
            .unwrap()
    };
    // Uploads a file from "this computer" and lets the printer take the download.
    let upload = async |name: &str| {
        let (status, _, body) = call(
            &app,
            Request::post(format!(
                "/machines/{mini}/usb/upload?name={name}&folder=/usb"
            ))
            .header("x-requested-with", "fetch")
            .body(Body::from(format!("G28 ; {name}\n")))
            .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
        let empty = json!({"path": "/usb", "type": "FOLDER", "read_only": false, "children": []});
        let (_, headers, body) = past_the_look(&app, &token, "IDLE", &empty).await;
        let download: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(download["command"], "START_CONNECT_DOWNLOAD");
        let id: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
        call(
            &app,
            event(json!({"event": "TRANSFER_INFO", "command_id": id, "state": "IDLE", "data": {}})),
        )
        .await;
        id
    };
    let copies = async || {
        let files = store.files(space).await.unwrap();
        let names: Vec<String> = files
            .iter()
            .filter(|f| f.incoming)
            .map(|f| f.name.clone())
            .collect();
        for f in files.iter().filter(|f| f.incoming) {
            assert!(store.file_path(&f.id).is_file(), "kept on disk");
        }
        names
    };
    let listed = async || {
        let (_, _, body) = call(
            &app,
            Request::get("/api/files").body(Body::empty()).unwrap(),
        )
        .await;
        serde_json::from_slice::<Value>(&body)
            .unwrap()
            .as_array()
            .unwrap()
            .len()
    };
    call(
        &app,
        Request::post("/p/telemetry")
            .header("Token", &token)
            .body(Body::from(r#"{"state":"IDLE"}"#))
            .unwrap(),
    )
    .await;

    // Never in Files, also while it is on its way; stopped by someone: gone.
    let id = upload("Cube.bgcode").await;
    assert_eq!(copies().await, ["Cube.bgcode"]);
    assert_eq!(listed().await, 0, "not one of the space's files");
    call(
        &app,
        event(json!({"event": "TRANSFER_STOPPED", "state": "IDLE", "data": {"start_cmd_id": id}})),
    )
    .await;
    assert!(copies().await.is_empty(), "stopped: gone");

    // Failed at the printer: kept an hour, then the sweep takes it; at start, at once.
    let id = upload("Box.bgcode").await;
    call(
        &app,
        event(json!({"event": "TRANSFER_ABORTED", "state": "IDLE", "data": {"start_cmd_id": id}})),
    )
    .await;
    assert_eq!(copies().await, ["Box.bgcode"], "failed: kept");
    assert_eq!(
        store.sweep_incoming(false).await.unwrap(),
        0,
        "not an hour old"
    );
    assert_eq!(
        store.sweep_incoming(true).await.unwrap(),
        1,
        "left from before"
    );
    assert!(copies().await.is_empty());

    // Sent: gone.
    let id = upload("Benchy.bgcode").await;
    call(
        &app,
        event(json!({"event": "TRANSFER_FINISHED", "state": "IDLE", "data": {"start_cmd_id": id}})),
    )
    .await;
    assert!(copies().await.is_empty(), "sent: gone");
    assert_eq!(listed().await, 0);

    // Only G-code goes on the stick: refused before its bytes are kept.
    let (status, _, _) = call(
        &app,
        Request::post(format!(
            "/machines/{mini}/usb/upload?name=a.png&folder=/usb"
        ))
        .header("x-requested-with", "fetch")
        .body(Body::from("x"))
        .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(store.files(space).await.unwrap().is_empty());
}

/// Seen on the MINI (2026-11-08): a download only to the stick opens the file's print
/// preview on the printer's screen, which keeps it read-only. The hub closes it with
/// M604 (tried on the MINI), so nobody has to go to the printer; but only answering a
/// report that says IDLE or READY with nothing before it: in a print M604 would stop it.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_download_only_to_the_stick_closes_its_preview(pool: sqlx::PgPool) {
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    let (_, mini, token) = store
        .add_test_machine("prusa/mini", Some("prusa-connect"))
        .await;
    crate::auth::tester_may_operate(&store, &mini).await;
    let report = |state: &str| {
        Request::post("/p/telemetry")
            .header("Token", &token)
            .body(Body::from(format!(r#"{{"state":"{state}"}}"#)))
            .unwrap()
    };
    let event = |body: Value| {
        Request::post("/p/events")
            .header("Token", &token)
            .body(Body::from(body.to_string()))
            .unwrap()
    };
    let form = |path: String, form: String| {
        Request::post(path)
            .header("content-type", "application/x-www-form-urlencoded")
            .header("x-requested-with", "fetch")
            .body(Body::from(form))
            .unwrap()
    };
    // What the printer gets with a report (answered at once, as it does), as text.
    let next = async |state: &str| {
        let (_, headers, body) = call(&app, report(state)).await;
        if let Some(id) = headers.get("command-id") {
            let id: u64 = id.to_str().unwrap().parse().unwrap();
            call(
                &app,
                event(json!({"event": "FINISHED", "command_id": id, "state": state})),
            )
            .await;
        }
        String::from_utf8(body).unwrap()
    };
    // Sends a file only to the stick and lets the printer fetch it to the end.
    let send = async |name: &str| {
        let (status, _, body) = call(
            &app,
            Request::post(format!("/api/files?name={name}"))
                .body(Body::from(format!("G28 ; {name}\n")))
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        let file = serde_json::from_slice::<Value>(&body).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let (status, _, body) = call(
            &app,
            form(
                format!("/machines/{mini}/usb/send"),
                format!("file={file}&folder=/usb"),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
        // The stick looked at first (B5): listed without the file.
        let empty = json!({"path": "/usb", "type": "FOLDER", "read_only": false, "children": []});
        let (_, headers, body) = past_the_look(&app, &token, "IDLE", &empty).await;
        let download: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(download["command"], "START_CONNECT_DOWNLOAD");
        let id: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
        call(
            &app,
            event(json!({"event": "TRANSFER_INFO", "command_id": id, "state": "IDLE", "data": {}})),
        )
        .await;
        call(&app, event(json!({"event": "TRANSFER_FINISHED", "state": "IDLE", "data": {"start_cmd_id": id}}))).await;
    };
    call(&app, report("IDLE")).await;

    // Done and idle: the preview is closed.
    send("Benchy.bgcode").await;
    assert_eq!(next("IDLE").await, "M604");
    assert_eq!(next("IDLE").await, "", "once");

    // Someone pressed Print on the printer meanwhile: no M604, not even once idle again.
    send("Cube.bgcode").await;
    assert_eq!(next("PRINTING").await, "");
    assert_eq!(next("IDLE").await, "");

    // A command of someone's waits: it goes first, then the M604 (never one before it).
    send("Box.bgcode").await;
    let space = store.default_space().await.unwrap().0;
    let link = store.link_of(space, &mini).await.unwrap();
    let queued = store
        .lock()
        .unwrap()
        .queue_command(link.as_deref(), &mini, "Fan", "M106 S255");
    assert!(queued.is_some());
    assert_eq!(next("IDLE").await, "M106 S255");
    assert_eq!(next("IDLE").await, "M604");

    // READY (the bed said clear) closes it too (owner, 2026-11-30: "ja, M604 ook in READY").
    send("Tube.bgcode").await;
    assert_eq!(next("READY").await, "M604");

    // Kept in the store, not in the hub's memory: a second hub on the same database (a
    // restart between the download and the report) still closes it.
    send("Cone.bgcode").await;
    let space = store.default_space().await.unwrap().0;
    assert!(
        crate::store::Store::for_test(&pool)
            .await
            .close_preview(space, &mini, None)
            .await
            .unwrap(),
        "in the store"
    );
    assert_eq!(next("IDLE").await, "M604");
    assert!(!store.close_preview(space, &mini, None).await.unwrap());

    // Nothing sent: nothing to close.
    assert_eq!(next("IDLE").await, "");

    // A print the printer runs itself (started from its stick): its file asked once
    // (SEND_JOB_INFO), and Stop reaches it.
    let printing = || {
        Request::post("/p/telemetry")
            .header("Token", &token)
            .body(Body::from(
                r#"{"state":"PRINTING","job_id":29,"progress":5,"time_printing":752,"time_remaining":3540}"#,
            ))
            .unwrap()
    };
    let (_, headers, body) = call(&app, printing()).await;
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap(),
        json!({"command": "SEND_JOB_INFO", "kwargs": {"job_id": 29}})
    );
    let asked: u64 = headers["command-id"].to_str().unwrap().parse().unwrap();
    call(&app, event(json!({"event": "JOB_INFO", "command_id": asked, "job_id": 29, "state": "PRINTING", "data": {
        "display_name": "Benchy.bgcode", "path": "/usb/BENCHY~1.BGC"
    }}))).await;
    call(
        &app,
        event(json!({"event": "FINISHED", "command_id": asked, "state": "PRINTING"})),
    )
    .await;
    let (_, _, body) = call(&app, printing()).await;
    assert!(
        body.is_empty(),
        "asked once: {}",
        String::from_utf8_lossy(&body)
    );
    {
        let space = store.default_space().await.unwrap().0;
        let m = store.machine(space, &mini).await.unwrap().unwrap();
        assert_eq!(m.telemetry.unwrap().job.unwrap().file, "Benchy.bgcode");
    }
    let (status, _, body) = call(
        &app,
        form(format!("/machines/{mini}/job"), "action=stop".into()),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "{}",
        String::from_utf8_lossy(&body)
    );
    let (_, _, body) = call(&app, report("PRINTING")).await;
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap(),
        json!({"command": "STOP_PRINT"})
    );
}

/// Seen on the MINI (2026-11-08): a Benchy sent by us, then deleted (the printer names
/// it by its short name, `3DBENC~1.BGC`); Send here kept saying it was there already.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_file_deleted_from_the_stick_goes_again(pool: sqlx::PgPool) {
    let store = crate::store::Store::for_test(&pool).await;
    let (space, mini, _) = store.add_test_machine("prusa/mini", None).await;
    let path = "/usb/3dbenchy.bgcode";
    store
        .add_file(
            space,
            "file-1",
            "3dbenchy.bgcode",
            1000,
            &crate::gcode::FileMeta::default(),
        )
        .await
        .unwrap();
    let sent = store
        .create_transfer(space, &mini, "file-1", 1000, path, None)
        .await
        .unwrap();
    store
        .set_transfer(space, &sent.iv, "finished", None, None)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE printer_transfers SET created_at = created_at - interval '100 seconds' WHERE iv = $1",
    )
    .bind(&sent.iv)
    .execute(&pool)
    .await
    .unwrap();
    let listing = |names: &[(&str, &str)]| {
        json!({"children": names.iter().map(|(short, long)| json!({
            "name": short, "display_name": long, "type": "PRINT_FILE", "read_only": false
        })).collect::<Vec<_>>()})
    };
    let back_dated = async |seconds: i64| {
        sqlx::query(
            "UPDATE printer_files SET at = at - make_interval(secs => $2)
             WHERE machine_id = $1 AND path = '/usb'",
        )
        .bind(&mini)
        .bind(seconds as f64)
        .execute(&pool)
        .await
        .unwrap();
    };

    // A listing from before the transfer does not have it yet: still there.
    store
        .set_printer_file(space, &mini, "/usb", &listing(&[]))
        .await
        .unwrap();
    back_dated(200).await;
    assert_eq!(
        still_on_stick(&store, space, &mini, "file-1", 1000)
            .await
            .unwrap()
            .as_deref(),
        Some(path)
    );
    // Listed after it (by its long name): there.
    store
        .set_printer_file(
            space,
            &mini,
            "/usb",
            &listing(&[("3DBENC~1.BGC", "3dbenchy.bgcode")]),
        )
        .await
        .unwrap();
    assert_eq!(
        still_on_stick(&store, space, &mini, "file-1", 1000)
            .await
            .unwrap()
            .as_deref(),
        Some(path)
    );
    // Gone from the next listing: not there, and the transfer no longer says so.
    store
        .set_printer_file(space, &mini, "/usb", &listing(&[]))
        .await
        .unwrap();
    assert_eq!(
        still_on_stick(&store, space, &mini, "file-1", 1000)
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        store.on_stick(space, &mini, "file-1", 1000).await.unwrap(),
        None
    );
    assert!(
        store.sent_paths(space, &mini).await.unwrap().is_empty(),
        "its name is free again"
    );
}
