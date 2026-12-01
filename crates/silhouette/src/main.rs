//! `mc-silhouette`: the device half of inkscape-silhouette's `sendto_silhouette.py`
//! (`d3c97e4`, `effect()` :1203-1320) and `Graphtec.SilhouetteCameo._find_usb_device`
//! (:507-629). GPL-2.0-only; started by the Maker Connect agent per job.
//!
//! Input (stdin): one JSON job, `{"setup": {...}, "plot": {...}}`, the values
//! `sendto_silhouette.py` passes to `dev.setup()` and `dev.plot()` after its own normalisation
//! (:1176-1181: pressure 0 and speed 0 are `null`, depth -1 is `null`). The job format is ours.
//! Output (stdout): JSON lines: `{"model": .., "status": ..}` after the first status query,
//! `{"firmware": ..}`, `{"progress": [done, total]}` from `progress_cb`, then
//! `{"status": "...", "bbox": [...]}` or `{"error": "..."}`. The log goes to stderr.
//! `--probe`: only `{"model": ..}`, the known cutter on USB, nothing sent.
//!
//! Flags: `--cmdfile <path>` (their `--cmdfile`), `--inc-queries`, `--dry-run`,
//! `--force-hardware <name>`, `--wait-done` (their `--wait_done`: after sending, poll until the cutter
//! is no longer `moving`).

/// The build's stamp, kept in the program's bytes: the hub reads it from a download to show which
/// build it is (`add_machine_page.rs`, `stamp`): `MC-BUILD:<version> <commit> <built>`.
#[used]
static STAMP: &str = concat!(
    "MC-BUILD:",
    env!("MC_VERSION"),
    " ",
    env!("MC_COMMIT"),
    " ",
    env!("MC_BUILT"),
    "\n"
);

