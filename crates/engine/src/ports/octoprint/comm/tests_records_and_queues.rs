//! Tests of `comm.rs`, the port of OctoPrint 1.11.8 `src/octoprint/util/comm.py` (parts at 2.0.2 `plugins/serial_connector/serial_comm.py`, as each names).
//! Ports of `tests/util/test_comm_helpers.py` `TestPositionRecord` and `TestTemperatureRecord`,
//! then tests marked "ours" for the queue classes (the reference has none for them).
use super::*;

fn coords(items: &[(&str, f64)]) -> Vec<(&'static str, Option<f64>)> {
    items
        .iter()
        .map(|(k, v)| {
            (
                Box::leak(k.to_string().into_boxed_str()) as &'static str,
                Some(*v),
            )
        })
        .collect()
}

fn expected(items: &[(&str, f64)], extra_none: &[&str]) -> BTreeMap<String, Option<f64>> {
    let mut e: BTreeMap<String, Option<f64>> = items
        .iter()
        .map(|(k, v)| (k.to_string(), Some(*v)))
        .collect();
    for k in extra_none {
        e.insert(k.to_string(), None);
    }
    e
}

// TestPositionRecord.test_as_dict_regular
#[test]
fn test_as_dict_regular() {
    let c = [("x", 1.0), ("y", 2.0), ("z", 3.0), ("e", 4.0)];
    let position = PositionRecord::new(&coords(&c));
    assert_eq!(position.as_dict(), expected(&c, &["f", "t"]));
}

// TestPositionRecord.test_as_dict_extra_e
#[test]
fn test_as_dict_extra_e() {
    let c = [("x", 1.0), ("y", 2.0), ("z", 3.0), ("e0", 4.0), ("e1", 5.0)];
    let position = PositionRecord::new(&coords(&c));
    assert_eq!(position.as_dict(), expected(&c, &["e", "f", "t"]));
}

// TestPositionRecord.test_copy_from_regular
#[test]
fn test_copy_from_regular() {
    let c = [("x", 1.0), ("y", 2.0), ("z", 3.0), ("e", 4.0)];
    let position1 = PositionRecord::new(&coords(&c));
    let mut position2 = PositionRecord::new(&[]);

    position2.copy_from(&position1);

    assert_eq!(position2.as_dict(), expected(&c, &["f", "t"]));
}

// TestPositionRecord.test_copy_from_extra_e
#[test]
fn test_copy_from_extra_e() {
    let c = [("x", 1.0), ("y", 2.0), ("z", 3.0), ("e0", 4.0), ("e1", 5.0)];
    let position1 = PositionRecord::new(&coords(&c));
    let mut position2 = PositionRecord::new(&[]);

    position2.copy_from(&position1);

    assert_eq!(position2.as_dict(), expected(&c, &["e", "f", "t"]));
}

// TestPositionRecord.test_copy_from_extra_e_changed
#[test]
fn test_copy_from_extra_e_changed() {
    let c1 = [("x", 1.0), ("y", 2.0), ("z", 3.0), ("e0", 4.0), ("e1", 5.0)];
    let position1 = PositionRecord::new(&coords(&c1));

    let c2 = [
        ("x", 2.0),
        ("y", 4.0),
        ("z", 6.0),
        ("e0", 8.0),
        ("e1", 10.0),
        ("e2", 12.0),
    ];
    let mut position2 = PositionRecord::new(&coords(&c2));

    let expected_before = expected(&c2, &["e", "f", "t"]);
    assert_eq!(position2.as_dict(), expected_before);

    position2.copy_from(&position1);

    let expected_after = expected(&c1, &["e", "f", "t"]);
    assert_eq!(position2.as_dict(), expected_after);
}

