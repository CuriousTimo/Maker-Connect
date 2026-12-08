/// A printer on PrusaLink: its first storage is its own folder as its INFO named it, then its
/// SD card; a Buddy printer's stays `/usb`.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn prusalinks_storages_are_its_own(pool: sqlx::PgPool) {
    let store = crate::store::Store::for_test(&pool).await;
    let storage = |path: &str, read_only| crate::store::Storage {
        kind: String::new(),
        path: path.into(),
        free_bytes: None,
        read_only,
    };
    for (printer_type, first) in [("1.3.1", "/PrusaLink gcodes"), ("2.1.0", "/usb")] {
        let (space, id, _) = store
            .add_test_machine("prusa/mk3s", Some("prusa-connect"))
            .await;
        let details = crate::store::Details {
            printer_type: Some(printer_type.into()),
            storages: vec![
                storage("/PrusaLink gcodes", false),
                storage("/SD Card", true),
            ],
            ..Default::default()
        };
        store
            .set_details(&store.token_of(&id).await, &details)
            .await
            .unwrap();
        let machine = store.machine(space, &id).await.unwrap().unwrap();
        assert_eq!(storages_of(&machine)[0].path, first, "{printer_type}");
    }
}
/// Prusa Connect's `TestARefusalForAHeldFileSaysWhatToClose` (`files_internal_test.go:339-356`).
#[test]
fn a_refusal_for_a_held_file_says_what_to_close() {
    let held = super::held_explained("File is being transferred");
    assert!(
        !held.contains("transferred")
            && held.contains("kept its file")
            && held.contains("print preview")
    );
    for reason in ["File is busy", "File not found", ""] {
        assert_eq!(super::held_explained(reason), reason);
    }
}

use super::*;

#[test]
fn paths_stay_on_the_stick() {
    assert_eq!(storage_path("/usb/", "/usb").as_deref(), Some("/usb"));
    assert_eq!(
        storage_path("/usb/PARTS/A.GCO", "/usb").as_deref(),
        Some("/usb/PARTS/A.GCO")
    );
    for bad in [
        "/",
        "/etc/passwd",
        "/usb/../x",
        "usb/a",
        "/usbx",
        "/usb/a\\b",
        "/usb/\"x",
    ] {
        assert!(storage_path(bad, "/usb").is_none(), "{bad}");
    }
    assert_eq!(parent("/usb/a/b.gcode"), "/usb/a");
    assert_eq!(parent("/usb/b.gcode"), "/usb");
}

#[test]
fn names_on_the_stick_are_plain_and_free() {
    assert_eq!(
        stick_name("Benchy 0.2mm PLA.gcode", &[]),
        "Benchy_0_2mm_PLA.gcode"
    );
    let taken = vec!["cube.bgcode".to_owned(), "CUBE-2.BGCODE".to_owned()];
    assert_eq!(stick_name("cube.bgcode", &taken), "cube-3.bgcode");
    // A `.bgcode` in the agent's storage: converted, named as libbgcode's command names it.
    assert_eq!(agent_name("Cube 0.2mm.bgcode"), "Cube 0.2mm.gcode");
    assert_eq!(agent_name("cube.BGCODE"), "cube.gcode");
    assert_eq!(agent_name("cube.gcode"), "cube.gcode");
    assert_eq!(stick_name("ü.gcode", &[]), "file.gcode");
}

#[test]
fn a_command_is_logged_on_one_line() {
    assert_eq!(for_the_log("G28\nG1 X10"), "G28 | G1 X10");
}
