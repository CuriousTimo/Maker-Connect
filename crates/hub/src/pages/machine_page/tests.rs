use super::*;

/// Part 6a on the device's page (#52, #54): an agent inside the range, one newer and one older
/// than this hub, and one that does not send `server.info`.
#[test]
fn the_page_says_whether_the_agent_fits() {
    let lw = |extensions: &[&str]| crate::store::Details {
        printer_type: Some("dymo.labelwriter-450".to_owned()),
        extensions: extensions.iter().map(|e| e.to_string()).collect(),
        ..Default::default()
    };
    let now = [
        "type.string",
        "cups.states",
        "label.page_size",
        "label.stop",
        "agent.id",
        "server.info",
    ];
    assert_eq!(fit(&lw(&now)), ["yes"]);
    let mut newer = now.to_vec();
    newer.push("label.page_size@2");
    assert_eq!(
        fit(&lw(&newer)),
        [
            "agent too new for this hub",
            "the server does not know `label.page_size@2`"
        ]
    );
    let older: Vec<&str> = now
        .iter()
        .copied()
        .filter(|e| *e != "cups.states")
        .collect();
    assert_eq!(
        fit(&lw(&older)),
        ["agent too old", "the agent does not have `cups.states`"]
    );
    assert_eq!(
        fit(&lw(&["type.string", "agent.id"])),
        ["the agent does not say what it knows"]
    );
    assert!(fits(&lw(&older)).contains("agent too old<br>the agent does not have `cups.states`"));
}

/// Item 4 (owner, 2026-12-08): a laser's `ALARM:X` with the gnea/grbl wiki's text; on other
/// machines, and for a code the wiki has no row for, the reason as it came.
#[test]
fn a_lasers_alarm_says_what_it_means() {
    assert_eq!(
        reason_text(MachineKind::Laser, "ALARM:2"),
        "ALARM:2: G-code motion target exceeds machine travel. Machine position safely retained. Alarm may be unlocked."
    );
    assert_eq!(reason_text(MachineKind::Laser, "ALARM:11"), "ALARM:11");
    assert_eq!(reason_text(MachineKind::Fdm, "ALARM:2"), "ALARM:2");
    assert_eq!(reason_text(MachineKind::Laser, "<b>"), "&lt;b&gt;");
}