use mc_silhouette::*;
use nusb::MaybeFuture;
use serde::Deserialize;
use std::io::{Read, Write};
use std::time::{Duration, Instant};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JobSetup {
    media: i64,
    pen: Option<bool>,
    toolholder: Option<i64>,
    cuttingmat: Option<String>,
    sharpencorners: bool,
    sharpencorners_start: f64,
    sharpencorners_end: f64,
    autoblade: bool,
    depth: Option<i64>,
    sw_clipping: bool,
    bladediameter: f64,
    pressure: Option<i64>,
    speed: Option<i64>,
    skip_init: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JobPlot {
    pathlist: Vec<Vec<(f64, f64)>>,
    mediawidth: f64,
    mediaheight: f64,
    x_off: f64,
    y_off: f64,
    bboxonly: bool,
    endposition: String,
    end_offset: f64,
    autocrop: bool,
    skip_init: bool,
    skip_reset: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Job {
    setup: JobSetup,
    plot: JobPlot,
}

fn out(v: serde_json::Value) {
    let mut o = std::io::stdout().lock();
    let _ = writeln!(o, "{v}");
    let _ = o.flush();
}

/// `_find_usb_device` (`Graphtec.py:507-629`): the first `DEVICE` entry present, else on Linux
/// and Windows any Graphtec device. Linux: kernel driver detached, `set_configuration()` and
/// `set_interface_altsetting()` with errors ignored (:592-627); macOS: `claimInterface(0)` (:587).
fn find_usb_device(log: &mut dyn Write) -> Result<Option<Found>, String> {
    let list: Vec<nusb::DeviceInfo> = match nusb::list_devices().wait() {
        Ok(l) => l.collect(),
        Err(_) => Vec::new(),
    };
    let mut found = None;
    for row in DEVICE {
        if let Some(d) = list
            .iter()
            .find(|d| d.vendor_id() == row.1 && d.product_id() == row.2)
        {
            found = Some((Hardware::from_row(row), d.clone()));
            break;
        }
    }
    if found.is_none() && !cfg!(target_os = "macos") {
        if let Some(d) = list.iter().find(|d| d.vendor_id() == VENDOR_ID_GRAPHTEC) {
            let mut hw = Hardware::from_row(&("", 0, 0, None, None, None, false, None));
            hw.name = format!("Unknown Graphtec device  0x{:04x}", d.product_id());
            if cfg!(target_os = "windows") {
                hw.name = format!("Unknown Graphtec device 0x{:04x}", d.product_id());
            }
            hw.vendor_id = Some(d.vendor_id());
            hw.product_id = Some(d.product_id());
            found = Some((hw, d.clone()));
        }
    } else if found.is_none() {
        let _ = writeln!(
            log,
            "device fallback under macosx not implemented. Help adding code!"
        );
    }
    let Some((hardware, info)) = found else {
        return Ok(None);
    };
    let _ = writeln!(
        log,
        "{} found on usb bus={} addr={}",
        hardware.name,
        info.bus_id(),
        info.device_address()
    );
    let dev = info.open().wait().map_err(|e| e.to_string())?;
    let interface = if cfg!(target_os = "linux") {
        let i = dev
            .detach_and_claim_interface(0)
            .wait()
            .map_err(|e| e.to_string())?;
        if let Some(c) = dev.configurations().next() {
            let _ = dev.set_configuration(c.configuration_value()).wait();
        }
        let _ = i.set_alt_setting(0).wait();
        i
    } else {
        dev.claim_interface(0).wait().map_err(|e| e.to_string())?
    };
    let location = format!("usb bus={} addr={}", info.bus_id(), info.device_address());
    let t = UsbTransport::new(&interface, location)?;
    Ok(Some((hardware, Box::new(t))))
}

/// Ours, for the agent: which known cutter is on USB, by the ids of `DEVICE` (as `_find_usb_device`
/// looks, :515-530), without opening it: nothing is sent. `{"model": name or null}`.
fn probe() -> Result<(), String> {
    let list: Vec<nusb::DeviceInfo> = nusb::list_devices()
        .wait()
        .map(|l| l.collect())
        .unwrap_or_default();
    let model = DEVICE
        .iter()
        .find(|row| {
            list.iter()
                .any(|d| d.vendor_id() == row.1 && d.product_id() == row.2)
        })
        .map(|row| row.0);
    out(serde_json::json!({ "model": model }));
    Ok(())
}

fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let (mut cmdfile, mut inc_queries, mut dry_run, mut force, mut wait_done) =
        (None, false, false, None, false);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--cmdfile" => cmdfile = Some(args.next().ok_or("--cmdfile needs a path")?),
            "--inc-queries" => inc_queries = true,
            "--dry-run" => dry_run = true,
            "--force-hardware" => force = Some(args.next().ok_or("--force-hardware needs a name")?),
            "--wait-done" => wait_done = true,
            "--probe" => return probe(),
            _ => return Err(format!("unknown argument {a}")),
        }
    }
    let mut input = String::new();
    std::io::stdin()
        .read_to_string(&mut input)
        .map_err(|e| e.to_string())?;
    let job: Job = serde_json::from_str(&input).map_err(|e| format!("job: {e}"))?;

    let mut log: Box<dyn Write> = Box::new(std::io::stderr());
    let found = find_usb_device(&mut *log)?;
    let cmdfile: Option<Box<dyn Write>> = match cmdfile {
        Some(p) => Some(Box::new(
            std::fs::File::create(p).map_err(|e| e.to_string())?,
        )),
        None => None,
    };
    // writeProgress (sendto_silhouette.py:949-962): the first call starts the clock; what is sent
    // within its first second counts as the cutter's buffer (`device_buffer_perc`). Graphtec's
    // write() calls it only between 4096-byte chunks (:767-770) and safe_write sends at most 1024,
    // so in a job the first call is :1286, after the cut was sent.
    let clock: std::rc::Rc<std::cell::Cell<Option<(Instant, f64)>>> = Default::default();
    let c = clock.clone();
    let write_progress = move |done: usize, total: usize| {
        let perc = 100.0 * done as f64 / total as f64;
        let (start, mut buf) = c.get().unwrap_or((Instant::now(), 0.0));
        if start.elapsed().as_secs_f64() < 1.0 {
            buf = perc;
        }
        c.set(Some((start, buf)));
        out(serde_json::json!({"progress": [done, total]}));
    };
    let wp = write_progress.clone();
    let cb: ProgressCb = Box::new(move |done, total, _msg| wp(done, total));
    let mut dev = SilhouetteCameo::new(
        log,
        cmdfile,
        inc_queries,
        dry_run,
        Some(cb),
        force.as_deref(),
        found,
    )?;

    // require_media_loaded (sendto_silhouette.py:457-486)
    let state = dev
        .status()
        .map_err(|e| format!("Could not query cutter status before starting: {e}"))?;
    let _ = writeln!(dev.log, "status={state}");
    out(serde_json::json!({"model": dev.hardware.name, "status": state.to_string()}));
    match state {
        Status::Ready | Status::Moving => {}
        Status::Unloaded => {
            return Err("No media is loaded. Load media into the cutter and try again.".into());
        }
        s => {
            return Err(format!(
                "Cannot determine whether media is loaded (status={s}). Job aborted."
            ));
        }
    }
    let v = dev.get_version()?;
    let _ = writeln!(
        dev.log,
        "device version: '{}'",
        v.as_deref().unwrap_or("None")
    );
    out(serde_json::json!({ "firmware": v }));

    let s = &job.setup;
    dev.setup(&Setup {
        media: s.media,
        pen: s.pen,
        toolholder: s.toolholder,
        cuttingmat: s.cuttingmat.clone(),
        sharpencorners: s.sharpencorners,
        sharpencorners_start: s.sharpencorners_start,
        sharpencorners_end: s.sharpencorners_end,
        autoblade: s.autoblade,
        depth: s.depth,
        sw_clipping: s.sw_clipping,
        bladediameter: s.bladediameter,
        pressure: s.pressure,
        speed: s.speed,
        skip_init: s.skip_init,
        ..Setup::default()
    })?;

    let p = &job.plot;
    let (mut x_off, mut y_off) = (p.x_off, p.y_off);
    if p.autocrop {
        let r = dev.plot(&Plot {
            pathlist: p.pathlist.clone(),
            mediawidth: p.mediawidth,
            mediaheight: p.mediaheight,
            margintop: Some(0.0),
            marginleft: Some(0.0),
            bboxonly: None,
            endposition: "start".into(),
            skip_init: p.skip_init,
            skip_reset: p.skip_reset,
            ..Plot::default()
        })?;
        // `len(bbox["bbox"].keys())` is never 0 here: plot() always fills it (:1643-1646).
        let _ = writeln!(
            dev.log,
            "autocrop left={:.1}mm top={:.1}mm",
            r.bbox.llx.unwrap_or(0.0),
            r.bbox.ury.unwrap_or(0.0)
        );
        x_off -= r.bbox.llx.unwrap_or(0.0);
        y_off -= r.bbox.ury.unwrap_or(0.0);
    }
    let r = dev.plot(&Plot {
        pathlist: p.pathlist.clone(),
        mediawidth: p.mediawidth,
        mediaheight: p.mediaheight,
        offset: Some((x_off, y_off)),
        bboxonly: Some(p.bboxonly),
        endposition: p.endposition.clone(),
        end_paper_offset: p.end_offset,
        skip_init: p.skip_init,
        skip_reset: p.skip_reset,
        ..Plot::default()
    })?;
    // :1286 writeProgress(1, 1, "bbox: ..."), then :1293-1320 (`len(bbox["bbox"].keys())` is
    // never 0: plot() fills it).
    write_progress(1, 1);
    let mut state = dev.status()?;
    let (start, device_buffer_perc) = clock.get().unwrap_or((Instant::now(), 0.0));
    let write_duration = start.elapsed().as_secs_f64();
    let percent_per_sec = if write_duration > 1.0 {
        (100.0 - device_buffer_perc) / write_duration
    } else {
        1000.0 // unreliable data
    };
    let mut wait_sec = 1.0;
    if percent_per_sec > 1.0 {
        while percent_per_sec * wait_sec < 1.6 {
            wait_sec *= 2.0;
        }
    }
    // Their caffeinate_process (macOS sleep inhibitor) is not ported; only wait_done keeps the loop.
    while wait_done && state == Status::Moving {
        std::thread::sleep(Duration::from_secs_f64(wait_sec));
        // (:1312-1314 lower device_buffer_perc: only their progress text uses it.)
        write_progress(1, 1);
        state = dev.status()?;
    }
    let b = &r.bbox;
    out(serde_json::json!({
        "status": state.to_string(),
        "bbox": [b.llx, b.ury, b.urx, b.lly],
        "count": b.count,
    }));
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        out(serde_json::json!({ "error": e }));
        std::process::exit(1);
    }
}
