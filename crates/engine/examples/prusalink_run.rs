//! Runs our PrusaLink port (`ports::prusalink::prusa_link`) in the foreground on a serial port, as
//! `scripts/mk3-harness/run_prusalink.py` runs PrusaLink itself: `prusalink -f -c <config> -s
//! <port>`, then after `<seconds>` what `Daemon.sigterm` does, `prusa_link.stop()`
//! (`daemon.py:85-92`). The web server (`daemon.py:41-46`) is not ported.
//!
//! Usage: prusalink_run <config.ini> <serial-port> <seconds>
use maker_connect_engine::ports::prusalink::config::{Args, Config, Settings, Value};
use maker_connect_engine::ports::prusalink::prusa_link::PrusaLink;
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let [config, port, seconds] = &a[..] else {
        eprintln!("usage: prusalink_run <config.ini> <serial-port> <seconds>");
        std::process::exit(2);
    };
    let mut args = Args::fake(Path::new(config));
    args.serial_port = Some(port.clone());
    let cfg = Config::new(&args).expect("Config");
    let Ok(Value::Str(settings)) = cfg.printer.attr("settings") else {
        panic!("printer.settings")
    };
    let settings = Settings::new(Path::new(&settings)).expect("Settings");
    let link = PrusaLink::new(cfg, settings).expect("PrusaLink");
    std::thread::sleep(std::time::Duration::from_secs_f64(
        seconds.parse().expect("seconds"),
    ));
    link.stop(false).expect("stop");
}