#[test]
fn a_heater_says_how_it_is_doing() {
    assert_eq!(heat_note(Some(150.0), Some(215.0)), "▲ heating to 215 °C");
    assert_eq!(heat_note(Some(214.0), Some(215.0)), "target 215 °C");
    assert_eq!(heat_note(Some(120.0), Some(0.0)), "target off · ▼ cooling");
    assert_eq!(heat_note(Some(22.0), Some(0.0)), "target off");
    assert_eq!(heat_note(Some(22.0), None), "no target told");
    assert_eq!(heat_note(None, None), "not reported");
    assert!(flame("bed", Some(true)).contains(r#"data-on="true""#));
    assert!(flame("bed", None).contains(r#"data-on="""#));
}

/// #65: a device on an agent shows the agent's release (its `User-Agent-Version`, kept as
/// the firmware) and whether it is connected now.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_device_on_an_agent_shows_its_release_and_state(pool: sqlx::PgPool) {
    let store = store::Store::for_test(&pool).await;
    let (space, id, token) = store
        .register_test_machine("LW450", maker_connect_protocol::MachineKind::Label)
        .await;
    let report = maker_connect_protocol::Telemetry {
        state: maker_connect_protocol::MachineState::Idle,
        firmware: Some("Maker Connect agent v0.3.0-v2ui.9".into()),
        ..Default::default()
    };
    store.report(&token, &report).await.unwrap();
    let machine = store.machine(space, &id).await.unwrap().unwrap();
    let card = connection(&machine);
    assert!(
        card.contains("<dt>Agent version</dt><dd>v0.3.0-v2ui.9</dd>"),
        "{card}"
    );
    let state = if machine.online {
        "Connected"
    } else {
        "Not connected"
    };
    assert!(
        card.contains(&format!("<dt>State</dt><dd>{state}</dd>")),
        "{card}"
    );
}

/// Step 3e, E11: a scale's page has one live line, status then weight and unit, as the scale says them.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_scale_shows_one_live_line(pool: sqlx::PgPool) {
    let store = store::Store::for_test(&pool).await;
    let (space, id, token) = store
        .register_test_machine("Postal", maker_connect_protocol::MachineKind::Scale)
        .await;
    let reading = |status: u8, text: &str| maker_connect_protocol::ScaleReading {
        status,
        status_text: text.into(),
        unit: 2,
        unit_name: "g".into(),
        exponent: -1,
        raw: 1234,
        weight: 123.4,
    };
    let report = |r| maker_connect_protocol::Telemetry {
        state: maker_connect_protocol::MachineState::Idle,
        scale: Some(r),
        ..Default::default()
    };
    store.report(&token, &report(reading(4, ""))).await.unwrap();
    let machine = store.machine(space, &id).await.unwrap().unwrap();
    let page = overview(&machine, None, "");
    assert!(
        page.contains(r#"<span data-live="scale">123.4 g</span>"#),
        "{page}"
    );
    store
        .report(&token, &report(reading(3, "Weighing...")))
        .await
        .unwrap();
    let machine = store.machine(space, &id).await.unwrap().unwrap();
    assert!(
        overview(&machine, None, "")
            .contains(r#"<span data-live="scale">Weighing... · 123.4 g</span>"#)
    );
}

/// A command's outcome is words on its own filled block (`.badge.finished`, `.badge.rejected`):
/// no rule outside the job lists recolours a badge's words without its block, which left them
/// in the block's own colour (green on green in the dark theme).
#[test]
fn a_badge_keeps_its_words_readable() {
    for rule in MACHINE_STYLE.split('}') {
        let Some((selector, body)) = rule.split_once('{') else {
            continue;
        };
        for one in selector.split(',') {
            let one = one.trim();
            if one.contains(".badge.") && !one.contains(".job-history") {
                assert!(body.contains("background"), "{one} {{{body}}}");
            }
        }
    }
}

/// #148 step 1: a Marlin printer on the agent shows the name it gives itself in M115
/// (`MACHINE_TYPE`) beside the profile choice, also when a profile was chosen for it; a
/// printer that is not a Marlin on the agent does not.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_marlin_printer_says_what_it_calls_itself(pool: sqlx::PgPool) {
    let store = store::Store::for_test(&pool).await;
    let (space, id, _) = store.add_test_machine("prusa/mini", None).await;
    let mut machine = store.machine(space, &id).await.unwrap().unwrap();
    let mut details = machine.details.clone().unwrap_or_default();
    details.firmware_info = Some(
        serde_json::json!({"FIRMWARE_NAME": "Marlin 2.0.9.3", "MACHINE_TYPE": " Ender 5 <Pro> "})
            .as_object()
            .unwrap()
            .clone(),
    );
    details.printer_type = Some("prusa.mini".to_owned());
    machine.details = Some(details.clone());
    assert!(!settings(&machine, &[], false).contains("data-calls-itself"));
    details.printer_type = Some(crate::prusa_connect::MARLIN_AGENT.to_owned());
    machine.details = Some(details);
    assert!(
        settings(&machine, &[], false)
            .contains("This printer calls itself: <b>Ender 5 &lt;Pro&gt;</b>"),
        "trimmed and escaped"
    );
}

/// A printer on Prusa Connect has no bed mesh on its page: the protocol carries none. The
/// same printer through an agent has it.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn no_bed_mesh_over_prusa_connect(pool: sqlx::PgPool) {
    let store = store::Store::for_test(&pool).await;
    let (space, agent, _) = store.add_test_machine("prusa/mini", None).await;
    let agent = store.machine(space, &agent).await.unwrap().unwrap();
    assert!(shows_bed_mesh(&agent), "through an agent: {}", agent.link);
    let (_, connect, _) = store
        .add_test_machine("prusa/mini", Some("prusa-connect"))
        .await;
    let connect = store.machine(space, &connect).await.unwrap().unwrap();
    assert!(!shows_bed_mesh(&connect));
}

/// Seen on the MINI (2026-11-08): a print started from its USB stick had no Stop
/// anywhere. Whatever prints, the hub's job or the printer's own, has Stop.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn every_print_has_stop(pool: sqlx::PgPool) {
    let store = store::Store::for_test(&pool).await;
    let (space, mini, token) = store.add_test_machine("prusa/mini", None).await;
    let actions = async |store: &store::Store| {
        let machine = store.machine(space, &mini).await.unwrap().unwrap();
        let card = job_card(&machine);
        let form = card
            .split("<form class=\"job-actions\"")
            .nth(1)
            .unwrap()
            .split('>')
            .next()
            .unwrap()
            .to_owned();
        (form, card)
    };
    // Idle: no job, so no buttons.
    let idle = maker_connect_protocol::Telemetry {
        state: maker_connect_protocol::MachineState::Idle,
        ..Default::default()
    };
    store.report(&token, &idle).await.unwrap();
    assert!(actions(&store).await.0.contains("hidden"));
    // Printing what the printer runs itself (no job of the hub's): Stop shown.
    for state in [
        maker_connect_protocol::MachineState::Busy,
        maker_connect_protocol::MachineState::Paused,
        maker_connect_protocol::MachineState::Attention,
    ] {
        let printing = maker_connect_protocol::Telemetry {
            state,
            job: Some(maker_connect_protocol::JobProgress {
                file: String::new(),
                done: 5,
                total: 100,
                elapsed_s: Some(752),
                remaining_s: Some(3540),
            }),
            ..Default::default()
        };
        store.report(&token, &printing).await.unwrap();
        let (form, card) = actions(&store).await;
        assert!(!form.contains("hidden"), "{state:?}: {form}");
        assert!(card.contains(r#"value="stop""#));
        assert!(card.contains("a print the printer runs itself"));
    }
}

/// A laser's Stop (a soft reset) and its hint are there only while a job runs: with no
/// job the hub answers 404 and with a loaded one 409 (files.rs control_job).
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_laser_has_stop_only_while_a_job_runs(pool: sqlx::PgPool) {
    let store = store::Store::for_test(&pool).await;
    let (space, laser, _) = store.add_test_machine("ortur/lm2-pro-s2", None).await;
    let mut machine = store.machine(space, &laser).await.unwrap().unwrap();
    let shown = |machine: &Machine| {
        let card = job_card(machine);
        let tag = |at: &str| {
            card.split(at)
                .nth(1)
                .unwrap()
                .split('>')
                .next()
                .unwrap()
                .to_owned()
        };
        (
            !tag("<form class=\"job-actions\"").contains("hidden"),
            !tag("data-laser-stop").contains("hidden"),
        )
    };
    assert_eq!(shown(&machine), (false, false), "idle: no Stop, no hint");
    let job = |state| store::Job {
        id: 1,
        machine_id: laser.clone(),
        file_id: "f".into(),
        file_name: "sign.gcode".into(),
        state,
        created_at: 0,
        started_at: None,
        ended_at: None,
        reason: None,
        from_line: None,
        restart_line: None,
        by: None,
    };
    machine.job = Some(job(store::JobState::Loaded));
    assert_eq!(shown(&machine), (false, false), "loaded: no Stop, no hint");
    machine.job = Some(job(store::JobState::Printing));
    assert_eq!(shown(&machine), (true, true), "running: Stop and hint");
    let card = job_card(&machine);
    assert!(card.contains(">Emergency stop (soft reset)</button>"));
    assert!(!card.contains("also while it frames"));
}

/// #208: while a print runs or is paused, Load and Unload are off with the reason and Filament
/// change is offered; behind PrusaLink it is off (no G-code while printing); on the Marlin agent
/// only once paused. Idle again: Load and Unload back.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn filament_is_locked_while_a_print_runs(pool: sqlx::PgPool) {
    use maker_connect_protocol::MachineState::{Busy, Idle, Paused};
    let store = store::Store::for_test(&pool).await;
    let (space, mini, _) = store.add_test_machine("prusa/mini", None).await;
    let mut machine = store.machine(space, &mini).await.unwrap().unwrap();
    machine.link = "prusa-connect".into();
    machine.online = true;
    let mut card = |state, printer_type: Option<&str>| {
        machine.telemetry = Some(maker_connect_protocol::Telemetry {
            state,
            ..Default::default()
        });
        machine.details = Some(store::Details {
            printer_type: printer_type.map(str::to_owned),
            ..Default::default()
        });
        filament_card(&machine, true)
    };
    let change_on = r#"value="filament-change""#;
    for state in [Busy, Paused] {
        let c = card(state, Some("2.1.0"));
        assert!(c.contains(change_on), "Buddy {state:?}: {c}");
        assert!(!c.contains(r#"value="unload-filament""#), "{c}");
        assert!(c.contains(crate::commands::NOT_WHILE_PRINTING), "{c}");
        let c = card(state, Some("1.3.1"));
        assert!(
            !c.contains(change_on) && c.contains("PrusaLink runs no G-code"),
            "{c}"
        );
    }
    let c = card(Busy, Some(crate::prusa_connect::MARLIN_AGENT));
    assert!(
        !c.contains(change_on) && c.contains("pause the print first"),
        "{c}"
    );
    assert!(card(Paused, Some(crate::prusa_connect::MARLIN_AGENT)).contains(change_on));
    let c = card(Idle, Some("2.1.0"));
    assert!(
        c.contains(r#"value="unload-filament""#) && !c.contains("Filament change"),
        "{c}"
    );
}