// TestTemperatureRecord.test_set_custom (@data)
#[test]
fn test_set_custom() {
    for identifier in [
        "TX",
        "B2",
        "BX",
        "SOMETHING_CUSTOM",
        "1234B456",
        "blub",
        "fnord",
        "C1",
        "CX",
    ] {
        let mut temperature = TemperatureRecord::new();

        temperature
            .set_custom(identifier, Some(1.0), Some(2.0))
            .unwrap();

        assert!(
            temperature.custom().iter().any(|(k, _)| k == identifier),
            "{identifier}"
        );
    }
}

// TestTemperatureRecord.test_set_custom_reserved (@data)
#[test]
fn test_set_custom_reserved() {
    for identifier in ["T", "T1", "T42", "B", "C"] {
        let mut temperature = TemperatureRecord::new();

        match temperature.set_custom(identifier, Some(1.0), Some(2.0)) {
            Ok(()) => panic!("Expected ValueError for reserved identifier {identifier}"),
            Err(ex) => assert!(ex.0.contains("is a reserved identifier")),
        }
    }
}

// ---- ours: not in the reference's tests --------------------------------------------------

/// ours: `TemperatureRecord.set_tool/_to_new_tuple/as_script_dict` as the Python code reads.
#[test]
fn ours_temperature_record_to_new_tuple() {
    let mut t = TemperatureRecord::new();
    t.set_tool(0, Some(20.0), None);
    t.set_tool(0, None, Some(200.0));
    t.set_bed(Some(1.0), Some(2.0));
    t.set_bed(None, None);
    assert_eq!(t.tools(), vec![(0, (Some(20.0), Some(200.0)))]);
    assert_eq!(t.bed(), (Some(1.0), Some(2.0)));
    let d = t.as_script_dict();
    assert_eq!(
        d[0],
        (
            ScriptKey::Tool(0),
            ScriptTemp {
                actual: Some(20.0),
                target: Some(200.0)
            }
        )
    );
}

/// ours: CommandQueue: type uniqueness, order, blocked() and clear().
#[test]
fn ours_command_queue() {
    let q: CommandQueue<&str, &str> = CommandQueue::new(0);
    q.put("a", Some("T"), true, None).unwrap();
    assert!(matches!(
        q.put("b", Some("T"), true, None),
        Err(PutError::Raised(_))
    ));
    q.put("c", None, true, None).unwrap();
    q.prepend("p", None, true, None).unwrap();
    assert_eq!(q.get(true, None).unwrap(), "p");
    {
        let _g = q.blocked();
        assert!(!q._unblocked.is_set());
    }
    assert!(q._unblocked.is_set());
    assert_eq!(q.clear(), vec!["a", "c"]);
    assert_eq!(q.get(false, None), Err(GetError::Empty));
}

/// ours: SendQueue: resend queue goes first, resend_active hides the send queue.
#[test]
fn ours_send_queue() {
    let q: SendQueue<&str, &str> = SendQueue::new(0);
    q.put("s1", None, None, true, None).unwrap();
    q.put("r1", None, Some("resend".into()), true, None)
        .unwrap();
    assert_eq!(q.qsize(), 2);
    q.set_resend_active(true);
    assert_eq!(q.qsize(), 1);
    assert_eq!(q.get(true, None).unwrap(), "r1");
    assert_eq!(q.get(false, None), Err(GetError::Empty));
    q.set_resend_active(false);
    assert_eq!(q.get(true, None).unwrap(), "s1");
}

/// ours: QueueMarker runs its callback and survives a panicking one.
#[test]
fn ours_queue_marker() {
    use std::sync::atomic::AtomicUsize;
    let n = Arc::new(AtomicUsize::new(0));
    let n2 = n.clone();
    SendQueueMarker::new(Some(Box::new(move || {
        n2.fetch_add(1, Ordering::SeqCst);
    })))
    .run();
    assert_eq!(n.load(Ordering::SeqCst), 1);
    QueueMarker::new(Some(Box::new(|| panic!("boom")))).run();
    QueueMarker::new(None).run();
}
