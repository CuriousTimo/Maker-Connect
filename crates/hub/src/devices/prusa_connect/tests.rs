use super::*;

use axum::body::Body;
use axum::http::Request;

use tower::ServiceExt;

use crate::devices::connect_tools::Session;
use serde_json::json;

/// One printer's frames, taken in one after the other in one session, as `telemetry` does;
/// `model` is its `User-Agent-Printer`.
struct Printer {
    session: Session,
    last: Option<Telemetry>,
    /// A device on the agent (PrusaLink's keys), not a Buddy printer.
    agent: bool,
}

impl Printer {
    /// A Buddy printer (the model's name only tells the reader which).
    fn new(_model: &'static str) -> Self {
        Self {
            session: Session::default(),
            last: None,
            agent: false,
        }
    }

    /// A Marlin printer on the agent.
    fn agent() -> Self {
        Self {
            agent: true,
            ..Self::new("")
        }
    }

    fn frame(&mut self, report: Value) -> Telemetry {
        let t = take_in(&report, self.last.take(), &mut self.session, self.agent);
        self.last = Some(t.clone());
        t
    }

    /// An INFO event: the spool it names, as the handler keeps it.
    fn info(&mut self, data: Value) {
        self.session.material = to_details(&data).material;
    }
}

/// A network Brother QL's problem ends with "" (the SDK drops a null).
#[test]
fn a_brother_qls_problem_clears() {
    let mut p = Printer::agent();
    let t = p.frame(json!({"state": "IDLE", "problem": "doorOpen"}));
    assert_eq!(t.problem.as_deref(), Some("doorOpen"));
    let t = p.frame(json!({"state": "IDLE", "problem": ""}));
    assert_eq!(t.problem, None);
}

/// A Buddy printer's frame taken in over nothing before it.
fn first(report: Value) -> Telemetry {
    Printer::new("").frame(report)
}

/// PrusaLink's mesh: 7 x 7, back row first on the wire, front row first on the page.
#[test]
fn prusalinks_mesh_is_front_row_first() {
    let flat: Vec<f32> = (0..49).map(|i| i as f32 / 100.0).collect();
    let rows = mbl_rows(&json!(flat)).unwrap();
    assert_eq!(rows.len(), 7);
    assert_eq!(rows[0][0], Some(0.42));
    assert_eq!(rows[6][6], Some(0.06));
    assert!(mbl_rows(&json!([0.1, 0.2, 0.3])).is_none());
    assert!(mbl_rows(&json!([])).is_none());
}

/// A MINI's `STATE_CHANGED` to ATTENTION with a dialog, as Buddy 9.1.0 writes it
/// (`render.cpp:800-879`), is one line with all it sent; one without a dialog only its
/// state; any other event none (#226).
#[test]
fn a_state_change_is_one_line_with_buddys_reason_and_dialog() {
    // The shape is Buddy's; the code, title, text and buttons are only examples.
    let attention = json!({"data": {"code": "12345", "title": "A title",
        "text": "A text,\non two lines", "buttons": ["Continue", "Abort"]},
        "dialog_id": 3, "state": "ATTENTION", "command_id": 9, "event": "STATE_CHANGED"});
    assert_eq!(
        state_line(&attention).as_deref(),
        Some(
            r#"ATTENTION dialog_id=3 code="12345" title="A title" text="A text,\non two lines" buttons=["Continue","Abort"]"#
        )
    );
    assert_eq!(
        state_line(&json!({"data": {}, "state": "IDLE", "reason": "ok", "event": "STATE_CHANGED"}))
            .as_deref(),
        Some(r#"IDLE reason="ok""#)
    );
    assert_eq!(
        state_line(&json!({"state": "IDLE", "event": "JOB_INFO"})),
        None
    );
}

/// A file on its way to a MINI on Buddy 9.1.0: the four `transfer_*` members of every frame,
/// Reduced or Full, while one runs (`render.cpp:150-163`); 0 s left while it has no estimate
/// (`monitor.cpp:258-267`); a frame without them (the transfer over) leaves none.
#[test]
fn a_transfer_is_shown_while_the_printer_reports_it() {
    let mut mini = Printer::new("MINI");
    let t = mini.frame(
        json!({"state": "IDLE", "transfer_id": 5, "transfer_transferred": 0,
        "transfer_time_remaining": 0, "transfer_progress": 0.0}),
    );
    assert_eq!(
        t.transfer,
        Some(maker_connect_protocol::TransferProgress {
            id: 5,
            transferred: 0,
            percent: 0.0,
            remaining_s: 0
        })
    );
    let t = mini.frame(
        json!({"state": "IDLE", "transfer_id": 5, "transfer_transferred": 590_000,
        "transfer_time_remaining": 10, "transfer_progress": 41.9}),
    );
    let transfer = t.transfer.unwrap();
    assert_eq!(
        (transfer.transferred, transfer.percent, transfer.remaining_s),
        (590_000, 41.9, 10)
    );
    let t = mini.frame(json!({"state": "IDLE"}));
    assert_eq!(t.transfer, None, "over: not kept from the frame before");
}

fn at(x: f32, y: f32, z: f32) -> Option<[Option<f32>; 3]> {
    Some([Some(x), Some(y), Some(z)])
}

/// A MINI's INFO on Buddy 9.1.0 (`render.cpp:389-560`): its one head as tool "0" with the
/// nozzle under `features` and the spool under `material_package_instance` (no ANFC on the
/// MINI, so no uuids or weights). The hub keeps the nozzle and the material's abbreviation
/// as Buddy writes them (`render.cpp:476-477`, `:518-557`); no spool, none.
#[test]
fn a_minis_info_on_8_0_2_gives_its_nozzle_and_material() {
    let info = |material: Value| {
        json!({"firmware": "8.0.2+12345", "printer_type": "2.1.0", "sn": "CZPX1234",
            "appendix": false, "fingerprint": "abc", "transfer_paused": false,
            "tools": {"0": {"type": "FFF_PRINT_HEAD",
                "features": {"nozzle_diameter": 0.40, "nozzle_hardened": false, "nozzle_high_flow": false},
                "material_package_instance": material}}})
    };
    let d = to_details(&info(json!({"class": "FFF", "package": {"class": "FFF",
        "material": {"class": "FFF", "abbreviation": "PETG"}}})));
    assert_eq!(
        (d.nozzle_mm, d.material.as_deref()),
        (Some(0.4), Some("PETG"))
    );
    assert_eq!(to_details(&info(Value::Null)).material, None, "no spool");
    // The rest of a MINI's INFO in the order `render.cpp` writes it (`:391-452`): firmware,
    // `printer_type` as text, serial, its USB stick (`:403-417`), its network (`:419-452`).
    let mut full = info(Value::Null);
    let more = json!({"storages": [{"mountpoint": "/usb", "type": "USB", "read_only": false,
            "free_space": 7456000000_u64, "is_sfn": true}],
        "network_info": {"lan_mac": "10:9C:70:1A:2B:3C", "lan_ipv4": "192.168.60.40",
            "wifi_ssid": "makerspace", "hostname": "prusa-mini"}});
    for (k, v) in more.as_object().unwrap() {
        full[k] = v.clone();
    }
    let d = to_details(&full);
    assert_eq!(
        (
            d.firmware.as_deref(),
            d.printer_type.as_deref(),
            d.serial.as_deref()
        ),
        (Some("8.0.2+12345"), Some("2.1.0"), Some("CZPX1234"))
    );
    let usb = &d.storages[0];
    assert_eq!(
        (
            usb.kind.as_str(),
            usb.path.as_str(),
            usb.free_bytes,
            usb.read_only
        ),
        ("USB", "/usb", Some(7456000000), false)
    );
    let net = d.network.expect("network_info");
    assert_eq!(
        (
            net.lan_ipv4.as_deref(),
            net.hostname.as_deref(),
            net.wifi_ipv4
        ),
        (Some("192.168.60.40"), Some("prusa-mini"), None)
    );
    // The MAC as Buddy writes it (`JSON_MAC`, `render.cpp:55`).
    assert_eq!(net.lan_mac.as_deref(), Some("10:9C:70:1A:2B:3C"));
    // The SSID, which the hub shows (D7).
    assert_eq!(net.wifi_ssid.as_deref(), Some("makerspace"));
}

/// A MINI on Buddy 9.1.0 printing: a full telemetry frame as `render_msg` writes it
/// (`render.cpp:128-309`): the job (`:167-178`), `temp_bed`, `target_bed`, `speed`, `flow`
/// (`:182-196`), no X and Y while a job runs (`:216-220`), `axis_z` (`:221`), its one head as
/// tool "0" (`:223-244`; one virtual tool, `iter_tool_count` `:1407-1421`) with a null
/// `consumed_weight` (no ANFC on the MINI, `:280-286`), then `state` (`:307`). Each member is
/// read as Buddy writes it; the head in the tools block (`devices/buddy_tools.rs`); the hub
/// keeps them as
/// numbers for its pages.
#[test]
fn a_mini_on_8_0_2_is_read_as_buddy_writes_it() {
    let mut mini = Printer::new("MINI");
    let t = mini.frame(json!({
        "job_id": 41, "time_printing": 300, "time_remaining": 1200, "progress": 12,
        "temp_bed": 60.1, "target_bed": 60.0, "speed": 100, "flow": 95,
        "axis_z": 1.80,
        "tools": {"0": {"type": "FFF_PRINT_HEAD", "active": true, "nozzle_temp": 214.6,
            "nozzle_target_temp": 215, "heatbreak_fan_rpm": 3010, "print_fan_rpm": 2520,
            "consumed_weight": null}},
        "state": "PRINTING"
    }));
    assert_eq!((t.bed_c, t.bed_target_c), (Some(60.1), Some(60.0)));
    assert_eq!((t.speed_percent, t.flow_percent), (Some(100.0), Some(95.0)));
    assert_eq!(t.position_mm, Some([None, None, Some(1.8)]));
    let job = t.job.as_ref().expect("a job");
    assert_eq!(
        (job.done, job.elapsed_s, job.remaining_s),
        (12, Some(300), Some(1200))
    );
    assert_eq!((t.nozzle_c, t.nozzle_target_c), (Some(214.6), Some(215.0)));
    assert_eq!(
        (t.print_fan_rpm, t.hotend_fan_rpm),
        (Some(2520), Some(3010))
    );
    assert_eq!(t.state, MachineState::Busy);
    // On the hub's tool tree as Buddy wrote the head (`render.cpp:233-244`); a null consumed
    // weight (no ANFC on the MINI, `render.cpp:278-285`) is no member.
    let head = &t.tool_tree["0"];
    assert_eq!(head.get("active"), Some(&json!(true)));
    assert_eq!(head.get("nozzle_temp"), Some(&json!(214.6)));
    assert_eq!(head.get("consumed_weight"), None);
}

/// A MINI printing: a Full frame now and then (Z only while it prints, `render.cpp:216-221`),
/// Reduced ones in between (job, progress, times). Each axis is held as told last, the time
/// left too, and the job's progress stays when the print is over (ours: the page's last print).
#[test]
fn a_printing_mini_tells_z_and_keeps_the_rest() {
    let mut mini = Printer::new("MINI");
    let before = mini.frame(json!({
        "state": "IDLE", "axis_x": 176.4, "axis_y": 24.1, "axis_z": 2.0,
        "tools": {"0": {"type": "FFF_PRINT_HEAD", "active": true, "nozzle_temp": 27.0}}
    }));
    assert_eq!(before.position_mm, at(176.4, 24.1, 2.0));
    let full = mini.frame(json!({
        "state": "PRINTING", "axis_z": 1.8, "job_id": 29, "progress": 5
    }));
    assert_eq!(
        full.position_mm,
        at(176.4, 24.1, 1.8),
        "X and Y as told last"
    );
    assert_eq!(
        full.nozzle_c,
        Some(27.0),
        "no tools in the frame: as told last"
    );
    let short = mini.frame(json!({
        "state": "PRINTING", "job_id": 29, "progress": 6, "time_printing": 800
    }));
    assert_eq!(short.position_mm.and_then(|p| p[2]), Some(1.8));
    assert_eq!(short.job.as_ref().and_then(|j| j.remaining_s), None);
    mini.frame(json!({
        "state": "PRINTING", "job_id": 29, "progress": 6, "time_remaining": 3240
    }));
    let untold = mini.frame(json!({
        "state": "PRINTING", "job_id": 29, "progress": 6, "time_printing": 801
    }));
    assert_eq!(untold.job.as_ref().and_then(|j| j.remaining_s), Some(3240));
    assert_eq!(untold.job.as_ref().and_then(|j| j.elapsed_s), Some(801));
    let higher = mini.frame(json!({"state": "PRINTING", "axis_z": 2.0}));
    assert_eq!(
        higher.position_mm.and_then(|p| p[2]),
        Some(2.0),
        "Z goes on"
    );
    // Stopped, all three told; the job's members as last told.
    let after = mini.frame(json!({
        "state": "STOPPED", "axis_x": 10.0, "axis_y": 20.0, "axis_z": 30.0
    }));
    assert_eq!(after.position_mm, at(10.0, 20.0, 30.0));
    assert_eq!(after.state, MachineState::Idle);
    assert_eq!(
        after.job.as_ref().map(|j| (j.done, j.remaining_s)),
        Some((6, Some(3240))),
        "the hub keeps the job's last values when the print is over (ours: the page's last print)"
    );
    // The next print writes over them.
    let next = mini.frame(json!({"state": "PRINTING", "job_id": 30, "progress": 1}));
    assert_eq!(next.job.as_ref().map(|j| j.done), Some(1));
}

/// X and Y never told: unknown, not 0 (the server writes only what a frame carries).
#[test]
fn x_and_y_never_told_stay_unknown() {
    let t = first(json!({"state": "PRINTING", "axis_z": 1.2}));
    assert_eq!(t.position_mm, Some([None, None, Some(1.2)]));
    assert_eq!(first(json!({"state": "IDLE"})).position_mm, None);
}

/// A reader sees the kept job only while the frame names it: Buddy writes `job_id` in every
/// frame while it has a job (`render.cpp:166-179`; `has_job`, `printer_state.cpp:613-626`:
/// PRINTING, PAUSED, ATTENTION while printing), and none after; the telemetry keeps the job's
/// progress.
#[test]
fn the_kept_job_is_current_only_while_the_frame_names_it() {
    let mut mini = Printer::new("MINI");
    for (frame, current) in [
        (
            json!({"state": "PRINTING", "job_id": 3, "progress": 50}),
            true,
        ),
        (
            json!({"state": "PAUSED", "job_id": 3, "progress": 50}),
            true,
        ),
        (
            json!({"state": "ATTENTION", "job_id": 3, "progress": 50}),
            true,
        ),
        (json!({"state": "FINISHED"}), false),
        (json!({"state": "STOPPED"}), false),
        (json!({"state": "IDLE"}), false),
        (json!({"state": "ERROR"}), false),
    ] {
        let state = frame["state"].clone();
        let mut t = mini.frame(frame);
        assert!(t.job.is_some(), "{state}: kept");
        current_job(&mut t);
        assert_eq!(t.job.is_some(), current, "{state}");
    }
}

/// A printer on Prusa Connect is online while its socket is attached and it is heard (ours:
/// what the page shows, audit D11; `Attached::new` counts as heard). Closed: offline.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn connected_while_the_socket_is_attached(pool: sqlx::PgPool) {
    let store = crate::store::Store::for_test(&pool).await;
    let (space, mini, _) = store
        .add_test_machine("prusa/mini", Some("prusa-connect"))
        .await;
    let online = |m: crate::store::Machine| m.online;
    assert!(!online(store.machine(space, &mini).await.unwrap().unwrap()));
    let socket = Attached::new(&store, mini.clone(), 1);
    assert!(online(store.machine(space, &mini).await.unwrap().unwrap()));
    drop(socket);
    assert!(!online(store.machine(space, &mini).await.unwrap().unwrap()));
}

