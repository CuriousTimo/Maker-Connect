//! PrusaLink's `tests/test_print_stats.py` (`171148ce`), test by test. `patch.object(module,
//! "time", ...)` is the stats' [`Clock`].

use std::collections::VecDeque;

use super::*;

/// The `stats` fixture (`:14-17`), with a clock giving `times` one after another (the last one
/// again when they run out).
fn stats(times: &[f64]) -> LinkPrintStats {
    let times = Arc::new(Mutex::new(times.iter().copied().collect::<VecDeque<f64>>()));
    let clock: Clock = Arc::new(move || {
        let mut times = times.lock().unwrap();
        if times.len() > 1 {
            times.pop_front().unwrap()
        } else {
            times.front().copied().unwrap_or(0.0)
        }
    });
    LinkPrintStats::with_clock(Arc::new(Mutex::new(Model::new())), clock)
}

fn gcode(name: &str, content: &str) -> String {
    let path =
        std::env::temp_dir().join(format!("print-stats-{name}-{}.gcode", std::process::id()));
    std::fs::write(&path, content).unwrap();
    path.to_string_lossy().into_owned()
}

/// The data are stored in the model (`:20-25`)
#[test]
fn test_initial_state() {
    let stats = stats(&[1.0]);
    assert!(Arc::ptr_eq(
        stats.model.lock().unwrap().print_stats.as_ref().unwrap(),
        &stats.data
    ));
    assert_eq!(stats.data().print_time, 0.0);
    assert!(!stats.data().has_inbuilt_stats);
    assert_eq!(stats.data().total_gcode_count, 0);
}

/// Comments and empty lines are not counted (`:28-35`)
#[test]
fn test_track_new_print_counts_gcodes() {
    let stats = stats(&[1.0]);
    let path = gcode("counts", "; header\nG28\n\nG1 X1 ; move\n  \nM104 S200\n");
    stats.track_new_print(&path, None).unwrap();
    assert_eq!(stats.data().total_gcode_count, 3);
    assert!(!stats.data().has_inbuilt_stats);
    assert_eq!(stats.data().start_gcode_number, 0);
}

/// M73 means the file reports progress on its own (`:38-46`)
#[test]
fn test_track_new_print_inbuilt_stats() {
    let stats = stats(&[1.0]);
    let path = gcode("inbuilt", "G28\nM73 P0 R10\nG1 X1\n");
    stats.track_new_print(&path, Some(7)).unwrap();
    assert!(stats.data().has_inbuilt_stats);
    assert_eq!(stats.data().start_gcode_number, 7);
    // Counting stops on the first M73
    assert_eq!(stats.data().total_gcode_count, 2);
}

/// Previous values do not leak into the next print (`:49-59`)
#[test]
fn test_track_new_print_resets() {
    let stats = stats(&[1.0]);
    {
        let mut data = stats.data();
        data.print_time = 100.0;
        data.has_inbuilt_stats = true;
        data.total_gcode_count = 50;
    }
    let path = gcode("resets", "G28\n");
    stats.track_new_print(&path, None).unwrap();
    assert_eq!(stats.data().print_time, 0.0);
    assert!(!stats.data().has_inbuilt_stats);
    assert_eq!(stats.data().total_gcode_count, 1);
}

/// The print time sums the lengths of the segments (`:62-71`)
#[test]
fn test_time_segments() {
    let stats = stats(&[0.0, 100.0, 110.0, 200.0]);
    stats.start_time_segment();
    stats.end_time_segment();
    stats.data().segment_start = None;
    // No running segment, so nothing is added
    stats.end_time_segment();
    assert_eq!(stats.data().print_time, 10.0);
    assert_eq!(stats.data().segment_start, None);
}

/// Closed time plus the running segment (`:74-79`)
#[test]
fn test_get_time_printing() {
    let stats = stats(&[0.0, 130.0]);
    stats.data().print_time = 5.0;
    stats.data().segment_start = Some(100.0);
    assert_eq!(stats.get_time_printing().unwrap(), 35.0);
}

/// Linear estimation from the share of the executed gcodes (`:82-90`)
#[test]
fn test_get_stats() {
    let stats = stats(&[0.0, 600.0]);
    {
        let mut data = stats.data();
        data.total_gcode_count = 200;
        data.start_gcode_number = 0;
        data.print_time = 0.0;
        data.segment_start = Some(0.0);
    }
    // 100 gcodes done in 600 seconds -> another 600 seconds, 10 minutes
    assert_eq!(stats.get_stats(100).unwrap(), (50, 10));
}

/// Gcodes executed before the recovery do not count into the speed (`:93-101`)
#[test]
fn test_get_stats_after_power_panic() {
    let stats = stats(&[0.0, 300.0]);
    {
        let mut data = stats.data();
        data.total_gcode_count = 200;
        data.start_gcode_number = 100;
        data.print_time = 0.0;
        data.segment_start = Some(0.0);
    }
    // 50 gcodes since the recovery in 300 s, 50 to go -> 5 minutes
    assert_eq!(stats.get_stats(150).unwrap(), (75, 5));
}

/// The tail commands are reported as 100 % (`:104-111`)
#[test]
fn test_get_stats_tail() {
    let stats = stats(&[0.0, 60.0]);
    {
        let mut data = stats.data();
        data.total_gcode_count = 200;
        data.start_gcode_number = 0;
        data.segment_start = Some(0.0);
    }
    let (percent, _) = stats.get_stats(200 - TAIL_COMMANDS).unwrap();
    assert_eq!(percent, 100);
}