/// A socket accepted: SEND_INFO follows (Connect's `requestInfo`); not for a socket a newer
/// one replaced meanwhile.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_printer_that_connects_is_asked_for_its_info(pool: sqlx::PgPool) {
    let store = crate::store::Store::for_test(&pool).await;
    let (_, mini, _) = store
        .add_test_machine("prusa/mini", Some("prusa-connect"))
        .await;
    let open = |store: &crate::store::Store| store.lock().unwrap().open_commands(&mini);
    store.lock().unwrap().newest_link.insert(mini.clone(), 2);
    ask_info(store.clone(), mini.clone(), 1).await;
    assert!(open(&store).is_empty(), "socket 1 was replaced by 2");
    ask_info(store.clone(), mini.clone(), 2).await;
    assert_eq!(open(&store), [r#"{"command":"SEND_INFO"}"#]);
}

/// Bed levelling after a print (BUSY, no `job_id`: Buddy's `has_job` is false then,
/// `printer_state.cpp:613-626`) brings the kept job back to no reader; a frame that still
/// names the job is the print.
#[test]
fn busy_after_a_print_is_no_print() {
    let mut mini = Printer::new("MINI");
    let current = |mut t: Telemetry| {
        current_job(&mut t);
        t.job.is_some()
    };
    let printing = json!({"state": "PRINTING", "job_id": 29, "progress": 99});
    assert!(current(mini.frame(printing.clone())));
    assert!(current(mini.frame(json!({"state": "BUSY", "job_id": 29}))));
    assert!(current(mini.frame(printing)));
    assert!(!current(mini.frame(json!({"state": "FINISHED"}))));
    assert!(!current(mini.frame(json!({"state": "IDLE"}))));
    let levelling = mini.frame(json!({"state": "BUSY"}));
    assert!(levelling.job.is_some(), "the telemetry keeps it");
    assert!(!current(levelling), "no print while it levels the bed");
}

/// Buddy 8.0.2 (the owner's MINI): a Full frame (v8.0.2 `render.cpp:181-296`, the head under
/// `tools."0"`), then Reduced ones with only the state (`planner.cpp:554-574`). What the
/// Reduced frame leaves out keeps the Full frame's value; a frame with a new value changes it.
#[test]
fn a_reduced_frame_keeps_what_the_full_one_told() {
    let mut mini = Printer::new("MINI");
    let full = mini.frame(json!({
        "temp_bed": 59.8, "target_bed": 60.0, "speed": 100, "flow": 95,
        "axis_x": 90.0, "axis_y": 90.0, "axis_z": 10.0,
        "tools": {"0": {"type": "FFF_PRINT_HEAD", "active": true, "nozzle_temp": 214.6,
            "nozzle_target_temp": 215, "heatbreak_fan_rpm": 7100, "print_fan_rpm": 0}},
        "state": "IDLE"
    }));
    assert_eq!(
        (full.nozzle_c, full.nozzle_target_c),
        (Some(214.6), Some(215.0))
    );
    assert_eq!((full.bed_c, full.bed_target_c), (Some(59.8), Some(60.0)));
    assert_eq!(
        (full.print_fan_rpm, full.hotend_fan_rpm),
        (Some(0), Some(7100))
    );
    assert!(full.tools.is_empty(), "one head: no list");
    let reduced = mini.frame(json!({"state": "IDLE"}));
    assert_eq!(
        reduced, full,
        "a Reduced frame changes nothing it leaves out"
    );
    // Cooled down: the bed's target 0, the nozzle's null: Buddy writes null only for a target
    // of 0 (`render.cpp:237-241`).
    let cooled = mini.frame(json!({
        "temp_bed": 58.9, "target_bed": 0.0, "speed": 100, "flow": 95, "axis_z": 10.0,
        "tools": {"0": {"type": "FFF_PRINT_HEAD", "active": true, "nozzle_temp": 201.3,
            "nozzle_target_temp": null, "heatbreak_fan_rpm": 7000, "print_fan_rpm": 0}},
        "state": "IDLE"
    }));
    assert_eq!(
        (cooled.nozzle_c, cooled.nozzle_target_c),
        (Some(201.3), Some(0.0))
    );
    assert_eq!((cooled.bed_c, cooled.bed_target_c), (Some(58.9), Some(0.0)));
    assert_eq!(cooled.hotend_fan_rpm, Some(7000));
    assert_eq!(cooled.position_mm, at(90.0, 90.0, 10.0));
    // A flow of 0 is no reading (`printer.hpp:180`, `marlin_printer.cpp:348-350`).
    assert_eq!(
        mini.frame(json!({"state": "IDLE", "flow": 0})).flow_percent,
        None
    );
}

/// Buddy 8's `tools` object with more than one head (an XL): each head in the list; the top
/// is the active head's; slots in front of an MMU (`"0.<n>"`) are no heads.
#[test]
fn the_tools_object_of_8_lists_the_heads() {
    let xl = Printer::new("XL").frame(json!({
        "temp_bed": 60.0, "target_bed": 60.0,
        "tools": {
            "0": {"type": "FFF_PRINT_HEAD", "active": false, "nozzle_temp": 170.0,
                "nozzle_target_temp": 170, "heatbreak_fan_rpm": 0, "print_fan_rpm": 0},
            "1": {"type": "FFF_PRINT_HEAD", "active": true, "nozzle_temp": 215.0,
                "nozzle_target_temp": 215, "heatbreak_fan_rpm": 7000, "print_fan_rpm": 4000},
            "2": null
        },
        "state": "PRINTING"
    }));
    assert_eq!(
        xl.tools
            .iter()
            .map(|h| (h.number, h.nozzle_c, h.active))
            .collect::<Vec<_>>(),
        [(1, Some(170.0), false), (2, Some(215.0), true)]
    );
    assert_eq!((xl.nozzle_c, xl.print_fan_rpm), (Some(215.0), Some(4000)));
    let mmu = Printer::new("MK4S").frame(json!({
        "tools": {
            "0": {"type": "FFF_PRINT_HEAD", "active": true, "nozzle_temp": 215.0,
                "nozzle_target_temp": 215, "heatbreak_fan_rpm": 7000, "print_fan_rpm": 0},
            "0.0": {"active": true, "type": "FFF_FEEDER_SLOT", "consumed_weight": null},
            "0.1": {"active": false, "type": "FFF_FEEDER_SLOT", "consumed_weight": null}
        },
        "state": "IDLE"
    }));
    assert!(mmu.tools.is_empty(), "one head");
    assert_eq!(mmu.nozzle_c, Some(215.0));
}

/// Buddy 9.1.0's spool in INFO (`render.cpp:518-557`) is what the page shows with the
/// telemetry; no spool, none.
#[test]
fn info_names_the_material_the_page_shows() {
    let mut mini = Printer::new("MINI");
    mini.info(json!({"tools": {"0": {"type": "FFF_PRINT_HEAD",
        "material_package_instance": {"class": "FFF", "package": {"class": "FFF",
            "material": {"class": "FFF", "abbreviation": "PETG"}}}}}}));
    let t = mini.frame(json!({"state": "IDLE",
        "tools": {"0": {"type": "FFF_PRINT_HEAD", "active": true, "nozzle_temp": 24.0}}}));
    assert_eq!(t.material.as_deref(), Some("PETG"));
    mini.info(
        json!({"tools": {"0": {"type": "FFF_PRINT_HEAD", "material_package_instance": null}}}),
    );
    assert_eq!(
        mini.frame(json!({"state": "IDLE"})).material,
        None,
        "no spool"
    );
}

/// A report with only the state keeps the temperatures of the one before.
#[test]
fn a_short_report_keeps_what_it_left_out() {
    let mut mini = Printer::new("MINI");
    mini.frame(
        json!({"state": "IDLE", "temp_bed": 23, "axis_x": 1, "axis_y": 2, "axis_z": 3,
        "tools": {"0": {"type": "FFF_PRINT_HEAD", "active": true, "nozzle_temp": 24}}}),
    );
    let short = mini.frame(json!({"state": "IDLE"}));
    assert_eq!(short.nozzle_c, Some(24.0));
    assert_eq!(short.position_mm, at(1.0, 2.0, 3.0));
}

/// A Marlin printer on the agent: its head by PrusaLink's keys at the top of the frame
/// (`auto_telemetry.py:61-65`, `:93-98`), not by Buddy's tools object.
#[test]
fn the_agents_head_by_prusalinks_keys() {
    let t = Printer::agent().frame(
        json!({"job_id":7,"time_printing":600,"time_remaining":900,"progress":40,
        "temp_nozzle":215.3,"temp_bed":60.1,"target_nozzle":215.0,"target_bed":60.0,
        "fan_hotend":7100,"fan_print":5200,"axis_z":1.20,"state":"PRINTING"}),
    );
    assert_eq!((t.nozzle_c, t.nozzle_target_c), (Some(215.3), Some(215.0)));
    assert_eq!((t.bed_c, t.bed_target_c), (Some(60.1), Some(60.0)));
    assert_eq!(
        (t.print_fan_rpm, t.hotend_fan_rpm),
        (Some(5200), Some(7100))
    );
    assert!(t.tool_tree.is_empty());
    assert_eq!(t.job.map(|j| j.done), Some(40));
}

/// A CORE One's chamber and an XL's enclosure as Buddy 9.1.0 writes them (`render.cpp:197-214`).
#[test]
fn the_chamber_and_the_enclosure() {
    let mut core = Printer::new("CoreOne");
    let c = core.frame(json!({"chamber":{"temp":31.5,"target_temp":40,"fan_1_rpm":0,"fan_2_rpm":0,"fan_pwm_target":0,"led_intensity":100},"state":"IDLE"}));
    assert_eq!((c.chamber_c, c.chamber_target_c), (Some(31.5), Some(40.0)));
    assert!(c.tools.is_empty(), "no slot: no list");
    let xl = first(json!({"enclosure":{"temp":28,"fan_rpm":0,"time_in_use":3600},"state":"IDLE"}));
    assert_eq!(xl.chamber_c, Some(28.0));
    // A Reduced frame keeps the reading; a Full one with neither block has none (Buddy writes
    // the enclosure only while one is present, `render.cpp:198`).
    assert_eq!(core.frame(json!({"state": "IDLE"})).chamber_c, Some(31.5));
    assert_eq!(
        core.frame(json!({"state": "IDLE", "temp_bed": 22.0}))
            .chamber_c,
        None
    );
}

async fn call(app: &Router, request: Request<Body>) -> (StatusCode, HeaderMap) {
    let response = app.clone().oneshot(request).await.unwrap();
    (response.status(), response.headers().clone())
}

/// PrusaLink's way in (owner 2026-12-02): `/info` answers 200 without a sign-in, as its
/// `urlopen` needs, and its link takes the code onto Machines → Add.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn prusalinks_check_and_link(pool: sqlx::PgPool) {
    assert!(crate::auth::public("/info"));
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::app(store);
    let (status, _) = call(&app, Request::get("/info").body(Body::empty()).unwrap()).await;
    assert_eq!(status, StatusCode::OK);
    let (status, headers) = call(
        &app,
        Request::get("/add-printer/connect/1.3.1/Q8S5NZ")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert!(status.is_redirection());
    assert_eq!(headers["location"], "/machines/add?code=Q8S5NZ");
}

/// A MINI pointed at this hub registers, shows its code, waits, is added with that
/// code on the website, gets its token, and then shows with its telemetry and profile.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_mini_registers_by_itself(pool: sqlx::PgPool) {
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    let (status, headers) = call(
        &app,
        Request::post("/p/register")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"sn":"CZPX1234X017XC12345","fingerprint":"abc","printer_type":"2.1.0","firmware":"6.3.0"}"#,
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let code = headers["code"].to_str().unwrap().to_owned();
    let ask = || {
        Request::get("/p/register")
            .header("Code", &code)
            .body(Body::empty())
            .unwrap()
    };
    assert_eq!(call(&app, ask()).await.0, StatusCode::ACCEPTED);

    let space = store.default_space().await.unwrap().0;
    assert!(store.pair(space, &code).await.unwrap().is_some());
    let (status, headers) = call(&app, ask()).await;
    assert_eq!(status, StatusCode::OK);
    let token = headers["token"].to_str().unwrap().to_owned();
    // The answer may be lost on the way: the code gets its token again until the
    // printer has reported with it (registrator.cpp:233).
    let (status, again) = call(&app, ask()).await;
    assert_eq!(
        (status, again["token"].to_str().unwrap()),
        (StatusCode::OK, token.as_str())
    );

    let (status, first) = call(
        &app,
        Request::post("/p/telemetry")
            .header("Token", &token)
            .header("Fingerprint", "abc")
            .header("User-Agent-Version", "8.0.2+0.LOCAL")
            .body(Body::from(
                r#"{"progress":42,"temp_bed":60.1,"target_bed":60,"tools":{"0":{"type":"FFF_PRINT_HEAD","active":true,"nozzle_temp":214.9,"nozzle_target_temp":null,"heatbreak_fan_rpm":0,"print_fan_rpm":0,"consumed_weight":null}},"state":"PRINTING","job_id":1}"#,
            ))
            .unwrap(),
    )
    .await;
    // A print it runs (Buddy writes `job_id` while it has one, printer_state.cpp:613-626)
    // that the hub does not know: it asks which file it is (SEND_JOB_INFO), and Buddy tells.
    assert_eq!(status, StatusCode::OK);
    let job_info = store.lock().unwrap().job_info_asked.get(&token).copied();
    assert_eq!(job_info, Some(1));
    let asked: u64 = first["command-id"].to_str().unwrap().parse().unwrap();
    let told = Request::post("/p/events")
        .header("Token", &token)
        .body(Body::from(
            json!({"event": "JOB_INFO", "command_id": asked, "job_id": 1, "state": "PRINTING",
                "data": {"state": "PRINTING", "path": "/usb/PART~1.GCO", "display_name": "part.gcode"}})
            .to_string(),
        ))
        .unwrap();
    assert_eq!(call(&app, told).await.0, StatusCode::NO_CONTENT);
    assert_eq!(
        call(&app, ask()).await.0,
        StatusCode::NOT_FOUND,
        "its first report spends the code"
    );
    let machines = store.machines(space).await.unwrap();
    let mini = &machines[0];
    assert_eq!(mini.name, "Original Prusa MINI/+ 2345");
    assert_eq!(mini.link, "prusa-connect");
    assert!(
        token.len() <= 20,
        "CONNECT_TOKEN_LEN is 20 (printer.hpp:197)"
    );
    assert_eq!(
        mini.telemetry.as_ref().unwrap().firmware.as_deref(),
        Some("Prusa firmware 8.0.2+0.LOCAL")
    );
    assert_eq!(mini.profile.as_deref(), Some("prusa/mini"));
    let telemetry = mini.telemetry.as_ref().unwrap();
    assert_eq!(telemetry.state, MachineState::Busy);
    assert_eq!(telemetry.nozzle_c, Some(214.9));
    assert_eq!(telemetry.job.as_ref().unwrap().done, 42);
    // A Reduced frame (the state and the job only): the temperatures stay as told, and the
    // history the chart draws holds what the page shows.
    let (status, _) = call(
        &app,
        Request::post("/p/telemetry")
            .header("Token", &token)
            .body(Body::from(
                r#"{"state":"PRINTING","progress":43,"job_id":1}"#,
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let kept = store.machines(space).await.unwrap()[0]
        .telemetry
        .clone()
        .unwrap();
    assert_eq!(
        (kept.nozzle_c, kept.bed_c, kept.bed_target_c),
        (Some(214.9), Some(60.1), Some(60.0))
    );
    assert_eq!(kept.job.as_ref().unwrap().done, 43);
    let history = store.history(space, &mini.id, 600).await.unwrap();
    assert_eq!(
        (history[0].nozzle, history[0].bed, history[0].bed_target),
        (Some(214.9), Some(60.1), Some(60.0))
    );

    // A command from the website goes back as the answer to its next telemetry, and the
    // printer tells how it went.
    let mini_id = mini.id.clone();
    let link = store.link_of(space, &mini_id).await.unwrap();
    let id = store
        .lock()
        .unwrap()
        .queue_command(link.as_deref(), &mini_id, "Home", "G28")
        .unwrap();
    let report = || {
        Request::post("/p/telemetry")
            .header("Token", &token)
            .body(Body::from(r#"{"state":"IDLE"}"#))
            .unwrap()
    };
    let (status, headers) = call(&app, report()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["command-id"], id.to_string().as_str());
    assert_eq!(headers["content-type"], "text/x.gcode");
    assert_eq!(
        call(&app, report()).await.0,
        StatusCode::NO_CONTENT,
        "one at a time"
    );
    let finished = Request::post("/p/events")
        .header("Token", &token)
        .body(Body::from(format!(
            r#"{{"event":"FINISHED","command_id":{id},"state":"IDLE"}}"#
        )))
        .unwrap();
    assert_eq!(call(&app, finished).await.0, StatusCode::NO_CONTENT);
    let machines = store.machines(space).await.unwrap();
    assert_eq!(machines[0].commands[0].state, CommandState::Finished);
    // Idle again: the stored telemetry keeps the job's members, and no reader of the machine
    // sees a print (no `job_id` in the frame, `crate::devices::connect_job`).
    assert_eq!(
        store
            .last_telemetry(&token)
            .await
            .unwrap()
            .and_then(|t| t.job)
            .map(|j| j.done),
        Some(43)
    );
    assert_eq!(machines[0].telemetry.as_ref().unwrap().job, None);

    let unknown = Request::post("/p/telemetry")
        .header("Token", "nope")
        .body(Body::from(r#"{"state":"IDLE"}"#))
        .unwrap();
    assert_eq!(call(&app, unknown).await.0, StatusCode::UNAUTHORIZED);
    let unknown_info = Request::post("/p/events")
        .header("Token", "nope")
        .body(Body::from(r#"{"event":"INFO","data":{"tools":{"0":{}}}}"#))
        .unwrap();
    assert_eq!(call(&app, unknown_info).await.0, StatusCode::UNAUTHORIZED);
    let sessions = || {
        let mut ids: Vec<String> = store
            .lock()
            .unwrap()
            .connect_tools
            .keys()
            .cloned()
            .collect();
        ids.sort();
        ids
    };
    assert_eq!(
        sessions(),
        vec![mini_id.clone()],
        "none for an unknown token"
    );
    assert!(store.remove_machine(space, &mini_id).await.unwrap());
    assert!(sessions().is_empty(), "gone with its machine");
}

/// Mesh bed leveling on a MINI over Prusa Connect: shown in its Controls to whoever may operate
/// it, a G frame, its id as 8 hex digits, then `G28\r\nG29`; over HTTP the same G-code as the
/// answer. The G-code is what Prusa Connect's server sends for it, not Buddy's own menu code,
/// by the owner's decision (2026-11-24, #203: "ja, doe het zo").
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn mesh_bed_leveling_goes_out_as_the_server_sends_it(pool: sqlx::PgPool) {
    use http_body_util::BodyExt;
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    let (_, id, token) = store
        .add_test_machine("prusa/mini", Some("prusa-connect"))
        .await;
    crate::auth::tester_may_operate(&store, &id).await;
    let page = app
        .clone()
        .oneshot(
            Request::get(format!("/machines/{id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let html = page.into_body().collect().await.unwrap().to_bytes();
    assert!(
        String::from_utf8_lossy(&html)
            .contains(r#"<button name="action" value="probe-bed">Mesh bed leveling</button>"#),
        "the button in Controls"
    );
    let press = Request::post(format!("/machines/{id}/command"))
        .header("content-type", "application/x-www-form-urlencoded")
        .header("x-requested-with", "fetch")
        .body(Body::from("action=probe-bed"))
        .unwrap();
    assert_eq!(call(&app, press).await.0, StatusCode::NO_CONTENT);
    let answer = app
        .clone()
        .oneshot(
            Request::post("/p/telemetry")
                .header("Token", &token)
                .body(Body::from(r#"{"state":"IDLE"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(answer.status(), StatusCode::OK);
    assert_eq!(answer.headers()["content-type"], "text/x.gcode");
    let sent: u32 = answer.headers()["command-id"]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    let ws = command_of(answer).await.expect("a command");
    assert_eq!(ws, format!("G{sent:08x}G28\r\nG29"));
    let space = store.default_space().await.unwrap().0;
    let machine = store.machine(space, &id).await.unwrap().unwrap();
    assert_eq!(machine.commands[0].label, "Mesh bed leveling");
}

/// An INFO event as a MINI sends it: its details are kept, its Prusa Link key is not.
#[test]
fn info_becomes_details_without_secrets() {
    let info: Value = serde_json::from_str(
        r#"{"firmware":"8.0.2+12345","printer_type":"2.1.0","sn":"CZPX1234","api_key":"secret",
            "storages":[{"mountpoint":"/usb","type":"USB","read_only":false,"free_space":30537007104,"is_sfn":true}],
            "network_info":{"lan_ipv4":"192.168.1.64","hostname":"mini"},
            "tools":{"0":{"type":"FFF_PRINT_HEAD","features":{"nozzle_diameter":0.40},
              "material_package_instance":{"class":"FFF","package":{"class":"FFF","material":{"class":"FFF","abbreviation":"PETG"}}}}}}"#,
    )
    .unwrap();
    let details = to_details(&info);
    assert_eq!(details.serial.as_deref(), Some("CZPX1234"));
    assert_eq!(details.material.as_deref(), Some("PETG"));
    assert_eq!(details.storages[0].free_bytes, Some(30_537_007_104));
    assert_eq!(details.network.unwrap().hostname.as_deref(), Some("mini"));
    assert!(
        !serde_json::to_string(&to_details(&info))
            .unwrap()
            .contains("secret")
    );
}

/// The nozzle at the top level of INFO, as PrusaLink sends it for the agent's printers
/// (`sdk_augmentation/printer.py:55`), or per head as Buddy 9.1.0 writes it; `printer_type`
/// only as Buddy's string (`render.cpp:394`): as numbers it is no type.
#[test]
fn info_gives_the_nozzle_in_either_references_shape() {
    let prusalink = to_details(&json!({"nozzle_diameter": 0.6, "printer_type": "2.1.0"}));
    assert_eq!(
        (prusalink.nozzle_mm, prusalink.printer_type.as_deref()),
        (Some(0.6), Some("2.1.0"))
    );
    let numbers: Value = serde_json::from_str(
        r##"{"firmware":"8.0.1+12","type":1,"version":3,"subversion":1,
            "tools":{"0":{"type":"FFF_PRINT_HEAD","features":{"nozzle_diameter":0.60},
              "material_package_instance":{"package":{"material":{"abbreviation":"PETG"}}}}}}"##,
    )
    .unwrap();
    let d = to_details(&numbers);
    assert_eq!(
        (d.nozzle_mm, d.material.as_deref(), d.printer_type),
        (Some(0.6), Some("PETG"), None)
    );
}

/// The Prusa Connect SDK itself (the reference client) registers, is paired, gets its token,
/// links over `/p/ws`, reports, and runs the G-code the hub gives it. Needs the SDK's Python:
/// `PRUSA_SDK_PYTHON` (a venv with `pip install -e reference/Prusa-Connect-SDK-Printer`).
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn the_prusa_sdk_links_over_p_ws(pool: sqlx::PgPool) {
    use tokio::io::AsyncBufReadExt;
    let Ok(python) = std::env::var("PRUSA_SDK_PYTHON") else {
        eprintln!("PRUSA_SDK_PYTHON not set: the SDK run is skipped");
        return;
    };
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .await
        .unwrap();
    });
    let script = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../scripts/prusa-sdk/link.py"
    );
    let mut child = tokio::process::Command::new(python)
        .args([script, "127.0.0.1", &port.to_string()])
        .stdout(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut lines = tokio::io::BufReader::new(child.stdout.take().unwrap()).lines();
    let mut next = async || {
        tokio::time::timeout(std::time::Duration::from_secs(30), lines.next_line())
            .await
            .expect("the SDK went quiet")
            .unwrap()
            .expect("the SDK ended")
    };
    let code = next()
        .await
        .strip_prefix("CODE ")
        .expect("a code first")
        .to_owned();
    let space = store.default_space().await.unwrap().0;
    let (machine, _) = store.pair(space, &code).await.unwrap().expect("paired");
    // Its MK3S type (`1.3.1`) is kept, so its files go to PrusaLink's own storage.
    let paired = store.machine(space, &machine).await.unwrap().unwrap();
    assert!(prusalink(&paired) && sdk_storage(&paired));
    assert_eq!(next().await, "TOKEN");
    assert_eq!(next().await, "LINKED");
    let id = store
        .lock()
        .unwrap()
        .queue_command(Some("prusa-connect"), &machine, "test", "M115");
    assert!(id.is_some(), "the hub takes a command for it");
    assert_eq!(
        next().await,
        "GOT M115",
        "the G-code reached the SDK over /p/ws"
    );
}

/// A GRBL laser's settings (part 4) from its `INFO`; none when it told none.
#[test]
fn a_lasers_settings_from_its_info() {
    let s = grbl_settings(
        &json!({"type": "grbl.laser", "max_power": 1000, "laser_mode": true,
        "travel_x": 400.0, "travel_y": 430.0, "travel_z": 0.0}),
    )
    .unwrap();
    assert_eq!(s.max_power, Some(1000.0));
    assert_eq!(s.laser_mode, Some(true));
    assert_eq!(s.travel_mm, Some([400.0, 430.0, 0.0]));
    assert_eq!(grbl_settings(&json!({"type": "grbl.laser"})), None);
}

/// Our agent's Marlin says its `busy:` keepalive; a Buddy's frame is not read for it.
#[test]
fn an_agents_firmware_busy_is_taken_in() {
    let mut marlin = Printer::agent();
    assert!(
        marlin
            .frame(json!({"state": "IDLE", "firmware_busy": true}))
            .firmware_busy
    );
    assert!(
        !marlin
            .frame(json!({"state": "IDLE", "firmware_busy": false}))
            .firmware_busy
    );
    let mut buddy = Printer::new("MINI");
    assert!(
        !buddy
            .frame(json!({"state": "IDLE", "firmware_busy": true}))
            .firmware_busy
    );
}

/// A laser's frame: its state and machine position; its settings from the session (`INFO`).
#[test]
fn a_lasers_telemetry_is_taken_in() {
    let mut laser = Printer::new("grbl.laser");
    laser.session.grbl = grbl_settings(&json!({"max_power": 1000, "laser_mode": true}));
    let t = laser
        .frame(json!({"state": "IDLE", "axis_x": 12.5, "axis_y": 40.0, "machine_state": "Idle"}));
    assert_eq!(t.state, MachineState::Idle);
    assert_eq!(
        t.position_mm.map(|p| [p[0], p[1]]),
        Some([Some(12.5), Some(40.0)])
    );
    assert_eq!(t.grbl.as_ref().and_then(|g| g.max_power), Some(1000.0));
    let t = laser.frame(json!({"state": "ATTENTION", "machine_state": "Door"}));
    assert_eq!(t.state, MachineState::Attention);
    assert_eq!(
        t.position_mm.map(|p| [p[0], p[1]]),
        Some([Some(12.5), Some(40.0)]),
        "kept"
    );
}

/// A power supply's frame (part 11): the nine keys as the agent sends them; a frame without
/// them keeps the last reading, one with a key missing or of another type is no reading.
#[test]
fn a_power_supplys_telemetry_is_taken_in() {
    let mut psu = Printer::new("riden.rd6006");
    let keys = json!({"state": "BUSY", "voltage_set": 5.0, "current_set": 3.0,
        "voltage_out": 4.99, "current_out": 0.412, "power_out": 2.05, "voltage_in": 24.1,
        "output_on": true, "output_mode": 0, "protection": 0});
    let t = psu.frame(keys.clone());
    assert_eq!(t.state, MachineState::Busy);
    let want = maker_connect_protocol::PsuReading {
        voltage_set: 5.0,
        current_set: 3.0,
        voltage_out: 4.99,
        current_out: 0.412,
        power_out: 2.05,
        voltage_in: 24.1,
        output_on: true,
        output_mode: 0,
        protection: 0,
        over_voltage_protection: None,
        over_current_protection: None,
    };
    assert_eq!(t.psu.as_ref(), Some(&want));
    let t = psu.frame(json!({"state": "BUSY"}));
    assert_eq!(t.psu.as_ref(), Some(&want), "kept");
    let mut partial = keys.clone();
    partial.as_object_mut().unwrap().remove("protection");
    assert_eq!(psu_reading(&partial), None);
    let mut wrong = keys;
    wrong["output_on"] = json!(1);
    assert_eq!(psu_reading(&wrong), None);
}

/// A ZOYI meter's frame (part 16, step 3): its answers as read; a frame without them keeps the last.
#[test]
fn a_meters_telemetry_is_taken_in() {
    let mut meter = Printer::new(OPENOSC_AGENT);
    let t = meter.frame(
        json!({"state": "IDLE", "dmm_result": "0,1.234,0,,0,1,1,0,0,7,99",
        "dmm_temperature_unit": "C", "generator": {"OUTP?": "0"},
        "scope_state": {"TIM:SCAL?": "1e-3"}, "scope_measurements": {"CHAN1": "1,2"}}),
    );
    let want = maker_connect_protocol::OpenOscReading {
        dmm_result: Some("0,1.234,0,,0,1,1,0,0,7,99".into()),
        dmm_temperature_unit: Some("C".into()),
        generator: Some([("OUTP?".to_owned(), "0".to_owned())].into()),
        scope_state: Some([("TIM:SCAL?".to_owned(), "1e-3".to_owned())].into()),
        scope_measurements: Some([("CHAN1".to_owned(), "1,2".to_owned())].into()),
        ..Default::default()
    };
    assert_eq!(t.openosc.as_ref(), Some(&want));
    let t = meter.frame(json!({"state": "IDLE"}));
    assert_eq!(t.openosc.as_ref(), Some(&want), "kept");
}

/// A scale on the agent (part 8): its three keys; a frame without them keeps the last.
#[test]
fn a_scales_telemetry_is_taken_in() {
    let mut scale = Printer::new("dymo.m-scale");
    let t = scale.frame(
        json!({"state": "IDLE", "weight": 1324.0, "weight_unit": "g",
        "scale_status": 4}),
    );
    let r = t.scale.clone().unwrap();
    assert_eq!((r.status, r.unit_name.as_str(), r.weight), (4, "g", 1324.0));
    assert_eq!(scale.frame(json!({"state": "IDLE"})).scale, t.scale, "kept");
    assert_eq!(
        scale_reading(&json!({"weight": 1.0, "weight_unit": "g"})),
        None
    );
}

/// A cell tester's frame (part 12): `cells` as the charger sent them; a frame without keeps them.
#[test]
fn a_cell_testers_slots_are_taken_in() {
    let mut mcc = Printer::new("megacell.charger");
    let cell = json!({"CiD":0,"VlT":3.85,"AmP":0,"CaP":0.00,"CCa":0.00,"StS":"Regular Cell","esr":0.00,"AcL":0.00,"DiC":1,"CoC":0,"TmP":7.74,"ChC":false,"CcO":1,"DcO":1,"MaV":4.24,"StV":3.70,"MiV":2.80,"GiD":0,"StT":"Not Set"});
    let t = mcc.frame(json!({"state": "IDLE", "cells": [cell]}));
    let cells = t.cells.clone().unwrap();
    assert_eq!(
        (cells[0].vlt, cells[0].sts.as_str()),
        (3.85, "Regular Cell")
    );
    assert_eq!(mcc.frame(json!({"state": "IDLE"})).cells, t.cells, "kept");
}

/// A door controller (part 7) registers as `maker-connect.door-controller`: no machine, its own
/// firmware (not the agent's), its `lock_count` from `INFO` and its `locks` from its telemetry,
/// as its firmware sends them (`firmware/door-controller/src/render.rs`).
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_door_controller_is_no_machine_and_tells_its_locks(pool: sqlx::PgPool) {
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    let (status, headers) = call(
        &app,
        Request::post("/p/register")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"sn":"489D31414B28","fingerprint":"fp","printer_type":"maker-connect.door-controller","firmware":"0.1.0"}"#,
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let code = headers["code"].to_str().unwrap().to_owned();
    let space = store.default_space().await.unwrap().0;
    let (id, name) = store.pair(space, &code).await.unwrap().unwrap();
    assert_eq!(name, "Door controller 4B28");
    assert_eq!(
        store.kind_of(space, &id).await.unwrap(),
        Some(MachineKind::DoorController)
    );
    assert!(store.machines(space).await.unwrap().is_empty());
    let (status, headers) = call(
        &app,
        Request::get("/p/register")
            .header("Code", &code)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let token = headers["token"].to_str().unwrap().to_owned();

    let info = Request::post("/p/events")
        .header("Token", &token)
        .header("Fingerprint", "fp")
        .header("User-Agent-Version", "0.1.0")
        .body(Body::from(
            r#"{"data":{"firmware":"0.1.0","printer_type":"maker-connect.door-controller","sn":"489D31414B28","fingerprint":"fp","lock_count":6,"extensions":["door.lock"]},"state":"IDLE","event":"INFO"}"#,
        ))
        .unwrap();
    assert_eq!(call(&app, info).await.0, StatusCode::NO_CONTENT);
    let (status, _) = call(
        &app,
        Request::post("/p/telemetry")
            .header("Token", &token)
            .header("Fingerprint", "fp")
            .header("User-Agent-Version", "0.1.0")
            .body(Body::from(
                r#"{"locks":[{"lock":0,"door":"closed","resting_s":0},{"lock":1,"door":null,"resting_s":7}],"state":"IDLE"}"#,
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "nothing for it to do");
    let (board, _) = store.machine_by_token(&token).await.unwrap().unwrap();
    let details = board.details.as_ref().unwrap();
    assert_eq!(details.lock_count, Some(6));
    assert_eq!(details.extensions, ["door.lock"]);
    assert_eq!(details.agent_id, None);
    let telemetry = board.telemetry.as_ref().unwrap();
    assert_eq!(telemetry.state, MachineState::Idle);
    assert_eq!(
        telemetry.firmware.as_deref(),
        Some("Door controller firmware 0.1.0")
    );
    use maker_connect_protocol::{DoorReading, LockState};
    assert_eq!(
        telemetry.locks.as_deref(),
        Some(
            &[
                LockState {
                    lock: 0,
                    door: Some(DoorReading::Closed),
                    resting_s: 0
                },
                LockState {
                    lock: 1,
                    door: None,
                    resting_s: 7
                },
            ][..]
        )
    );

    // The door log (part 7, "When"): a door's change on a lock with a switch fitted is an
    // event; one without a switch, an unreadable input, the same reading again are not.
    let report = |doors: &str| {
        Request::post("/p/telemetry")
            .header("Token", &token)
            .header("Fingerprint", "fp")
            .header("User-Agent-Version", "0.1.0")
            .body(Body::from(format!(r#"{{"locks":{doors},"state":"IDLE"}}"#)))
            .unwrap()
    };
    let doors = |a: &str, b: &str| {
        format!(r#"[{{"lock":0,"door":{a},"resting_s":0}},{{"lock":1,"door":{b},"resting_s":0}}]"#)
    };
    call(&app, report(&doors(r#""open""#, r#""open""#))).await;
    assert!(
        store.events(space, Some(&id), 10).await.unwrap().is_empty(),
        "no switch fitted yet"
    );
    assert!(store.set_lock_switch(space, &id, 0, true).await.unwrap());
    assert!(store.set_lock_switch(space, &id, 1, true).await.unwrap());
    call(&app, report(&doors(r#""closed""#, "null"))).await;
    call(&app, report(&doors(r#""closed""#, r#""closed""#))).await;
    call(&app, report(&doors(r#""open""#, r#""closed""#))).await;
    let log: Vec<(String, u64)> = store
        .events(space, Some(&id), 10)
        .await
        .unwrap()
        .into_iter()
        .map(|e| (e.kind, e.data["lock"].as_u64().unwrap()))
        .collect();
    assert_eq!(
        log,
        [("door.opened".to_owned(), 0), ("door.closed".to_owned(), 0)],
        "newest first; lock 1 came back from unreadable, which is no change"
    );
}

/// An agent's cameras device (part 5) registers as `maker-connect.cameras`: no machine. It pairs,
/// its token takes a camera's registration, and it is in no list of machines.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn an_agents_cameras_device_is_no_machine(pool: sqlx::PgPool) {
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    let (status, headers) = call(
        &app,
        Request::post("/p/register")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"sn":"MC00112233445566CC","fingerprint":"fp","printer_type":"maker-connect.cameras","firmware":"0.3.0"}"#,
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let code = headers["code"].to_str().unwrap().to_owned();
    let space = store.default_space().await.unwrap().0;
    let (id, name) = store.pair(space, &code).await.unwrap().unwrap();
    assert_eq!(name, "Cameras 66CC");
    assert_eq!(
        store.kind_of(space, &id).await.unwrap(),
        Some(MachineKind::Cameras)
    );
    assert!(store.machines(space).await.unwrap().is_empty());
    // `/p/camera` is the module `cameras`'s (`cameras/agent.rs:19`).
    #[cfg(feature = "cameras")]
    {
        let (_, headers) = call(
            &app,
            Request::get("/p/register")
                .header("Code", &code)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        let token = headers["token"].to_str().unwrap().to_owned();
        let (status, headers) = call(
        &app,
        Request::post("/p/camera")
            .header("Token", &token)
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"fingerprint": "c8590ee0b141d78980f57878e22b507f16fdf0c62ac32fbfc496aa502899d85f",
                    "config": {"name": "USB camera", "camera_id": "usb-1"}})
                .to_string(),
            ))
            .unwrap(),
    )
    .await;
        assert_eq!(status, StatusCode::OK);
        assert!(headers.contains_key("token"));
    }
}

/// An SCPI instrument on the agent (part 14, #319) registers as `scpi.instrument`: a test
/// instrument; its `*IDN?` answer in INFO is kept as sent, one string.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn an_scpi_instrument_registers_and_keeps_its_idn(pool: sqlx::PgPool) {
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    let (status, headers) = call(
        &app,
        Request::post("/p/register")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"sn":"MCC1F961558B8A7777","fingerprint":"fp","printer_type":"scpi.instrument","firmware":"0.3.0"}"#,
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let code = headers["code"].to_str().unwrap().to_owned();
    let space = store.default_space().await.unwrap().0;
    assert!(store.pair(space, &code).await.unwrap().is_some());
    let machine = store.machines(space).await.unwrap()[0].clone();
    assert_eq!(machine.kind, MachineKind::Instrument);
    assert_eq!(machine.name, "SCPI instrument 7777");
    assert_eq!(wants(SCPI_AGENT), ["type.string", "agent.id", "scpi.idn"]);
    let (_, headers) = call(
        &app,
        Request::get("/p/register")
            .header("Code", &code)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    let token = headers["token"].to_str().unwrap().to_owned();
    call(
        &app,
        Request::post("/p/events")
            .header("Token", &token)
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"event": "INFO", "state": "IDLE", "data": {
                    "type": "scpi.instrument", "sn": "MCC1F961558B8A7777", "firmware": "0.3.0",
                    "idn": "ACME,Model 1,SN42,1.0\n"}})
                .to_string(),
            ))
            .unwrap(),
    )
    .await;
    let details = store.machines(space).await.unwrap()[0]
        .details
        .clone()
        .unwrap();
    assert_eq!(details.idn.as_deref(), Some("ACME,Model 1,SN42,1.0\n"));
}

/// A ZOYI meter on the agent (part 16) registers as `openosc.meter`, an instrument; its `*IDN?`,
/// `SYST:CAP?` and `SYST:MODE?` answers in INFO are kept as sent (the firmware's own, from
/// `scripts/openosc-audit/expected.json`).
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_zoyi_meter_registers_and_keeps_what_it_said(pool: sqlx::PgPool) {
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    let (status, headers) = call(
        &app,
        Request::post("/p/register")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"sn":"MCC1F961558B8A7706","fingerprint":"fp","printer_type":"openosc.meter","firmware":"0.3.0"}"#,
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let code = headers["code"].to_str().unwrap().to_owned();
    let space = store.default_space().await.unwrap().0;
    assert!(store.pair(space, &code).await.unwrap().is_some());
    let machine = store.machines(space).await.unwrap()[0].clone();
    assert_eq!(machine.kind, MachineKind::Instrument);
    assert_eq!(machine.name, "ZOYI meter 7706");
    assert_eq!(
        wants(OPENOSC_AGENT),
        [
            "type.string",
            "agent.id",
            "scpi.idn",
            "openosc.info",
            "openosc.telemetry",
            "openosc.set_value",
            "openosc.stream"
        ]
    );
    let (_, headers) = call(
        &app,
        Request::get("/p/register")
            .header("Code", &code)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    let token = headers["token"].to_str().unwrap().to_owned();
    let cap = "MODEL=ZT706S,FW=VERSION,CHAN=2,REC=524288,GEN=SERIAL,DMM=66000,INTL=AUTO,PAR=1,UPL=1,INST=1,DATA=WAVE;ENV;VIEW;MEAS;SPEC;BODE;DEC;CONT;MENU;LOOKS;BODECTL,CAL=ZERO;GAIN;INT";
    call(
        &app,
        Request::post("/p/events")
            .header("Token", &token)
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"event": "INFO", "state": "IDLE", "data": {
                    "type": "openosc.meter", "sn": "MCC1F961558B8A7706", "firmware": "0.3.0",
                    "idn": "OpenOSC,DS1052,SERIAL,VERSION", "scpi_capabilities": cap,
                    "instrument_mode": "SCOP"}})
                .to_string(),
            ))
            .unwrap(),
    )
    .await;
    let details = store.machines(space).await.unwrap()[0]
        .details
        .clone()
        .unwrap();
    assert_eq!(
        details.idn.as_deref(),
        Some("OpenOSC,DS1052,SERIAL,VERSION")
    );
    assert_eq!(details.scpi_capabilities.as_deref(), Some(cap));
    assert_eq!(details.instrument_mode.as_deref(), Some("SCOP"));
    // Its own page (steps 4 and 5), and a setting from it goes as part 16's `SET_VALUE`.
    let id = store.machines(space).await.unwrap()[0].id.clone();
    crate::auth::tester_may_operate(&store, &id).await;
    let page = app
        .clone()
        .oneshot(
            Request::get(format!("/machines/{id}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(page.status(), StatusCode::OK);
    let html = http_body_util::BodyExt::collect(page.into_body())
        .await
        .unwrap()
        .to_bytes();
    let html = String::from_utf8_lossy(&html);
    assert!(html.contains(r#"data-view="DMM""#), "the meter's page");
    assert!(html.contains(r#"value="meter-dmm_hold""#), "its controls");
    if let Ok(out) = std::env::var("MC_METER_PAGE_OUT") {
        std::fs::write(out, html.as_bytes()).unwrap();
    }
    let press = Request::post(format!("/machines/{id}/command"))
        .header("content-type", "application/x-www-form-urlencoded")
        .header("x-requested-with", "fetch")
        .body(Body::from("action=meter-dmm_hold&text=1"))
        .unwrap();
    assert_eq!(call(&app, press).await.0, StatusCode::NO_CONTENT);
    let machine = store.machine(space, &id).await.unwrap().unwrap();
    assert_eq!(machine.commands[0].label, "dmm_hold on");
    let start = Request::post(format!("/machines/{id}/meter-log/start"))
        .header("x-requested-with", "fetch")
        .body(Body::empty())
        .unwrap();
    assert_eq!(call(&app, start).await.0, StatusCode::NO_CONTENT);
}

/// An OpenEPaperLink radio on the agent (part 15, #316) registers as `oepl.radio`, its type kept,
/// as a display; its state byte's name comes in `machine_state`.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn an_oepl_radio_registers(pool: sqlx::PgPool) {
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    let (status, headers) = call(
        &app,
        Request::post("/p/register")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"sn":"MCC1F961558B8A0E91","fingerprint":"fp","printer_type":"oepl.radio","firmware":"0.5.0"}"#,
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let code = headers["code"].to_str().unwrap().to_owned();
    let space = store.default_space().await.unwrap().0;
    assert!(store.pair(space, &code).await.unwrap().is_some());
    // No machine (owner, 2026-12-08): a display, in Space → Displays and in no machine list.
    assert!(store.machines(space).await.unwrap().is_empty());
    let machine = store.displays(space).await.unwrap()[0].clone();
    assert_eq!(machine.kind, MachineKind::Display);
    assert_eq!(machine.name, "OpenEPaperLink radio 0E91");
    assert_eq!(
        machine.details.unwrap().printer_type.as_deref(),
        Some(OEPL_AGENT)
    );
    assert_eq!(wants(OEPL_AGENT), ["type.string", "agent.id"]);
    let t = Printer::new(OEPL_AGENT).frame(json!({"state": "IDLE", "machine_state": "online"}));
    assert_eq!(t.state, MachineState::Idle);
    assert_eq!(t.comm_state.as_deref(), Some("online"));

    // Step 2: a tag that checked in (the one seen on .67, 2026-12-09) is kept under its radio
    // and listed on Space → Displays with its type from OpenEPaperLink's `58.json`.
    let ask = Request::get("/p/register")
        .header("Code", &code)
        .body(Body::empty())
        .unwrap();
    let (_, headers) = call(&app, ask).await;
    let token = headers["token"].to_str().unwrap().to_owned();
    let tag = json!({"mac": "7823235793115101", "lqi": 58, "rssi": -65, "temperature": 0,
        "battery_mv": 3116, "hw_type": 0x58, "wakeup_reason": 0, "capabilities": 0,
        "sw_version": 0, "channel": 0, "last_seen": crate::store::now()});
    let (status, _) = call(
        &app,
        Request::post("/p/telemetry")
            .header("Token", &token)
            .header("Fingerprint", "fp")
            .body(Body::from(
                json!({"state": "IDLE", "machine_state": "online", "oepl_tags": [tag]}).to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let tags = store.oepl_tags(space).await.unwrap();
    assert_eq!(tags.len(), 1);
    assert_eq!(tags[0].0, machine.id);
    assert_eq!(
        (
            tags[0].1.mac.as_str(),
            tags[0].1.hw_type,
            tags[0].1.battery_mv,
            tags[0].1.rssi
        ),
        ("7823235793115101", 0x58, 3116, -65)
    );
    let page = crate::pages::space_page::displays_tab(&store, space).await;
    assert!(page.contains("7823235793115101"), "{page}");
    assert!(
        page.contains("TLSR BW 2.13&quot; 256×128, white black"),
        "{page}"
    );
    assert!(page.contains("RSSI -65, LQI 58, 3.116V"), "{page}");
}

/// A power supply on the agent (part 11) registers as `riden.rd6006`: a power supply, named
/// "Riden RD6006" and the end of its serial, its type kept in its details.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_power_supply_on_the_agent_registers_as_one(pool: sqlx::PgPool) {
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    let (status, headers) = call(
        &app,
        Request::post("/p/register")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"sn":"MCC1F961558B8A245C","fingerprint":"fp","printer_type":"riden.rd6006","firmware":"0.2.0"}"#,
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let code = headers["code"].to_str().unwrap().to_owned();
    let space = store.default_space().await.unwrap().0;
    assert!(store.pair(space, &code).await.unwrap().is_some());
    let psu = store.machines(space).await.unwrap()[0].clone();
    assert_eq!(psu.kind, MachineKind::Psu);
    assert_eq!(psu.name, "Riden RD6006 245C");
    assert!(psu_agent(&psu));
    // A scale (part 8) registers as a scale.
    let (_, headers) = call(
        &app,
        Request::post("/p/register")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"sn":"MCC1F961558B8A9999","fingerprint":"fp2","printer_type":"dymo.m-scale","firmware":"0.2.0"}"#,
            ))
            .unwrap(),
    )
    .await;
    let code = headers["code"].to_str().unwrap().to_owned();
    assert!(store.pair(space, &code).await.unwrap().is_some());
    let machines = store.machines(space).await.unwrap();
    let scale = machines
        .iter()
        .find(|m| m.kind == MachineKind::Scale)
        .unwrap();
    assert_eq!(scale.name, "DYMO M-series scale 9999");
}

/// A MegaCell on the agent (part 12) registers as a cell tester with no profile; the `ChT` of its
/// `who_am_i` in `INFO`'s `firmware_info` picks V1 (`MCCReg`) or Pro (`MCCPro`), as megacnc tells
/// them apart (`tasks.py:176-178`).
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_megacell_is_recognised_by_its_cht(pool: sqlx::PgPool) {
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    let space = store.default_space().await.unwrap().0;
    let (status, headers) = call(
        &app,
        Request::post("/p/register")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"sn":"MC0011223344558241","fingerprint":"fp","printer_type":"megacell.charger","firmware":"0.3.0"}"#,
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let code = headers["code"].to_str().unwrap().to_owned();
    assert!(store.pair(space, &code).await.unwrap().is_some());
    let mcc = store.machines(space).await.unwrap()[0].clone();
    assert_eq!(mcc.kind, MachineKind::CellTester);
    assert_eq!(mcc.profile, None);
    let (_, headers) = call(
        &app,
        Request::get("/p/register")
            .header("Code", &code)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    let token = headers["token"].to_str().unwrap().to_owned();
    let info = |cht: &str, fwv: &str| {
        Request::post("/p/events")
            .header("Token", &token)
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"event": "INFO", "state": "IDLE", "data": {
                    "type": "megacell.charger", "sn": "MC0011223344558241", "firmware": fwv,
                    "firmware_info": {"ChT": cht, "FwV": fwv, "McA": "A0:20:A6:22:82:41", "CeC": 16}}})
                .to_string(),
            ))
            .unwrap()
    };
    let profile = || async { store.machines(space).await.unwrap()[0].profile.clone() };
    // our unit's answer (2026-11-29)
    call(&app, info("MCCReg", "MCCReg V1.0.2")).await;
    assert_eq!(profile().await.as_deref(), Some("megacell/mcc-regular"));
    // megacnc API_README.md:18-19
    call(&app, info("MCCPro", "1.1.0")).await;
    assert_eq!(profile().await.as_deref(), Some("megacell/mcc-pro"));
}

/// A GRBL laser on the agent (part 4) registers as `grbl.laser`: a laser, named "GRBL laser"
/// and the end of its serial, its type kept in its details.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_laser_on_the_agent_registers_as_a_laser(pool: sqlx::PgPool) {
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    let (status, headers) = call(
        &app,
        Request::post("/p/register")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"sn":"MC00112233445566BB","fingerprint":"fp","printer_type":"grbl.laser","firmware":"0.3.0"}"#,
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let code = headers["code"].to_str().unwrap().to_owned();
    let space = store.default_space().await.unwrap().0;
    assert!(store.pair(space, &code).await.unwrap().is_some());
    let laser = store.machines(space).await.unwrap()[0].clone();
    assert_eq!(laser.kind, MachineKind::Laser);
    assert_eq!(laser.name, "GRBL laser 66BB");
    assert_eq!(laser.profile, None);
    assert_eq!(
        laser
            .details
            .as_ref()
            .and_then(|d| d.printer_type.as_deref()),
        Some(LASER_AGENT)
    );

    // Its profile by the `MODEL` of its `$I` answer in INFO (part 4, "What the laser is"):
    // a name no profile has finds none; the Ortur's own answer (#165) finds its profile.
    let (_, headers) = call(
        &app,
        Request::get("/p/register")
            .header("Code", &code)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    let token = headers["token"].to_str().unwrap().to_owned();
    let info = |model: &str| {
        Request::post("/p/events")
            .header("Token", &token)
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"event": "INFO", "state": "IDLE", "data": {
                    "type": "grbl.laser", "sn": "MC00112233445566BB",
                    "firmware": "1.1f(ESP32).20210403",
                    "firmware_info": {"MODEL": model, "VER": "1.1f(ESP32).20210403:", "OLF": "190"}}})
                .to_string(),
            ))
            .unwrap()
    };
    let profile = || async { store.machines(space).await.unwrap()[0].profile.clone() };
    call(&app, info("Some Laser")).await;
    assert_eq!(profile().await, None);
    call(&app, info("Ortur Laser Master 2 Pro S2")).await;
    assert_eq!(profile().await.as_deref(), Some("ortur/lm2-pro-s2"));
    let details = store.machines(space).await.unwrap()[0]
        .details
        .clone()
        .unwrap();
    assert_eq!(details.firmware.as_deref(), Some("1.1f(ESP32).20210403"));
    assert_eq!(
        details.firmware_info.and_then(|i| i.get("OLF").cloned()),
        Some(json!("190"))
    );
}

/// The DYMO LabelManager PnP on the agent (docs/design/wire.md, "The first device"): it
/// registers as `dymo.labelmanager-pnp` and is a label printer; its cassette, charge and
/// status bytes are kept; a label job goes out, when it is idle, as START_CONNECT_DOWNLOAD
/// with `printing` and `tape_size_mm`; the file comes from `/p/teams/{team}/files/{hash}/raw`
/// with its token only. The command's answer does not end the job, and no other label goes
/// out while it is open; after TRANSFER_FINISHED a STATE_CHANGED IDLE ends it, an ERROR directly
/// before it fails it with its reason; TRANSFER_ABORTED and a refused command fail it.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_dymo_on_the_agent_prints_a_label(pool: sqlx::PgPool) {
    use crate::store::{JobState, StartedBy};
    use http_body_util::BodyExt;
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    let (status, headers) = call(
        &app,
        Request::post("/p/register")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"sn":"MC0011223344556677","fingerprint":"fp","printer_type":"dymo.labelmanager-pnp","firmware":"0.3.0"}"#,
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let code = headers["code"].to_str().unwrap().to_owned();
    let space = store.default_space().await.unwrap().0;
    assert!(store.pair(space, &code).await.unwrap().is_some());
    let (_, headers) = call(
        &app,
        Request::get("/p/register")
            .header("Code", &code)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    let token = headers["token"].to_str().unwrap().to_owned();
    let dymo = store.machines(space).await.unwrap()[0].clone();
    assert_eq!(dymo.kind, MachineKind::Label);
    assert_eq!(dymo.profile.as_deref(), Some("dymo/labelmanager-pnp"));

    let png = b"\x89PNG label".to_vec();
    for f in ["l1", "l2", "l3", "l4"] {
        std::fs::write(store.file_path(f), &png).unwrap();
        store
            .add_file(
                space,
                f,
                &format!("{f}.png"),
                png.len() as u64,
                &Default::default(),
            )
            .await
            .unwrap();
    }
    let idle = || {
        Request::post("/p/telemetry")
            .header("Token", &token)
            .body(Body::from(
                r#"{"state":"IDLE","media_loaded":true,"battery_percent":80,"raw_status":"00 00 00 00 00 00 00 00"}"#,
            ))
            .unwrap()
    };
    assert_eq!(
        call(&app, idle()).await.0,
        StatusCode::NO_CONTENT,
        "no job yet"
    );
    let t = store.machines(space).await.unwrap()[0]
        .telemetry
        .clone()
        .unwrap();
    assert_eq!(
        (t.cassette, t.battery_percent, t.raw_status.as_deref()),
        (Some(true), Some(80), Some("00 00 00 00 00 00 00 00"))
    );

    let mut ends = Vec::new();
    for (f, events) in [
        (
            "l1",
            &[
                r#""event":"TRANSFER_INFO","command_id":{sent}"#,
                r#""event":"TRANSFER_FINISHED","data":{"start_cmd_id":{sent}}"#,
                r#""event":"STATE_CHANGED","state":"PRINTING""#,
                r#""event":"STATE_CHANGED","state":"IDLE""#,
            ][..],
        ),
        (
            "l2",
            &[
                r#""event":"TRANSFER_INFO","command_id":{sent}"#,
                r#""event":"TRANSFER_FINISHED","data":{"start_cmd_id":{sent}}"#,
                r#""event":"STATE_CHANGED","state":"PRINTING""#,
                r#""event":"STATE_CHANGED","state":"ERROR","reason":"no cassette""#,
                r#""event":"STATE_CHANGED","state":"IDLE""#,
            ][..],
        ),
        (
            "l3",
            &[
                r#""event":"TRANSFER_INFO","command_id":{sent}"#,
                r#""event":"TRANSFER_ABORTED","reason":"404","data":{"start_cmd_id":{sent}}"#,
            ][..],
        ),
        (
            "l4",
            &[r#""event":"REJECTED","command_id":{sent},"reason":"Another command is running""#][..],
        ),
    ] {
        let file = store.file(space, f).await.unwrap().unwrap();
        let job = store
            .add_job(
                space,
                &dymo.id,
                &file,
                None,
                StartedBy::Auto { by: Some("test") },
            )
            .await
            .unwrap()
            .unwrap();
        let answer = app.clone().oneshot(idle()).await.unwrap();
        assert_eq!(answer.status(), StatusCode::OK);
        let sent: u32 = answer.headers()["command-id"]
            .to_str()
            .unwrap()
            .parse()
            .unwrap();
        let frame = command_of(answer).await.expect("a command");
        let command: Value = serde_json::from_str(&frame[9..]).unwrap();
        assert_eq!(&frame[..9], format!("J{sent:08x}"));
        assert_eq!(
            command,
            json!({"command": "START_CONNECT_DOWNLOAD", "kwargs": {
                "path": format!("/labels/{job}.png"),
                "team_id": space,
                "hash": f,
                "printing": true,
                "tape_size_mm": null,
            }})
        );
        assert_eq!(
            call(&app, idle()).await.0,
            StatusCode::NO_CONTENT,
            "one at a time"
        );

        let raw = |t: &str| {
            Request::get(format!("/p/teams/{space}/files/{f}/raw"))
                .header("Token", t)
                .body(Body::empty())
                .unwrap()
        };
        let answer = app.clone().oneshot(raw(&token)).await.unwrap();
        assert_eq!(answer.status(), StatusCode::OK);
        let body = answer.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(body.as_ref(), png.as_slice());
        assert_eq!(call(&app, raw("nope")).await.0, StatusCode::FORBIDDEN);

        let (last, before) = events.split_last().unwrap();
        let send = |event: &str| {
            Request::post("/p/events")
                .header("Token", &token)
                .body(Body::from(format!(
                    "{{{},\"source\":\"CONNECT\"}}",
                    event.replace("{sent}", &sent.to_string())
                )))
                .unwrap()
        };
        for event in before {
            assert_eq!(call(&app, send(event)).await.0, StatusCode::NO_CONTENT);
            let state = store.job(space, job).await.unwrap().unwrap().state;
            assert!(
                !matches!(state, JobState::Finished | JobState::Failed),
                "{f}: still open after {event}"
            );
            assert_eq!(
                call(&app, idle()).await.0,
                StatusCode::NO_CONTENT,
                "{f}: no other label while it is open"
            );
        }
        assert_eq!(call(&app, send(last)).await.0, StatusCode::NO_CONTENT);
        let job = store.job(space, job).await.unwrap().unwrap();
        ends.push((job.state, job.reason));
    }
    assert_eq!(
        ends,
        vec![
            (JobState::Finished, None),
            (JobState::Failed, Some("no cassette".to_owned())),
            (JobState::Failed, Some("TRANSFER_ABORTED".to_owned())),
            (
                JobState::Failed,
                Some("Another command is running".to_owned())
            ),
        ]
    );
}

/// Part 6a (#52, #54): an INFO whose `extensions` hold `server.info` gets `SET_SERVER_INFO` with the
/// hub's release, names and the type's `wants`, once per INFO; one without it gets none.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn an_agent_that_says_server_info_is_told_what_the_hub_knows(pool: sqlx::PgPool) {
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    let space = store.default_space().await.unwrap().0;
    let (_, headers) = call(
        &app,
        Request::post("/p/register")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"sn":"MC0011223344556677","fingerprint":"fp","printer_type":"dymo.labelwriter-450","firmware":"0.3.0"}"#,
            ))
            .unwrap(),
    )
    .await;
    let code = headers["code"].to_str().unwrap().to_owned();
    assert!(store.pair(space, &code).await.unwrap().is_some());
    let (_, headers) = call(
        &app,
        Request::get("/p/register")
            .header("Code", &code)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    let token = headers["token"].to_str().unwrap().to_owned();
    let lw = store.machines(space).await.unwrap()[0].id.clone();
    let info = |extensions: Value| {
        Request::post("/p/events")
            .header("Token", &token)
            .header("User-Agent-Version", "0.3.0")
            .body(Body::from(
                json!({"event": "INFO", "state": "IDLE", "data": {
                    "type": "dymo.labelwriter-450", "sn": "MC0011223344556677",
                    "agent_id": "0123456789abcdef0123456789abcdef", "extensions": extensions}})
                .to_string(),
            ))
            .unwrap()
    };
    let open = || store.lock().unwrap().open_commands(&lw);
    assert_eq!(
        call(&app, info(json!(["type.string", "agent.id"]))).await.0,
        StatusCode::NO_CONTENT
    );
    assert!(open().is_empty(), "no server.info: no SET_SERVER_INFO");
    call(
        &app,
        info(json!([
            "type.string",
            "agent.id",
            "server.info",
            "label.page_size@2"
        ])),
    )
    .await;
    let sent: Vec<Value> = open()
        .iter()
        .map(|c| serde_json::from_str(c).unwrap())
        .collect();
    assert_eq!(
        sent,
        [json!({"command": "SET_SERVER_INFO", "kwargs": {
            "release": server_release(),
            "extensions": SERVER_EXTENSIONS,
            "wants": ["type.string", "agent.id", "cups.states", "label.page_size", "label.stop"],
        }})]
    );
    assert!(server_release().starts_with(crate::store::BUILD));
    assert!(server_release().ends_with(env!("MC_COMMIT")));
}

/// Part 6b (#58): an agent's update from the Instance page. The hub's own release (`agent-<BUILD>`
/// in its downloads folder) goes to the agent's storage device one file at a time
/// (START_CONNECT_DOWNLOAD, `printing: false`, the next after TRANSFER_FINISHED), each fetched
/// from `/p/teams/{team}/files/{sha256}/raw`; then UPGRADE names the build. A FAILED ends it with
/// the agent's reason on the page; an agent without a storage device gets nothing.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn an_agent_is_updated_to_the_hubs_release(pool: sqlx::PgPool) {
    use http_body_util::BodyExt;
    use sha2::Digest;
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    let space = store.default_space().await.unwrap().0;
    let agent = "0123456789abcdef0123456789abcdef";
    // The hub's release of the agent, laid out as `scripts/build-release.sh` writes it.
    let tag = format!("agent-{}", crate::store::BUILD);
    let folder = crate::add_machine_page::downloads_dir(store.files_dir()).join(&tag);
    std::fs::create_dir_all(&folder).unwrap();
    let build = "maker-connect-agent-linux-armv6";
    let files = [
        (build, b"agent build".to_vec()),
        ("SHA256SUMS", b"sums".to_vec()),
        ("SHA256SUMS.sig", b"sig".to_vec()),
    ];
    for (name, bytes) in &files {
        std::fs::write(folder.join(name), bytes).unwrap();
    }
    let device = async |sn: &str, storages: Value| {
        let (_, headers) = call(
            &app,
            Request::post("/p/register")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"sn": sn, "fingerprint": sn, "printer_type": "dymo.labelwriter-450", "firmware": "0.1.0"}).to_string(),
                ))
                .unwrap(),
        )
        .await;
        let code = headers["code"].to_str().unwrap().to_owned();
        assert!(store.pair(space, &code).await.unwrap().is_some());
        let (_, headers) = call(
            &app,
            Request::get("/p/register")
                .header("Code", &code)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        let token = headers["token"].to_str().unwrap().to_owned();
        let info = Request::post("/p/events")
            .header("Token", &token)
            .header("User-Agent-Version", "0.1.0")
            .body(Body::from(
                json!({"event": "INFO", "state": "IDLE", "data": {
                    "type": "dymo.labelwriter-450", "sn": sn, "agent_id": agent,
                    "storages": storages}})
                .to_string(),
            ))
            .unwrap();
        assert_eq!(call(&app, info).await.0, StatusCode::NO_CONTENT);
        let idle = Request::post("/p/telemetry")
            .header("Token", &token)
            .body(Body::from(r#"{"state":"IDLE"}"#))
            .unwrap();
        assert_eq!(call(&app, idle).await.0, StatusCode::NO_CONTENT);
        token
    };
    let update = |build: &str| {
        Request::post(format!("/api/v1/instance/agents/{agent}/update"))
            .header("content-type", "application/x-www-form-urlencoded")
            .header("x-requested-with", "fetch")
            .body(Body::from(format!("build={build}")))
            .unwrap()
    };
    // No device with storage: nothing is sent (decision 2026-12-06).
    device("MC0000000000000001", json!([])).await;
    assert_eq!(call(&app, update(build)).await.0, StatusCode::CONFLICT);
    let page = || async {
        let response = app
            .clone()
            .oneshot(Request::get("/instance").body(Body::empty()).unwrap())
            .await
            .unwrap();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        String::from_utf8_lossy(&body).into_owned()
    };
    assert!(
        page()
            .await
            .contains("This agent has no device with storage")
    );
    let token = device(
        "MC0000000000000002",
        json!([{"type": "LOCAL", "mountpoint": "/labels", "read_only": false}]),
    )
    .await;
    // A build the hub does not carry.
    assert_eq!(
        call(&app, update("maker-connect-agent-linux-x86_64"))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert!(
        page()
            .await
            .contains(&format!(r#"<option value="{build}">Linux ARM 32-bit · "#))
    );
    assert_eq!(call(&app, update(build)).await.0, StatusCode::ACCEPTED);

    let poll = || {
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
    for (name, bytes) in &files {
        let answer = app.clone().oneshot(poll()).await.unwrap();
        let sent: u32 = answer.headers()["command-id"]
            .to_str()
            .unwrap()
            .parse()
            .unwrap();
        let frame = command_of(answer).await.expect("a command");
        let command: Value = serde_json::from_str(&frame[9..]).unwrap();
        let hash: String = sha2::Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(
            command,
            json!({"command": "START_CONNECT_DOWNLOAD", "kwargs": {
                "path": format!("/labels/{tag}/{name}"),
                "team_id": space,
                "hash": hash,
                "printing": false,
            }})
        );
        // One at a time: nothing else until it is downloaded.
        assert_eq!(call(&app, poll()).await.0, StatusCode::NO_CONTENT);
        let raw = |t: &str| {
            Request::get(format!("/p/teams/{space}/files/{hash}/raw"))
                .header("Token", t)
                .body(Body::empty())
                .unwrap()
        };
        let answer = app.clone().oneshot(raw(&token)).await.unwrap();
        assert_eq!(answer.status(), StatusCode::OK);
        let body = answer.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(body.as_ref(), bytes.as_slice());
        assert_eq!(call(&app, raw("nope")).await.0, StatusCode::FORBIDDEN);
        assert!(page().await.contains("on its way"));
        for done in [
            json!({"event": "FINISHED", "command_id": sent, "source": "CONNECT"}),
            json!({"event": "TRANSFER_FINISHED", "source": "CONNECT", "data": {"start_cmd_id": sent}}),
        ] {
            assert_eq!(call(&app, event(done)).await.0, StatusCode::NO_CONTENT);
        }
    }
    let answer = app.clone().oneshot(poll()).await.unwrap();
    let sent: u32 = answer.headers()["command-id"]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    let frame = command_of(answer).await.expect("UPGRADE");
    let command: Value = serde_json::from_str(&frame[9..]).unwrap();
    assert_eq!(
        command,
        json!({"command": "UPGRADE", "kwargs": {"path": format!("/labels/{tag}/{build}")}})
    );
    assert!(page().await.contains("the agent installs it"));
    // The agent refuses it (the SDK's FAILED "Command error" with the handler's error).
    call(
        &app,
        event(json!({"event": "FAILED", "command_id": sent, "source": "WUI",
            "reason": "Command error", "data": {"error": "maker-connect-agent-linux-armv6 is not this system's build"}})),
    )
    .await;
    let page = page().await;
    assert!(page.contains("Update failed"), "{page}");
    assert!(
        page.contains("Command error: maker-connect-agent-linux-armv6 is not this system's build"),
        "{page}"
    );
    std::fs::remove_dir_all(&folder).unwrap();
}

/// The DYMO LabelWriter 320 on the agent (#25): it registers as `dymo.labelwriter-320`, gets its own
/// profile and name, and a label goes out with the loaded roll's `page_size` from the 320's PPD. A type
/// no profile knows is named by that type, not "Prusa printer".
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_labelwriter_320_on_the_agent_prints_a_label(pool: sqlx::PgPool) {
    use crate::store::StartedBy;
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    let space = store.default_space().await.unwrap().0;
    let mut tokens = Vec::new();
    for (sn, printer_type) in [
        ("MC0011223344556677", "dymo.labelwriter-320"),
        ("MC00112233445566AB", "acme.thing"),
    ] {
        let (status, headers) = call(
            &app,
            Request::post("/p/register")
                .header("content-type", "application/json")
                .body(Body::from(format!(
                    r#"{{"sn":"{sn}","fingerprint":"fp{sn}","printer_type":"{printer_type}","firmware":"0.3.0"}}"#
                )))
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let code = headers["code"].to_str().unwrap().to_owned();
        assert!(store.pair(space, &code).await.unwrap().is_some());
        let (_, headers) = call(
            &app,
            Request::get("/p/register")
                .header("Code", &code)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        tokens.push(headers["token"].to_str().unwrap().to_owned());
    }
    let machines = store.machines(space).await.unwrap();
    let named = |name: &str| machines.iter().find(|m| m.name == name).cloned();
    // Not a 3D printer: no profile knows the type, and it is no Buddy's.
    let unknown = named("acme.thing 66AB").expect("named by its type");
    assert_eq!(unknown.kind, MachineKind::Other, "{machines:?}");
    let lw = named("LabelWriter 320 6677").expect("the 320 by its profile's name");
    assert_eq!(lw.kind, MachineKind::Label);
    assert_eq!(lw.profile.as_deref(), Some("dymo/labelwriter-320"));
    let profile = crate::profiles::find("dymo/labelwriter-320").unwrap();
    // 11353 on the box (S0722530): DYMO Connect's paper `30333 1/2 in x 1 in (2 up)`
    let page = crate::profiles::labelwriter_page(Some(profile), "S0722530").unwrap();
    assert_eq!(page.text, Some("30333 1/2 in x 1 in (2 up)"));
    assert!(
        store
            .set_media(space, &lw.id, Some("S0722530"))
            .await
            .unwrap()
    );

    let png = b"\x89PNG label".to_vec();
    std::fs::write(store.file_path("w1"), &png).unwrap();
    store
        .add_file(space, "w1", "w1.png", png.len() as u64, &Default::default())
        .await
        .unwrap();
    let file = store.file(space, "w1").await.unwrap().unwrap();
    let idle = || {
        Request::post("/p/telemetry")
            .header("Token", &tokens[0])
            .body(Body::from(r#"{"state":"IDLE"}"#))
            .unwrap()
    };
    let _ = app.clone().oneshot(idle()).await.unwrap();
    let mut page_file = file.clone();
    page_file.meta.png_dots = Some(page.dots);
    let machine = store
        .machines(space)
        .await
        .unwrap()
        .into_iter()
        .find(|m| m.id == lw.id)
        .unwrap();
    assert_eq!(crate::files::suits(&page_file, &machine), Ok(None));
    let job = store
        .add_job(
            space,
            &lw.id,
            &file,
            None,
            StartedBy::Auto { by: Some("test") },
        )
        .await
        .unwrap()
        .unwrap();
    let answer = app.clone().oneshot(idle()).await.unwrap();
    let frame = command_of(answer).await.expect("a command");
    let command: Value = serde_json::from_str(&frame[9..]).unwrap();
    assert_eq!(
        command,
        json!({"command": "START_CONNECT_DOWNLOAD", "kwargs": {
            "path": format!("/labels/{job}.png"),
            "team_id": space,
            "hash": "w1",
            "printing": true,
            "page_size": "w72h72.2",
        }})
    );
}

/// The Brother QL-580N on the agent (#307): it registers as `brother.ql-580n`, gets its own
/// profile and name, and a label goes out with the loaded roll's `page_size`, brother_ql's
/// label identifier.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_brother_ql_580n_on_the_agent_prints_a_label(pool: sqlx::PgPool) {
    use crate::store::StartedBy;
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    let space = store.default_space().await.unwrap().0;
    let mut tokens = Vec::new();
    for (sn, printer_type) in [("MC0011223344556677", "brother.ql-580n")] {
        let (status, headers) = call(
            &app,
            Request::post("/p/register")
                .header("content-type", "application/json")
                .body(Body::from(format!(
                    r#"{{"sn":"{sn}","fingerprint":"fp{sn}","printer_type":"{printer_type}","firmware":"0.3.0"}}"#
                )))
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let code = headers["code"].to_str().unwrap().to_owned();
        assert!(store.pair(space, &code).await.unwrap().is_some());
        let (_, headers) = call(
            &app,
            Request::get("/p/register")
                .header("Code", &code)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        tokens.push(headers["token"].to_str().unwrap().to_owned());
    }
    let machines = store.machines(space).await.unwrap();
    let named = |name: &str| machines.iter().find(|m| m.name == name).cloned();
    let lw = named("QL-580N 6677").expect("the QL-580N by its profile's name");
    assert_eq!(lw.kind, MachineKind::Label);
    assert_eq!(lw.profile.as_deref(), Some("brother/ql-580n"));
    assert!(
        store
            .set_media(space, &lw.id, Some("DK-11201"))
            .await
            .unwrap()
    );

    let png = b"\x89PNG label".to_vec();
    std::fs::write(store.file_path("w1"), &png).unwrap();
    store
        .add_file(space, "w1", "w1.png", png.len() as u64, &Default::default())
        .await
        .unwrap();
    let file = store.file(space, "w1").await.unwrap().unwrap();
    let idle = || {
        Request::post("/p/telemetry")
            .header("Token", &tokens[0])
            .body(Body::from(r#"{"state":"IDLE"}"#))
            .unwrap()
    };
    let _ = app.clone().oneshot(idle()).await.unwrap();
    // 29 x 90 mm die-cut: brother_ql's `dots_printable` (306, 991), drawn along its length.
    let mut page_file = file.clone();
    page_file.meta.png_dots = Some([991, 306]);
    let machine = store
        .machines(space)
        .await
        .unwrap()
        .into_iter()
        .find(|m| m.id == lw.id)
        .unwrap();
    assert_eq!(crate::files::suits(&page_file, &machine), Ok(None));
    let job = store
        .add_job(
            space,
            &lw.id,
            &file,
            None,
            StartedBy::Auto { by: Some("test") },
        )
        .await
        .unwrap()
        .unwrap();
    let answer = app.clone().oneshot(idle()).await.unwrap();
    let frame = command_of(answer).await.expect("a command");
    let command: Value = serde_json::from_str(&frame[9..]).unwrap();
    assert_eq!(
        command,
        json!({"command": "START_CONNECT_DOWNLOAD", "kwargs": {
            "path": format!("/labels/{job}.png"),
            "team_id": space,
            "hash": "w1",
            "printing": true,
            "page_size": "29x90",
        }})
    );
}

/// The DYMO LabelWriter 400 on the agent (#230): it registers as `dymo.labelwriter-400`, gets its own
/// profile and name, and a label goes out with the roll's `page_size` from the 400's PPD: 30321 is the
/// one page where the 400's PPD differs from the 450's (`w102h252`).
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_labelwriter_400_on_the_agent_prints_a_label(pool: sqlx::PgPool) {
    use crate::store::StartedBy;
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    let space = store.default_space().await.unwrap().0;
    let (status, headers) = call(
        &app,
        Request::post("/p/register")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"sn":"MC0011223344556677","fingerprint":"fp","printer_type":"dymo.labelwriter-400","firmware":"0.3.0"}"#,
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let code = headers["code"].to_str().unwrap().to_owned();
    assert!(store.pair(space, &code).await.unwrap().is_some());
    let (_, headers) = call(
        &app,
        Request::get("/p/register")
            .header("Code", &code)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    let token = headers["token"].to_str().unwrap().to_owned();
    let lw = store.machines(space).await.unwrap()[0].clone();
    assert_eq!(lw.name, "LabelWriter 400 6677");
    assert_eq!(lw.kind, MachineKind::Label);
    assert_eq!(lw.profile.as_deref(), Some("dymo/labelwriter-400"));
    let profile = crate::profiles::find("dymo/labelwriter-400").unwrap();
    let page = crate::profiles::labelwriter_page(Some(profile), "30321").unwrap();
    assert_eq!(page.name, "w102h252");
    assert_eq!(page.text, Some("30321 Large Address"));
    assert!(store.set_media(space, &lw.id, Some("30321")).await.unwrap());

    let png = b"\x89PNG label".to_vec();
    std::fs::write(store.file_path("w1"), &png).unwrap();
    store
        .add_file(space, "w1", "w1.png", png.len() as u64, &Default::default())
        .await
        .unwrap();
    let file = store.file(space, "w1").await.unwrap().unwrap();
    let idle = || {
        Request::post("/p/telemetry")
            .header("Token", &token)
            .body(Body::from(r#"{"state":"IDLE"}"#))
            .unwrap()
    };
    let _ = app.clone().oneshot(idle()).await.unwrap();
    let mut page_file = file.clone();
    page_file.meta.png_dots = Some(page.dots);
    let machine = store
        .machines(space)
        .await
        .unwrap()
        .into_iter()
        .find(|m| m.id == lw.id)
        .unwrap();
    assert_eq!(crate::files::suits(&page_file, &machine), Ok(None));
    let job = store
        .add_job(
            space,
            &lw.id,
            &file,
            None,
            StartedBy::Auto { by: Some("test") },
        )
        .await
        .unwrap()
        .unwrap();
    let answer = app.clone().oneshot(idle()).await.unwrap();
    let frame = command_of(answer).await.expect("a command");
    let command: Value = serde_json::from_str(&frame[9..]).unwrap();
    assert_eq!(
        command,
        json!({"command": "START_CONNECT_DOWNLOAD", "kwargs": {
            "path": format!("/labels/{job}.png"),
            "team_id": space,
            "hash": "w1",
            "printing": true,
            "page_size": "w102h252",
        }})
    );
}

/// The DYMO LabelWriter 330 on the agent (#232): it registers as `dymo.labelwriter-330`, gets its own
/// profile and name, and a label goes out with the loaded roll's `page_size` from the 330's PPD.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_labelwriter_330_on_the_agent_prints_a_label(pool: sqlx::PgPool) {
    use crate::store::StartedBy;
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    let space = store.default_space().await.unwrap().0;
    let (status, headers) = call(
        &app,
        Request::post("/p/register")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"sn":"MC0011223344556677","fingerprint":"fp","printer_type":"dymo.labelwriter-330","firmware":"0.3.0"}"#,
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let code = headers["code"].to_str().unwrap().to_owned();
    assert!(store.pair(space, &code).await.unwrap().is_some());
    let (_, headers) = call(
        &app,
        Request::get("/p/register")
            .header("Code", &code)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    let token = headers["token"].to_str().unwrap().to_owned();
    let lw = store.machines(space).await.unwrap()[0].clone();
    assert_eq!(lw.name, "LabelWriter 330 6677");
    assert_eq!(lw.kind, MachineKind::Label);
    assert_eq!(lw.profile.as_deref(), Some("dymo/labelwriter-330"));
    let profile = crate::profiles::find("dymo/labelwriter-330").unwrap();
    // 11353 on the box (S0722530): DYMO Connect's paper `30333 1/2 in x 1 in (2 up)` (lw330.ppd:172)
    let page = crate::profiles::labelwriter_page(Some(profile), "S0722530").unwrap();
    assert_eq!(page.name, "w72h72.2");
    assert_eq!(page.text, Some("30333 1/2 in x 1 in (2 up)"));
    assert!(
        store
            .set_media(space, &lw.id, Some("S0722530"))
            .await
            .unwrap()
    );

    let png = b"\x89PNG label".to_vec();
    std::fs::write(store.file_path("w1"), &png).unwrap();
    store
        .add_file(space, "w1", "w1.png", png.len() as u64, &Default::default())
        .await
        .unwrap();
    let file = store.file(space, "w1").await.unwrap().unwrap();
    let idle = || {
        Request::post("/p/telemetry")
            .header("Token", &token)
            .body(Body::from(r#"{"state":"IDLE"}"#))
            .unwrap()
    };
    let _ = app.clone().oneshot(idle()).await.unwrap();
    let mut page_file = file.clone();
    page_file.meta.png_dots = Some(page.dots);
    let machine = store
        .machines(space)
        .await
        .unwrap()
        .into_iter()
        .find(|m| m.id == lw.id)
        .unwrap();
    assert_eq!(crate::files::suits(&page_file, &machine), Ok(None));
    let job = store
        .add_job(
            space,
            &lw.id,
            &file,
            None,
            StartedBy::Auto { by: Some("test") },
        )
        .await
        .unwrap()
        .unwrap();
    let answer = app.clone().oneshot(idle()).await.unwrap();
    let frame = command_of(answer).await.expect("a command");
    let command: Value = serde_json::from_str(&frame[9..]).unwrap();
    assert_eq!(
        command,
        json!({"command": "START_CONNECT_DOWNLOAD", "kwargs": {
            "path": format!("/labels/{job}.png"),
            "team_id": space,
            "hash": "w1",
            "printing": true,
            "page_size": "w72h72.2",
        }})
    );
}

/// The Star TSP143IIILAN on the agent (#311): it registers as `star.tsp143`, gets its own profile and
/// name, and a page goes out with its `page_size` from tsp143.ppd (X72MMY60MM, as printed on .154).
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_star_tsp143_on_the_agent_prints_a_page(pool: sqlx::PgPool) {
    use crate::store::StartedBy;
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    let space = store.default_space().await.unwrap().0;
    let (status, headers) = call(
        &app,
        Request::post("/p/register")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"sn":"MC0011223344556677","fingerprint":"fp","printer_type":"star.tsp143","firmware":"0.3.0"}"#,
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let code = headers["code"].to_str().unwrap().to_owned();
    assert!(store.pair(space, &code).await.unwrap().is_some());
    let (_, headers) = call(
        &app,
        Request::get("/p/register")
            .header("Code", &code)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    let token = headers["token"].to_str().unwrap().to_owned();
    let lw = store.machines(space).await.unwrap()[0].clone();
    assert_eq!(lw.name, "TSP143IIILAN 6677");
    assert_eq!(lw.kind, MachineKind::Label);
    assert_eq!(lw.profile.as_deref(), Some("star/tsp143"));
    let profile = crate::profiles::find("star/tsp143").unwrap();
    assert_eq!(profile.media.len(), 19);
    let page = crate::profiles::labelwriter_page(Some(profile), "X72MMY60MM").unwrap();
    assert_eq!(page.dots, [575, 479]);
    assert_eq!(page.text, Some("72mm * 60mm"));
    assert!(
        store
            .set_media(space, &lw.id, Some("X72MMY60MM"))
            .await
            .unwrap()
    );

    let png = b"\x89PNG label".to_vec();
    std::fs::write(store.file_path("w1"), &png).unwrap();
    store
        .add_file(space, "w1", "w1.png", png.len() as u64, &Default::default())
        .await
        .unwrap();
    let file = store.file(space, "w1").await.unwrap().unwrap();
    let idle = || {
        Request::post("/p/telemetry")
            .header("Token", &token)
            .body(Body::from(r#"{"state":"IDLE"}"#))
            .unwrap()
    };
    let _ = app.clone().oneshot(idle()).await.unwrap();
    let mut page_file = file.clone();
    page_file.meta.png_dots = Some(page.dots);
    let machine = store
        .machines(space)
        .await
        .unwrap()
        .into_iter()
        .find(|m| m.id == lw.id)
        .unwrap();
    assert_eq!(crate::files::suits(&page_file, &machine), Ok(None));
    let job = store
        .add_job(
            space,
            &lw.id,
            &file,
            None,
            StartedBy::Auto { by: Some("test") },
        )
        .await
        .unwrap()
        .unwrap();
    let answer = app.clone().oneshot(idle()).await.unwrap();
    let frame = command_of(answer).await.expect("a command");
    let command: Value = serde_json::from_str(&frame[9..]).unwrap();
    assert_eq!(
        command,
        json!({"command": "START_CONNECT_DOWNLOAD", "kwargs": {
            "path": format!("/labels/{job}.png"),
            "team_id": space,
            "hash": "w1",
            "printing": true,
            "page_size": "X72MMY60MM",
        }})
    );
}

/// The DYMO LabelWriter 450 on the agent (docs/design/wire.md, "The second device"): it
/// registers as `dymo.labelwriter-450`; a label goes out with the loaded roll's `page_size`;
/// the `STATE_CHANGED` reason (the PPD's text) shows as its problem; an ERROR followed by PRINTING does not fail the
/// label; a person's stop goes out as STOP_PRINT once it prints and ends the job Stopped.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_labelwriter_450_on_the_agent_prints_a_label(pool: sqlx::PgPool) {
    use crate::store::{JobState, StartedBy};
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    let (status, headers) = call(
        &app,
        Request::post("/p/register")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"sn":"MC8899AABBCCDDEEFF","fingerprint":"fp","printer_type":"dymo.labelwriter-450","firmware":"0.3.0"}"#,
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let code = headers["code"].to_str().unwrap().to_owned();
    let space = store.default_space().await.unwrap().0;
    assert!(store.pair(space, &code).await.unwrap().is_some());
    let (_, headers) = call(
        &app,
        Request::get("/p/register")
            .header("Code", &code)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    let token = headers["token"].to_str().unwrap().to_owned();
    let lw = store.machines(space).await.unwrap()[0].clone();
    assert_eq!(lw.kind, MachineKind::Label);
    assert_eq!(lw.profile.as_deref(), Some("dymo/labelwriter-450"));
    let profile = crate::profiles::find("dymo/labelwriter-450").unwrap();
    let roll = profile.media[0].clone();
    let page = crate::profiles::labelwriter_page(Some(profile), &roll.id).unwrap();
    assert!(
        store
            .set_media(space, &lw.id, Some(&roll.id))
            .await
            .unwrap()
    );

    let png = b"\x89PNG label".to_vec();
    let telemetry = |body: &'static str| {
        Request::post("/p/telemetry")
            .header("Token", &token)
            .body(Body::from(body))
            .unwrap()
    };
    let idle = || telemetry(r#"{"state":"IDLE"}"#);
    let mut ends = Vec::new();
    for (f, stop) in [("w1", false), ("w2", true)] {
        std::fs::write(store.file_path(f), &png).unwrap();
        store
            .add_file(
                space,
                f,
                &format!("{f}.png"),
                png.len() as u64,
                &Default::default(),
            )
            .await
            .unwrap();
        let file = store.file(space, f).await.unwrap().unwrap();
        if f == "w1" {
            // The print button's check: a page of the loaded roll suits it, online and idle.
            let _ = app.clone().oneshot(idle()).await.unwrap();
            let mut page_file = file.clone();
            page_file.meta.png_dots = Some(page.dots);
            let machine = store.machines(space).await.unwrap()[0].clone();
            assert_eq!(crate::files::suits(&page_file, &machine), Ok(None));
        }
        let job = store
            .add_job(
                space,
                &lw.id,
                &file,
                None,
                StartedBy::Auto { by: Some("test") },
            )
            .await
            .unwrap()
            .unwrap();
        let answer = app.clone().oneshot(idle()).await.unwrap();
        assert_eq!(answer.status(), StatusCode::OK);
        let sent: u32 = answer.headers()["command-id"]
            .to_str()
            .unwrap()
            .parse()
            .unwrap();
        let frame = command_of(answer).await.expect("a command");
        let command: Value = serde_json::from_str(&frame[9..]).unwrap();
        assert_eq!(
            command,
            json!({"command": "START_CONNECT_DOWNLOAD", "kwargs": {
                "path": format!("/labels/{job}.png"),
                "team_id": space,
                "hash": f,
                "printing": true,
                "page_size": page.name,
            }})
        );
        let send = |event: String| {
            Request::post("/p/events")
                .header("Token", &token)
                .body(Body::from(format!(
                    "{{{},\"source\":\"CONNECT\"}}",
                    event.replace("{sent}", &sent.to_string())
                )))
                .unwrap()
        };
        for event in [
            r#""event":"TRANSFER_INFO","command_id":{sent}"#,
            r#""event":"TRANSFER_FINISHED","data":{"start_cmd_id":{sent}}"#,
            r#""event":"STATE_CHANGED","state":"PRINTING""#,
            r#""event":"STATE_CHANGED","state":"ERROR","reason":"General print error.""#,
        ] {
            assert_eq!(
                call(&app, send(event.into())).await.0,
                StatusCode::NO_CONTENT
            );
        }
        // out of labels while it waits: the PPD's text, as the event's reason
        assert_eq!(
            call(
                &app,
                send(
                    r#""event":"STATE_CHANGED","state":"ATTENTION","reason":"Out of labels.""#
                        .into()
                )
            )
            .await
            .0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            call(&app, telemetry(r#"{"state":"ATTENTION"}"#)).await.0,
            StatusCode::NO_CONTENT
        );
        let t = store.machines(space).await.unwrap()[0]
            .telemetry
            .clone()
            .unwrap();
        assert_eq!(t.problem.as_deref(), Some("Out of labels."));
        if stop {
            store
                .set_job(space, job, JobState::Stopping, None)
                .await
                .unwrap();
            let answer = app.clone().oneshot(idle()).await.unwrap();
            assert_eq!(answer.status(), StatusCode::OK);
            let frame = command_of(answer).await.expect("the stop");
            let command: Value = serde_json::from_str(&frame[9..]).unwrap();
            assert_eq!(command, json!({"command": "STOP_PRINT"}));
            for event in [
                r#""event":"STATE_CHANGED","state":"ERROR","reason":"stopped""#,
                r#""event":"STATE_CHANGED","state":"IDLE""#,
            ] {
                assert_eq!(
                    call(&app, send(event.into())).await.0,
                    StatusCode::NO_CONTENT
                );
            }
        } else {
            for event in [
                r#""event":"STATE_CHANGED","state":"PRINTING""#,
                r#""event":"STATE_CHANGED","state":"IDLE""#,
            ] {
                assert_eq!(
                    call(&app, send(event.into())).await.0,
                    StatusCode::NO_CONTENT
                );
            }
        }
        assert_eq!(call(&app, idle()).await.0, StatusCode::NO_CONTENT);
        let t = store.machines(space).await.unwrap()[0]
            .telemetry
            .clone()
            .unwrap();
        assert_eq!(t.problem, None, "cleared");
        let job = store.job(space, job).await.unwrap().unwrap();
        ends.push((job.state, job.reason));
    }
    assert_eq!(
        ends,
        vec![(JobState::Finished, None), (JobState::Stopped, None)]
    );
}

/// A label the agent no longer has (it restarted): ended Failed as an agent's lost job
/// (`crate::link::LOST`) when its socket comes again, or when it reports IDLE without a
/// download more than 30 s after it was given; the next label then goes out. One not yet
/// answered, one downloading, or one downloaded stays open.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_label_the_agent_lost_ends_and_the_next_goes_out(pool: sqlx::PgPool) {
    use crate::store::{JobState, StartedBy};
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    let (_, headers) = call(
        &app,
        Request::post("/p/register")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"sn":"MC0011223344556677","fingerprint":"fp","printer_type":"dymo.labelmanager-pnp","firmware":"0.3.0"}"#,
            ))
            .unwrap(),
    )
    .await;
    let code = headers["code"].to_str().unwrap().to_owned();
    let space = store.default_space().await.unwrap().0;
    assert!(store.pair(space, &code).await.unwrap().is_some());
    let (_, headers) = call(
        &app,
        Request::get("/p/register")
            .header("Code", &code)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    let token = headers["token"].to_str().unwrap().to_owned();
    let dymo = store.machines(space).await.unwrap()[0].clone();
    for f in ["l1", "l2", "l3"] {
        std::fs::write(store.file_path(f), b"\x89PNG").unwrap();
        store
            .add_file(space, f, &format!("{f}.png"), 4, &Default::default())
            .await
            .unwrap();
    }
    let add = |f: &'static str| {
        let store = store.clone();
        let machine = dymo.id.clone();
        async move {
            let file = store.file(space, f).await.unwrap().unwrap();
            store
                .add_job(
                    space,
                    &machine,
                    &file,
                    None,
                    StartedBy::Auto { by: Some("test") },
                )
                .await
                .unwrap()
                .unwrap()
        }
    };
    let report = |body: &'static str| {
        Request::post("/p/telemetry")
            .header("Token", &token)
            .body(Body::from(body))
            .unwrap()
    };
    let idle = || report(r#"{"state":"IDLE"}"#);
    let event = |body: String| {
        Request::post("/p/events")
            .header("Token", &token)
            .body(Body::from(body))
            .unwrap()
    };
    let state = |job: i64| {
        let store = store.clone();
        async move { store.job(space, job).await.unwrap().unwrap() }
    };
    // Given out: the label's command id.
    let given = |answer: Response| -> u32 {
        assert_eq!(answer.status(), StatusCode::OK);
        answer.headers()["command-id"]
            .to_str()
            .unwrap()
            .parse()
            .unwrap()
    };
    let taken = |sent: u32| {
        event(format!(
            r#"{{"event":"TRANSFER_INFO","command_id":{sent},"source":"CONNECT"}}"#
        ))
    };

    let mut jobs = [add("l1").await, 0, 0];
    // l1 goes out; its socket again before it is answered: sent again, not lost.
    let sent = given(app.clone().oneshot(idle()).await.unwrap());
    relinked(&store, &token, &dymo.id).await.unwrap();
    assert_eq!(state(jobs[0]).await.state, JobState::Printing);
    // Taken up, then the agent restarts: its socket again ends it.
    call(&app, taken(sent)).await;
    assert_eq!(
        call(&app, idle()).await.0,
        StatusCode::NO_CONTENT,
        "l1 open"
    );
    relinked(&store, &token, &dymo.id).await.unwrap();
    let l1 = state(jobs[0]).await;
    assert_eq!(
        (l1.state, l1.reason.as_deref()),
        (JobState::Failed, Some(crate::link::LOST))
    );

    // l2 goes out next and is taken up.
    jobs[1] = add("l2").await;
    let sent = given(app.clone().oneshot(idle()).await.unwrap());
    call(&app, taken(sent)).await;
    let back = |s: &Store| {
        for j in s.lock().unwrap().label_jobs.values_mut() {
            j.given_at -= 31;
        }
    };
    // Within 30 s idle, or later while it downloads: still open.
    assert_eq!(call(&app, idle()).await.0, StatusCode::NO_CONTENT);
    back(&store);
    assert_eq!(
        call(
            &app,
            report(r#"{"state":"IDLE","transfer_id":5,"transfer_progress":10.0}"#)
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(state(jobs[1]).await.state, JobState::Printing);
    // Over 30 s, idle and downloading nothing: lost; the next label goes out.
    assert_eq!(call(&app, idle()).await.0, StatusCode::NO_CONTENT);
    let l2 = state(jobs[1]).await;
    assert_eq!(
        (l2.state, l2.reason.as_deref()),
        (JobState::Failed, Some(crate::link::LOST))
    );
    jobs[2] = add("l3").await;
    let sent = given(app.clone().oneshot(idle()).await.unwrap());

    // l3 downloaded: only its events end it, not an idle report.
    call(&app, taken(sent)).await;
    call(
        &app,
        event(format!(
            r#"{{"event":"TRANSFER_FINISHED","data":{{"start_cmd_id":{sent}}},"source":"CONNECT"}}"#
        )),
    )
    .await;
    back(&store);
    assert_eq!(call(&app, idle()).await.0, StatusCode::NO_CONTENT);
    assert_eq!(state(jobs[2]).await.state, JobState::Printing);
}

/// Our agent's Marlin says the byte of the file it streams (part 9, #112), kept while the job
/// runs and gone with it; a Buddy's frame is not read for it.
#[test]
fn an_agents_printing_file_byte_is_taken_in() {
    let mut marlin = Printer::agent();
    let t = marlin.frame(json!({"state": "PRINTING", "progress": 10, "printing_file_byte": 4096}));
    assert_eq!(t.printing_file_byte, Some(4096));
    let t = marlin.frame(json!({"state": "PRINTING", "temp_bed": 60.0}));
    assert_eq!(t.printing_file_byte, Some(4096));
    let t = marlin.frame(json!({"state": "IDLE", "progress": null}));
    assert_eq!(t.printing_file_byte, None);
    let mut buddy = Printer::new("MINI");
    let t = buddy.frame(json!({"state": "PRINTING", "progress": 10, "printing_file_byte": 4096}));
    assert_eq!(t.printing_file_byte, None);
}
