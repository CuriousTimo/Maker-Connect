use super::*;

/// The agent's page.
pub(crate) fn web(home: &Home, listen: &str) {
    let server = tiny_http::Server::http(listen).expect("listen");
    // what Add device could not do, shown once on the next page (ours)
    let mut refused: Option<String> = None;
    for mut request in server.incoming_requests() {
        let path = request.url().to_owned();
        let devices = &home.devices();
        if request.method() == &tiny_http::Method::Post {
            let mut body = String::new();
            let _ = request.as_reader().read_to_string(&mut body);
            let form = parse_form(&body);
            let device = form
                .get("device")
                .and_then(|f| devices.iter().find(|d| d.id() == *f));
            let mut back_to_cameras = device.is_some_and(|d| d.kind == Kind::Cameras);
            match (path.as_str(), device) {
                // One hub for the agent: `devices.ini` and each device's settings file get it.
                ("/hub", _) => {
                    let hub = hub_from_form(&form);
                    *HUB.lock().unwrap() = hub.clone();
                    home.save_list();
                    for agent in devices {
                        // a Marlin's process keeps its own file (`child.rs`)
                        if agent.kind == Kind::Marlin {
                            child::forward(agent, &path, &form);
                            continue;
                        }
                        let mut s = agent.settings.lock().unwrap();
                        set_hub(&mut s, &hub);
                        s.save(&agent.dir);
                    }
                }
                // #219: Add device, a type from the list; #220: a LabelWriter, a printer attached
                ("/add", _) => {
                    let added = match form.get("uri") {
                        Some(uri) => Some(
                            labelwriters_attached()
                                .iter()
                                .find(|f| &f.uri == uri)
                                .map_or_else(
                                    || Err(format!("{uri}: not attached.")),
                                    |f| home.add_labelwriter(f),
                                ),
                        ),
                        None => form
                            .get("type")
                            .and_then(|t| Kind::from_type(t))
                            .map(|k| home.add(k)),
                    };
                    match added {
                        Some(Ok(agent)) => back_to_cameras = agent.kind == Kind::Cameras,
                        Some(Err(why)) => refused = Some(why),
                        None => {}
                    }
                }
                // #219: Remove device, confirmed on the page
                ("/remove", Some(agent)) => home.remove(&agent.id()),
                ("/host", Some(agent)) => set_host(agent, &form),
                // WireGuard (#194): its fields while off, and Turn on / Turn off as every card's
                ("/wireguard", _) => {
                    if let Some(wg) = WG.get() {
                        set_wireguard(wg, devices, &form);
                    }
                }
                // the Stream Deck's Turn on / Turn off, as every card's (#191)
                ("/deck", _) => {
                    if let Some(deck) = DECK.get() {
                        deck.set_on(form.get("on").is_some_and(|v| v == "1"));
                    }
                }
                // the About tab's Update (#59): only a release of the hub's own version; the page
                // is answered (303 below) while the update runs in its own thread, so the answer
                // goes out long before the restart, as PrusaLink answers before its restart
                // (Prusa-Link `prusa/link/web/main.py:703-725`)
                ("/update", _) => {
                    let tag = form.get("tag").cloned().unwrap_or_default();
                    if hub_release(devices).is_some_and(|hub| update::fits_hub(&tag, &hub)) {
                        std::thread::spawn(move || update::from_page(&tag));
                    }
                }
                // a Marlin's own process does its forms (`child.rs`)
                ("/module" | "/reset", Some(agent)) if agent.kind == Kind::Marlin => {
                    child::forward(agent, &path, &form)
                }
                ("/module", Some(agent)) => set_module(agent, &form),
                ("/reset", Some(agent)) => reset(agent),
                _ => {}
            }
            // back to the tab the form is on: Settings for the hub and WireGuard
            let back: &[u8] = if matches!(path.as_str(), "/hub" | "/wireguard") {
                b"/settings"
            } else if path == "/update" {
                b"/about"
            } else if back_to_cameras {
                b"/cameras"
            } else {
                b"/"
            };
            let response = tiny_http::Response::empty(303)
                .with_header(tiny_http::Header::from_bytes(&b"Location"[..], back).unwrap());
            let _ = request.respond(response);
            continue;
        }
        // Part 16, step 6: a meter's waveforms while the hub reads them.
        if let Some(id) = path
            .strip_prefix("/meters/")
            .and_then(|r| r.strip_suffix("/waveform"))
        {
            if devices
                .iter()
                .any(|d| d.kind == Kind::OpenOsc && d.id() == id)
            {
                std::thread::spawn(move || waveform(request.into_writer()));
            } else {
                let _ = request.respond(tiny_http::Response::empty(404));
            }
            continue;
        }
        if path == "/events" {
            let devices = home.devices.clone();
            std::thread::spawn(move || events(&devices, request.into_writer()));
            continue;
        }
        let html = if path == "/about" {
            about_page(devices, false)
        } else if path == "/about?check=1" {
            about_page(devices, true)
        } else if path == "/cameras" {
            cameras_page(devices)
        } else if path == "/settings" {
            settings_page(devices)
        } else {
            page(devices, refused.take().as_deref())
        };
        let response = tiny_http::Response::from_string(html).with_header(
            tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"text/html; charset=utf-8"[..])
                .unwrap(),
        );
        let _ = request.respond(response);
    }
}

/// `/events` (server-sent events, ours): the page's live part each second it changes, a comment
/// every 15 s to keep the connection; ends when the page goes.
fn events(devices: &Mutex<Vec<Arc<Agent>>>, mut out: Box<dyn std::io::Write + Send>) {
    let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n";
    if out
        .write_all(head.as_bytes())
        .and_then(|_| out.flush())
        .is_err()
    {
        return;
    }
    let (mut last, mut quiet) = (String::new(), 0);
    loop {
        let now = live(&devices.lock().unwrap().clone());
        let sent = if now != last {
            quiet = 0;
            write!(out, "data: {now}\n\n")
        } else if quiet >= 15 {
            quiet = 0;
            out.write_all(b": keep-alive\n\n")
        } else {
            quiet += 1;
            Ok(())
        };
        if sent.and_then(|_| out.flush()).is_err() {
            return;
        }
        last = now;
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// Every `WAV:FRAM?` block as the meter sent it, one after the other, while the reader stays
/// (part 16, step 6). The port reads frames only while somebody is here (`openosc::VIEWERS`).
fn waveform(mut out: Box<dyn std::io::Write + Send>) {
    let head = "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n";
    if out
        .write_all(head.as_bytes())
        .and_then(|_| out.flush())
        .is_err()
    {
        return;
    }
    // Ours: two blocks may wait for a slow reader; a third is missed (not on the meter's wire).
    let (tx, rx) = std::sync::mpsc::sync_channel(2);
    maker_connect_engine::ports::openosc::VIEWERS
        .lock()
        .unwrap()
        .push(tx);
    for block in rx {
        if out.write_all(&block).and_then(|_| out.flush()).is_err() {
            return; // dropping `rx` lets the port see the viewer gone
        }
    }
}

/// The Hub form's fields.
pub(crate) fn hub_from_form(form: &std::collections::HashMap<String, String>) -> instances::Hub {
    instances::Hub {
        hostname: form.get("hostname").cloned().unwrap_or_default(),
        port: form.get("port").and_then(|p| p.parse().ok()).unwrap_or(0),
        tls: form.contains_key("tls"),
    }
}

/// Reset registration: the token forgotten, the socket closed.
pub(crate) fn reset(agent: &Agent) {
    let mut s = agent.settings.lock().unwrap();
    s.token.clear();
    s.save(&agent.dir);
    *agent.code.lock().unwrap() = None;
    drop(s);
    if let Some(ws) = agent.ws.lock().unwrap().clone() {
        ws.disconnect();
    }
}

fn esc(t: &str) -> String {
    t.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('"', "&quot;")
}

/// Turn on / Turn off (`/module`), the same on every device (#191). A Marlin's or a laser's Turn
/// on carries its port and baud rate, chosen while it is off (OctoPrint's Connection panel,
/// `connection.py`, with Connect as Turn on: owner, 2026-11-23, no Disconnect on the agent); its
/// port opens with the module and closes with it.
pub(crate) fn set_module(agent: &Arc<Agent>, form: &std::collections::HashMap<String, String>) {
    let on = form.get("on").is_some_and(|v| v == "1");
    {
        let mut s = agent.settings.lock().unwrap();
        if on && agent.kind.serial() {
            choose_port(&mut s, form);
        }
        if on && has_host(agent.kind) {
            match form_host(agent.kind, form) {
                Some(h) => s.host = h,
                None => return,
            }
            if agent.kind == Kind::Scpi {
                s.read_termination = form
                    .get("read_termination")
                    .and_then(|v| termination_from_file(v));
            }
        }
        s.on = on;
        s.save(&agent.dir);
    }
    if on {
        agent.module_on();
    } else {
        agent.module_off();
    }
}

/// Whether the device's address is given on the agent's page: a LAN device's, a Brother's.
pub(crate) fn has_host(kind: Kind) -> bool {
    matches!(kind, Kind::MegaCell | Kind::Tsp143 | Kind::Scpi) || kind.brother()
}

/// The form's address when it is one the device takes: the charger's and the Star's an IP address
/// as megacnc's `GenericIPAddressField` (part 12, #311); a Brother's a printer identifier one
/// `guess_backend` takes to a ported backend (#307: `usb://`/`0x`: pyusb, `tcp://`: network;
/// `linux_kernel` is not ported).
pub(crate) fn form_host(
    kind: Kind,
    form: &std::collections::HashMap<String, String>,
) -> Option<String> {
    use maker_connect_engine::ports::brother_ql::backends::guess_backend;
    let h = form.get("host")?.trim();
    let ok = if kind.brother() {
        matches!(guess_backend(h), Ok("pyusb" | "network"))
    } else if kind == Kind::Scpi {
        // part 14: a pyvisa resource name of a class the port covers (`rname`)
        maker_connect_engine::ports::pyvisa::rname::from_string(h).is_ok()
    } else {
        h.parse::<std::net::IpAddr>().is_ok()
    };
    ok.then(|| h.to_owned())
}

/// Ours (owner 2026-12-06): a LAN device's address changed while it is on (`/host`): saved, then its
/// port started again with it.
fn set_host(agent: &Arc<Agent>, form: &std::collections::HashMap<String, String>) {
    if !has_host(agent.kind) {
        return;
    }
    // not during a job: starting the port again would drop it
    if agent.label.lock().unwrap().is_some() {
        return;
    }
    let Some(host) = form_host(agent.kind, form) else {
        return;
    };
    {
        let mut s = agent.settings.lock().unwrap();
        // part 14: the read termination is saved with the resource name
        let termination = if agent.kind == Kind::Scpi {
            form.get("read_termination")
                .and_then(|v| termination_from_file(v))
        } else {
            s.read_termination.clone()
        };
        if !s.on || (s.host == host && s.read_termination == termination) {
            return;
        }
        s.host = host;
        s.read_termination = termination;
        s.save(&agent.dir);
    }
    agent.module_off();
    agent.module_on();
}

/// The port and baud rate of a Marlin's or a laser's Turn on: the chosen device again (`KEEP`,
/// its settings stay), or the port picked, remembered by its USB device.
pub(crate) fn choose_port(s: &mut Settings, form: &std::collections::HashMap<String, String>) {
    if form.get("port").is_none_or(|p| p == KEEP) {
        return;
    }
    s.serial_port = form
        .get("port")
        .filter(|p| p.as_str() != "AUTO")
        .cloned()
        .unwrap_or_default();
    // the USB device behind the name, to find it by after a restart
    s.usb = serial_ports::list()
        .into_iter()
        .find(|l| l.name == s.serial_port)
        .and_then(|l| l.usb)
        .map(|u| u.to_setting())
        .unwrap_or_default();
    s.baudrate = form
        .get("baudrate")
        .and_then(|b| b.parse().ok())
        .unwrap_or(0);
}

/// What a device's card shows that changes by itself (ours, the agent's page only): the page
/// renders it, and `/events` sends it again whenever it changes.
struct CardLive {
    state: &'static str,
    class: &'static str,
    hub: String,
    status: String,
    registered: String,
    /// the row's one line: what the device is doing, in words
    says: String,
    /// what the card is built of (on, registered, its code): when it
    /// changes, the page is loaded again rather than patched
    shape: String,
}

/// Part 6a on the device's card: one line each, the hub's release first.
fn fit_text(agent: &Agent) -> String {
    server_info::verdict(
        agent.kind.extensions(),
        agent.server.lock().unwrap().as_ref(),
    )
    .join("\n")
}

fn card_live(agent: &Agent) -> CardLive {
    let s = agent.settings();
    let code = agent.code.lock().unwrap().clone();
    let registered = if !s.token.is_empty() {
        "yes".to_owned()
    } else if let Some(code) = &code {
        format!("in progress: code {code}")
    } else {
        "no".to_owned()
    };
    let linked = !s.token.is_empty() && s.on;
    let link = *agent.hub.lock().unwrap();
    let (state, class) = if !s.on {
        ("Off", "idle")
    } else if !linked {
        ("Not registered", "warn")
    } else if link.since.is_some() {
        ("Connected", "wait")
    } else {
        ("Not connected", "warn")
    };
    let ago = |t: Instant| maker_connect_system::duration(t.elapsed().as_secs());
    let hub = match (link.since, link.last) {
        (Some(since), _) => format!("connected for {} · last contact now", ago(since)),
        (None, Some(last)) => format!("not connected · last contact {} ago", ago(last)),
        (None, None) => "not connected".to_owned(),
    };
    let status = agent.status.lock().unwrap().clone();
    let says = if !s.on {
        "Turned off on this agent".to_owned()
    } else if !linked {
        match &code {
            Some(code) => format!("Enter code {code} at the hub: Space → Add machine"),
            None => "Not registered at the hub".to_owned(),
        }
    } else if let Some(since) = link.since {
        format!("Connected to the hub for {}", ago(since))
    } else if !status.is_empty() {
        status.clone()
    } else {
        hub.clone()
    };
    CardLive {
        state,
        class,
        hub,
        status,
        registered,
        says,
        shape: format!(
            "{}:{}:{}:{}",
            agent.id(),
            s.on,
            s.token.is_empty(),
            code.unwrap_or_default()
        ),
    }
}

/// A device's picture by kind, the hub's Now tiles' glyphs (`now_page.rs` `GLYPH`), so a printer
/// looks the same here as at the hub.
fn glyph(kind: &str) -> String {
    let d = match kind {
        "fdm" => "M4 3h16v18H4zM4 17h16M9 3v6h6V3M12 9v3",
        "laser" => "M3 6h18M7 6v5h10V6M12 11v5M9 20l3-4 3 4",
        "label" => "M5 4h14v9H5zM8 13v7h8v-7M10 16h4",
        "camera" => "M3 7h4l2-3h6l2 3h4v12H3zM12 10a3 3 0 100 6 3 3 0 000-6",
        _ => "M4 5h16v14H4zM8 9h2v2H8zM14 9h2v2h-2zM8 13h2v2H8zM14 13h2v2h-2z",
    };
    format!(
        r#"<span class=glyph><svg viewBox="0 0 24 24" aria-hidden="true"><path d="{d}"/></svg></span>"#
    )
}

/// A device's kind as the hub groups its machines (`now_page.rs` `TYPES`).
fn group(kind: Kind) -> &'static str {
    match kind {
        Kind::Pnp | Kind::LabelWriter | Kind::Ql580n | Kind::Ql1060n | Kind::Tsp143 => "label",
        Kind::Marlin => "fdm",
        Kind::Laser => "laser",
        Kind::Cameras => "camera",
        Kind::Psu => "psu",
        Kind::MegaCell => "cells",
        Kind::Cutter => "cutter",
        Kind::Scale => "scale",
        Kind::Scpi => "instrument",
        Kind::Oepl => "radio",
        Kind::OpenOsc => "meter",
    }
}

/// #307: a Brother's printer identifier, brother_ql's `-p` (`cli.py:19`: "tcp://192.168.1.21:9100
/// for a networked printer or usb://0x04f9:0x2015/000M6Z401370 for a printer connected via USB"),
/// offering the USB printers `brother_ql discover` lists now (`pyusb.list_available_devices`).
/// The address field of a device that has one ([`has_host`]).
fn host_field(kind: Kind, s: &Settings) -> String {
    if kind.brother() {
        return brother_fields(s);
    }
    if kind == Kind::Scpi {
        return scpi_fields(s);
    }
    format!(
        r#"<label class=field style="flex:1 1 18rem;min-width:0;grid-template-columns:minmax(0,1fr)">IP address<input name=host required inputmode=decimal value="{}" placeholder="192.168.1.50"></label>"#,
        esc(&s.host)
    )
}

/// Part 14: the instrument's pyvisa resource name and the read termination pyvisa is given (its
/// default: none, with which a TCPIP SOCKET `query` waits out pyvisa's 2 s timeout).
fn scpi_fields(s: &Settings) -> String {
    let current = s
        .read_termination
        .as_deref()
        .map_or("", termination_to_file);
    let options: String = std::iter::once(("", "none (pyvisa's default)"))
        .chain(TERMINATIONS.iter().map(|(file, _)| (*file, *file)))
        .map(|(value, label)| {
            format!(
                r#"<option value="{}"{}>{}</option>"#,
                esc(value),
                if value == current { " selected" } else { "" },
                esc(label)
            )
        })
        .collect();
    format!(
        r#"<label class=field style="flex:1 1 18rem;min-width:0;grid-template-columns:minmax(0,1fr)">VISA resource<input name=host required value="{}" placeholder="TCPIP::192.168.1.20::5025::SOCKET or ASRL/dev/ttyUSB0::INSTR"></label><label class=field>Read termination<select name=read_termination>{options}</select></label>"#,
        esc(&s.host)
    )
}

fn brother_fields(s: &Settings) -> String {
    use maker_connect_engine::ports::brother_ql::backends::pyusb::list_available_devices;
    use maker_connect_engine::ports::labelle::{nusb_backend::NusbBackend, pyusb::Backend};
    let found: Vec<String> = NusbBackend::new()
        .ok()
        .map(|b| std::rc::Rc::new(b) as std::rc::Rc<dyn Backend>)
        .and_then(|b| list_available_devices(&b).ok())
        .map(|l| l.into_iter().map(|(id, _)| id).collect())
        .unwrap_or_default();
    format!(
        r#"<label class=field style="flex:1 1 18rem;min-width:0;grid-template-columns:minmax(0,1fr)">Printer address<input name=host required list=brother-found value="{}" placeholder="tcp://192.168.1.21 or usb://0x04f9:0x2015"></label><datalist id=brother-found>{}</datalist>"#,
        esc(&s.host),
        found
            .iter()
            .map(|id| format!(r#"<option value="{}">"#, esc(id)))
            .collect::<String>()
    )
}

/// One device's row (mockup `docs/design/ui/mockups/challenge.html`, "The agent"): its state's
/// colour at the left, its picture as at the hub, its state in words and one line of what it is
/// doing, Turn on / Turn off; the rest (the link, the serial port, Reset registration) under Details.
pub(crate) fn device_card(agent: &Agent) -> String {
    let s = agent.settings();
    let on = s.on;
    let live = card_live(agent);
    let what = match agent.kind {
        Kind::Pnp => "Tape printer · USB",
        // One kind for every model (#220): what is tested per model is on the hub's Hardware page.
        Kind::LabelWriter => "Label printer · USB",
        Kind::Marlin => "3D printer · USB",
        Kind::Laser => "Laser · USB",
        Kind::Cutter => "Cutting plotter · USB · Not tried on a cutter yet",
        Kind::Cameras => "Cameras · USB",
        Kind::Psu => "Bench power supply · USB",
        Kind::MegaCell => "Cell tester · LAN",
        Kind::Scale => "Scale · USB",
        Kind::Ql580n | Kind::Ql1060n if s.host.starts_with("tcp://") => {
            "Label printer · LAN · Tested: QL-580N (endless), QL-1060N (die-cut)"
        }
        Kind::Ql580n | Kind::Ql1060n => "Label printer · USB · Not tried on a printer yet",
        Kind::Tsp143 => "Receipt printer · LAN · Not tried on a printer yet",
        Kind::Scpi => "Test instrument · SCPI · Not tried on an instrument yet",
        Kind::Oepl => "E-paper radio · USB · ESP32-C6",
        Kind::OpenOsc => "Scope · multimeter · generator · USB · Not tried on a meter yet",
    };
    // a Marlin or a laser: its port chosen while off, in the Turn on form; shown while on (#191)
    let (fields, port_row) = match (agent.kind.serial(), on) {
        (true, false) => (port_fields(agent, &s), String::new()),
        (true, true) => (String::new(), port_row(agent, &s)),
        _ if has_host(agent.kind) && !on => (host_field(agent.kind, &s), String::new()),
        // ours (owner 2026-12-06): the address changed while on, its port started again with it
        _ if has_host(agent.kind) => (
            String::new(),
            format!(
                r#"<dt>{}</dt><dd><form method=post action=/host class=row><input type=hidden name=device value="{}">{}<span class=fw><button class="btn small">Save</button></span></form></dd>"#,
                if agent.kind.brother() {
                    "Address"
                } else if agent.kind == Kind::Scpi {
                    "VISA resource"
                } else {
                    "IP address"
                },
                agent.id(),
                host_field(agent.kind, &s)
            ),
        ),
        _ => (String::new(), String::new()),
    };
    format!(
        r#"<div class="dev {class}"><div class=dev-main>{glyph}<span class=who><b>{title}</b><small>{what}</small></span>
<span class=now><span class=state data-live="{device}.state" data-row>{state}</span><small data-live="{device}.says">{says}</small></span>
<span class=fw><button class="btn{toggle_class}" form="module-{device}">{button}</button></span></div>
<details{open}><summary>{details}</summary><form method=post action=/module id="module-{device}"{form_class}><input type=hidden name=device value="{device}"><input type=hidden name=on value="{toggle}">{fields}</form>
<dl class=kv><dt>Hub</dt><dd data-live="{device}.hub">{hub}</dd><dt>Printer</dt><dd data-live="{device}.status">{status}</dd>{port_row}<dt>Registered</dt><dd data-live="{device}.registered">{registered}</dd><dt>Fits the hub</dt><dd data-live="{device}.fit" style="white-space:pre-line">{fit}</dd></dl>
<div class="row btns"><form method=post action=/reset onsubmit="return confirm('Reset the registration of the {title}? It forgets its token: it is no longer known at the hub until it is added again with a new code.')"><input type=hidden name=device value="{device}"><span class=fw><button class="btn ghost small">Reset registration…</button></span></form>
<form method=post action=/remove onsubmit="return confirm('Remove the {title} from this agent? Its folder and settings are deleted here; the hub keeps the machine until it is removed there.')"><input type=hidden name=device value="{device}"><span class=fw><button class="btn ghost small">Remove device…</button></span></form></div></details></div>"#,
        class = live.class,
        glyph = glyph(group(agent.kind)),
        title = esc(&agent.title()),
        device = esc(&agent.id()),
        state = live.state,
        says = esc(&live.says),
        hub = live.hub,
        fit = esc(&fit_text(agent)),
        // the port is chosen before Turn on: open then
        open = if fields.is_empty() { "" } else { " open" },
        details = if fields.is_empty() {
            "Details"
        } else if matches!(agent.kind, Kind::MegaCell | Kind::Tsp143) {
            "IP address and details"
        } else if agent.kind == Kind::Scpi {
            "VISA resource and details"
        } else if agent.kind.brother() {
            "Printer address and details"
        } else {
            "Serial port and details"
        },
        // Turn on / Turn off, the same on every device (#191)
        form_class = if fields.is_empty() { "" } else { " class=row" },
        toggle = if on { "0" } else { "1" },
        toggle_class = if on { "" } else { " primary" },
        button = if on { "Turn off" } else { "Turn on" },
        status = esc(&live.status),
        registered = esc(&live.registered),
    )
}

/// The port a Marlin or a laser was turned on with, while it is on (ours: the port chosen and,
/// for a Marlin, the baud rate, AUTO when none).
pub(crate) fn port_row(agent: &Agent, s: &Settings) -> String {
    let port = if s.serial_port.is_empty() {
        "AUTO".to_owned()
    } else {
        s.serial_port.clone()
    };
    let text = if matches!(agent.kind, Kind::Laser | Kind::Oepl) {
        port
    } else if s.baudrate == 0 {
        format!("{port} · AUTO")
    } else {
        format!("{port} · {}", s.baudrate)
    };
    format!("<dt>Serial port</dt><dd>{}</dd>", esc(&text))
}

/// A Marlin's port and baud rate as OctoPrint's Connection panel has them
/// (`sidebar/connection.jinja2`): the serial port (AUTO first, then the ports with their USB
/// device, `serial_ports`) and the baud rate (AUTO, then `baudrateList`), chosen while it is off;
/// Turn on stands in for Connect (#191). The fields of the Turn on form.
fn port_fields(agent: &Agent, s: &Settings) -> String {
    use maker_connect_engine::ports::octoprint::comm::baudrate_list;
    let option = |value: &str, text: &str, chosen: bool| {
        format!(
            "<option value=\"{}\"{}>{}</option>",
            esc(value),
            if chosen { " selected" } else { "" },
            esc(text)
        )
    };
    let listed = serial_ports::list();
    // the chosen one: its USB device under the name it has now, else its name
    // the chosen one: its USB device under the name it has now, else a port by its name;
    // never another device that has its old name now
    let chosen = match serial_ports::UsbId::from_setting(&s.usb) {
        Some(u) => serial_ports::find(&listed, &u).map(|l| l.name.clone()),
        None => Some(s.serial_port.clone()).filter(|p| listed.iter().any(|l| l.name == *p)),
    };
    // A laser as LaserFoundry's connection panel (`ui-egui/src/panels.rs:616-646`): the serial
    // ports, no AUTO and no baud rate (it opens at `DEFAULT_BAUD`, `apps/laserfoundry/src/host.rs`).
    // An OpenEPaperLink radio the same (part 15): its port is required, its baud rate fixed
    // (115200, `serialap.cpp:320`).
    let laser = matches!(agent.kind, Kind::Laser | Kind::Oepl);
    let mut ports = if laser {
        Vec::new()
    } else {
        vec![option("AUTO", "AUTO", s.serial_port.is_empty())]
    };
    if !s.serial_port.is_empty() && chosen.is_none() {
        // Connect with it: the same device again, once it is back
        ports.push(option(
            KEEP,
            &format!("{} (not there)", s.serial_port),
            true,
        ));
    }
    let chosen = chosen.unwrap_or_default();
    ports.extend(
        listed
            .iter()
            .map(|l| option(&l.name, &l.label, l.name == chosen)),
    );
    let mut rates = vec![option("0", "AUTO", s.baudrate == 0)];
    rates.extend(
        baudrate_list(None)
            .iter()
            .map(|b| option(&b.to_string(), &b.to_string(), *b == i64::from(s.baudrate))),
    );
    format!(
        r#"<label class=field style="flex:1 1 18rem;min-width:0;grid-template-columns:minmax(0,1fr)">Serial port<select name=port>{ports}</select></label>
{rates}"#,
        ports = ports.concat(),
        rates = if laser {
            String::new()
        } else {
            format!(
                r#"<label class=field style="flex:0 1 9rem">Baud rate<select name=baudrate>{}</select></label>
"#,
                rates.concat()
            )
        },
    )
}

/// The link to the hub over all devices: how many of those that are on and registered it
/// takes telemetry from now, of how many.
fn hub_link(devices: &[Arc<Agent>]) -> (usize, usize) {
    let linked: Vec<_> = devices
        .iter()
        .filter(|d| {
            let s = d.settings();
            s.on && !s.token.is_empty()
        })
        .collect();
    let connected = linked
        .iter()
        .filter(|d| d.hub.lock().unwrap().since.is_some())
        .count();
    (connected, linked.len())
}

/// The page's lead (mockup `challenge.html`, "The agent"): one sentence on how the devices reach
/// the hub, and one line on what is wrong, by name.
fn lead(devices: &[Arc<Agent>]) -> (String, String) {
    let waiting = devices
        .iter()
        .filter(|d| {
            let s = d.settings();
            s.on && s.token.is_empty() && d.code.lock().unwrap().is_some()
        })
        .count();
    let (c, n) = hub_link(devices);
    let head = match (waiting, c, n) {
        (1, ..) => "One device is waiting for its code".to_owned(),
        (w, ..) if w > 1 => format!("{w} devices are waiting for their code"),
        (_, _, 0) => "No device is linked to the hub".to_owned(),
        (_, 1, 1) => "The device reaches the hub".to_owned(),
        (_, c, n) if c == n => format!("All {n} devices reach the hub"),
        (_, c, n) => format!("{c} of {n} devices reach the hub"),
    };
    let trouble: Vec<String> = devices
        .iter()
        .filter(|d| {
            let s = d.settings();
            s.on && !s.token.is_empty() && d.hub.lock().unwrap().since.is_none()
        })
        .map(|d| format!("{}: {}", d.title(), card_live(d).says))
        .collect();
    let line = if !trouble.is_empty() {
        trouble.join(" · ")
    } else if waiting > 0 {
        "Enter the code at the hub: Space → Add machine.".to_owned()
    } else if n == 0 {
        "Turn a device on below, then add it at the hub with its code.".to_owned()
    } else {
        "Everything that is on is connected.".to_owned()
    };
    (head, line)
}

/// The hub's address for a person's browser: the hub itself, never the WireGuard tunnel's local
/// port (that one is this agent's own).
fn hub_page(s: &Settings) -> Option<String> {
    if s.hostname.is_empty() {
        return None;
    }
    let protocol = if s.tls { "https" } else { "http" };
    Some(if s.port != 0 {
        format!("{protocol}://{}:{}", s.hostname, s.port)
    } else {
        format!("{protocol}://{}", s.hostname)
    })
}

/// A large code per device waiting for one, with the way to the hub.
fn pairs(devices: &[Arc<Agent>]) -> String {
    devices
        .iter()
        .filter_map(|d| {
            let s = d.settings();
            let code = d.code.lock().unwrap().clone()?;
            (s.on && s.token.is_empty()).then(|| {
                let open = hub_page(&s).map_or(String::new(), |url| {
                    format!(r#"<span class=fw><a class="btn primary" href="{}" target=_blank rel=noopener>Open the hub</a></span>"#, esc(&url))
                });
                format!(
                    r#"<div class=pair><div><span class=label>{} · code for the hub</span><p class=code>{}</p></div>{open}</div>"#,
                    esc(&d.title()),
                    esc(&code)
                )
            })
        })
        .collect()
}

/// The Hub card's pill.
fn hub_state(devices: &[Arc<Agent>]) -> (&'static str, &'static str) {
    match hub_link(devices) {
        (_, 0) => ("No device linked", "idle"),
        (c, n) if c == n => ("Connected", "wait"),
        (0, _) => ("Not connected", "bad"),
        _ => ("Partly connected", "warn"),
    }
}

/// The Hub card's Devices row.
fn hub_devices(devices: &[Arc<Agent>]) -> String {
    let (connected, linked) = hub_link(devices);
    format!("{connected} of {linked} connected")
}

/// The banner above the agent's head: its kind (part of the page's shape) and its HTML.
fn banner(devices: &[Arc<Agent>]) -> (&'static str, String) {
    let (connected, linked) = hub_link(devices);
    match hub_settings().server() {
        None => ("address", r#"<div class="banner warn"><span><b>No hub address.</b> Set it under Hub, on <a href=/settings>Settings</a>.</span></div>"#.to_owned()),
        Some(server) if linked > 0 && connected == 0 => ("unreachable", format!(
            r#"<div class="banner bad"><span><b>The hub cannot be reached</b> at {}. The devices keep their state; a label already sent finishes. The agent tries again by itself.</span></div>"#,
            esc(&server)
        )),
        Some(_) => ("", String::new()),
    }
}

/// What the page is built of (each card's shape, the banner): when `/events` sends another, the
/// page is loaded again rather than patched.
fn shape(devices: &[Arc<Agent>]) -> String {
    let mut parts: Vec<String> = devices.iter().map(|d| card_live(d).shape).collect();
    parts.push(banner(devices).0.to_owned());
    if let Some(deck) = DECK.get() {
        parts.push(format!("deck:{}", deck.on()));
    }
    if let Some(wg) = WG.get() {
        parts.push(format!(
            "wg:{}:{}",
            wg.settings().on,
            wireguard::local_hub().is_some()
        ));
    }
    parts.join("|")
}

/// What `/events` sends: the page's shape and the text (and a pill's class) of each
/// `data-live` element.
pub(crate) fn live(devices: &[Arc<Agent>]) -> String {
    let mut live = serde_json::Map::new();
    for d in devices {
        let c = card_live(d);
        let f = d.id();
        live.insert(
            format!("{f}.state"),
            serde_json::json!({"text": c.state, "class": c.class}),
        );
        live.insert(format!("{f}.hub"), c.hub.into());
        live.insert(format!("{f}.status"), c.status.into());
        live.insert(format!("{f}.registered"), c.registered.into());
        live.insert(format!("{f}.says"), c.says.into());
        live.insert(format!("{f}.fit"), fit_text(d).into());
    }
    let (head, line) = lead(devices);
    live.insert("agent.lead".into(), head.into());
    live.insert("agent.says".into(), line.into());
    let (text, class) = hub_state(devices);
    live.insert(
        "hub.state".into(),
        serde_json::json!({"text": text, "class": class}),
    );
    live.insert("hub.devices".into(), hub_devices(devices).into());
    if let Some(wg) = WG.get() {
        let (text, class) = wg_state(wg);
        live.insert(
            "wg.state".into(),
            serde_json::json!({"text": text, "class": class}),
        );
        live.insert("wg.status".into(), wg.status().into());
        live.insert("wg.numbers".into(), wg_numbers(wg).into());
    }
    if let Some(deck) = DECK.get() {
        let (text, class) = deck_state(deck);
        live.insert(
            "deck.state".into(),
            serde_json::json!({"text": text, "class": class}),
        );
        live.insert("deck.status".into(), deck.status().into());
    }
    serde_json::json!({"shape": shape(devices), "live": live}).to_string()
}

/// The agent's own styles on top of the hub's stylesheet (mockup `challenge.html`, "The agent"):
/// the dark top bar, the lead, the code, and a row per device that looks like the hub's Now tiles
/// (the state's colour, the kind's picture, the state in words).
const AGENT_CSS: &str = r#"
.brand .mark svg{width:100%;height:100%;display:block}
.side .count{margin-left:auto;color:var(--rail-muted);font-weight:600}.side a[aria-current=page] .count{color:var(--on-accent)}
.lead{margin:var(--s-2) 0 var(--s-4)}.lead-head{display:flex;flex-wrap:wrap;align-items:center;gap:var(--s-2) var(--s-3)}
.lead h1{margin:0}.lead p{margin:var(--s-1) 0 0;color:var(--muted);font-size:var(--fs-3)}
.pair{display:grid;grid-template-columns:minmax(0,1fr) auto;gap:var(--s-4);align-items:center;padding:var(--s-4) var(--s-5);margin-bottom:var(--s-4);background:linear-gradient(0deg,var(--tint-sel),var(--tint-sel)),var(--surface);--cut:var(--cut-l);clip-path:polygon(0 0,calc(100% - var(--cut)) 0,100% var(--cut),100% 100%,0 100%)}
.pair .label{font-size:var(--fs-1);font-weight:700;letter-spacing:.06em;text-transform:uppercase;color:var(--muted)}
.code{font:800 40px/1 var(--mono);letter-spacing:.14em;color:var(--accent-text);margin:var(--s-2) 0 0}
.kindhead{display:flex;align-items:baseline;gap:10px;margin:var(--s-5) 0 var(--s-2)}.kindhead h2{margin:0;font-size:var(--fs-3)}
.rows{background:var(--surface);--cut:var(--cut-l);clip-path:polygon(0 0,calc(100% - var(--cut)) 0,100% var(--cut),100% 100%,0 100%)}
.dev{--c:var(--line-strong);--ct:var(--ink);border-top:1px solid var(--line);box-shadow:inset 5px 0 0 var(--c)}
.dev:first-child{border-top:0}
.dev.wait{--c:var(--accent);--ct:var(--accent-text)}.dev.warn{--c:var(--st-warn);--ct:var(--st-warn)}.dev.bad{--c:var(--st-bad);--ct:var(--st-bad)}.dev.idle{--ct:var(--muted)}
.dev-main{display:grid;grid-template-columns:40px minmax(0,1.1fr) minmax(0,1.4fr) auto;gap:var(--s-4);align-items:center;padding:14px 20px 14px 22px}
.glyph{width:40px;height:40px;background:var(--surface-2);display:grid;place-items:center;color:var(--muted)}
.glyph svg{width:24px;height:24px;fill:none;stroke:currentColor;stroke-width:1.8}
.dev .who,.dev .now{min-width:0}.dev .who b{display:block;font-size:var(--fs-3)}.dev small{display:block;color:var(--muted);font-size:var(--fs-1);overflow-wrap:anywhere}
.dev .state{display:block;font-weight:800;font-size:18px;color:var(--ct)}
.dev.idle .who b{color:var(--muted)}
.dev details{padding:0 20px 12px 84px}.dev details[open]{padding-bottom:var(--s-4)}
.dev summary{cursor:pointer;color:var(--accent-text);font-size:var(--fs-2);font-weight:600}
.dev details form{margin:var(--s-2) 0}.dev details .kv{margin:var(--s-2) 0 var(--s-3)}
.dev form.row{display:flex;flex-wrap:wrap;gap:var(--s-3)}
.solo-stack{display:grid;gap:var(--s-4)}.card .row.btns{margin-top:var(--s-3)}.card form{margin:0}.row.btns>form{flex:0 0 auto}
@media (max-width:640px){.dev-main{grid-template-columns:40px minmax(0,1fr) auto;padding:12px 14px 12px 18px;gap:var(--s-3)}.dev .who small{display:none}.dev .now{grid-column:2/-1;grid-row:2}.dev details{padding-left:18px}.pair{grid-template-columns:1fr}.code{font-size:32px}}
"#;

/// The page's live part (ours): `/events` patches the `data-live` elements; another shape
/// loads the page again (a choice being made in a form is kept while only text changes).
pub(crate) const LIVE_JS: &str = r#"(()=>{const shape=document.body.dataset.shape;const es=new EventSource("/events");es.onmessage=m=>{const d=JSON.parse(m.data);if(d.shape!==shape){es.close();location.reload();return}for(const[k,v]of Object.entries(d.live)){const el=document.querySelector('[data-live="'+k+'"]');if(!el)continue;if(typeof v==="string"){el.textContent=v}else if(el.hasAttribute("data-row")){el.textContent=v.text;el.closest(".dev").className="dev "+v.class}else{el.textContent=v.text;el.className="st "+v.class}}}})();"#;

/// The agent's page around `main` (mockup `docs/design/ui/mockups/agent.html`): the header, the
/// agent's head with its link to the hub, a banner when the hub cannot be reached, the tabs
/// (Devices, Cameras when the agent has the cameras device, Settings, About); the hub's stylesheet and
/// components only.
fn layout(devices: &[Arc<Agent>], tab: &str, main: &str) -> String {
    let mut tabs = vec![
        // the devices turned on (owner, 2026-11-23: only the Marlin hangs on it, not 4)
        (
            "/",
            "Devices",
            Some(
                devices
                    .iter()
                    .filter(|d| d.kind != Kind::Cameras && d.settings().on)
                    .count(),
            ),
        ),
        ("/settings", "Settings", None),
        ("/about", "About", None),
    ];
    // the cameras in a tab of their own (owner, 2026-11-23: "cameras horen in de agent in een eigen tab")
    if devices.iter().any(|d| d.kind == Kind::Cameras) {
        tabs.insert(1, ("/cameras", "Cameras", None));
    }
    // The hub's shell (owner, 2026-11-27: the agent "wijkt nog af in design"): the pages in the dark
    // sidebar with an icon each, and in the dark bottom bar on a phone.
    let icon = |name: &str| match name {
        "Devices" => "M4 4h16v16H4zM4 15h16M9 9h6",
        "Cameras" => "M3 7h13v10H3zM16 10l5-3v10l-5-3",
        "Settings" => {
            "M12 9a3 3 0 100 6 3 3 0 000-6zM12 2v3M12 19v3M2 12h3M19 12h3M4.9 4.9l2.1 2.1M17 17l2.1 2.1M4.9 19.1L7 17M17 7l2.1-2.1"
        }
        _ => "M12 3a9 9 0 100 18 9 9 0 000-18zM12 11v6M12 7v1",
    };
    let link = |(href, name, count): &(&str, &str, Option<usize>), with_count: bool| {
        let current = if *name == tab {
            r#" aria-current="page""#
        } else {
            ""
        };
        let count = match count {
            Some(n) if with_count => format!(r#"<small class=count>{n}</small>"#),
            _ => String::new(),
        };
        format!(
            r#"<a href="{href}"{current}><svg class="nav-ic" viewBox="0 0 24 24" aria-hidden="true"><path d="{}"/></svg>{name}{count}</a>"#,
            icon(name)
        )
    };
    let side: String = tabs.iter().map(|t| link(t, true)).collect();
    let bottom: String = tabs.iter().map(|t| link(t, false)).collect();
    let (head, line) = lead(devices);
    let banner = banner(devices).1;
    let host = maker_connect_system::computer().host.unwrap_or_default();
    format!(
        r##"<!doctype html><html lang=en><head><meta charset=utf-8><meta name=viewport content="width=device-width,initial-scale=1">
{THEME_FIRST}<title>Maker Connect agent</title><link rel=icon href="data:image/svg+xml,{icon}"><style>{CSS}
{AGENT_CSS}</style></head><body data-shape="{shape}">
<a class=skip href="#main">Skip to content</a>
<header class="top shell"><span class=brand><span class=mark aria-hidden=true>{MARK}</span><span class=where><b>Maker Connect</b><small>agent · {where_}</small></span></span><span class=spacer></span><span class=fw><button type=button class=theme data-theme-btn aria-label="Theme: Auto">Auto</button></span></header>
<aside class=side aria-label=Navigation><nav aria-label=Pages>{side}</nav></aside>
<nav class=bottom aria-label="Pages (phone)">{bottom}</nav>
<main id=main tabindex=-1>
{banner}<div class=lead><div class=lead-head><h1 data-live="agent.lead">{head}</h1>{vpn}</div><p data-live="agent.says">{line}</p></div>
{pairs}
{main}
</main><script>{THEME_SWITCH}</script><script>{LIVE_JS}</script></body></html>"##,
        shape = esc(&shape(devices)),
        // through WireGuard (#194): a VPN mark beside the agent's state (owner, 2026-11-23)
        vpn = if wireguard::local_hub().is_some() {
            format!(
                r#"<span class="st val" title="The hub is reached through this agent's WireGuard tunnel">{VPN_ICON}WireGuard</span>"#
            )
        } else {
            String::new()
        },
        icon = MARK.replace('#', "%23").replace('"', "'").replace('\n', ""),
        where_ = if host.is_empty() {
            esc(VERSION)
        } else {
            format!("{} · {}", esc(&host), esc(VERSION))
        },
        head = esc(&head),
        line = esc(&line),
        pairs = pairs(devices),
    )
}

/// A shield with a keyhole: the VPN mark (ours, drawn for the agent's page; `currentColor`).
const VPN_ICON: &str = r#"<svg class=ico viewBox="0 0 16 16" aria-hidden="true"><path fill="currentColor" d="M8 1 2 3.2v4.1c0 3.5 2.5 6.6 6 7.7 3.5-1.1 6-4.2 6-7.7V3.2L8 1zm0 4.2a1.6 1.6 0 0 1 .8 3v2.4H7.2V8.2A1.6 1.6 0 0 1 8 5.2z"/></svg>"#;

/// The hub's address as the agent's page has it (`host:port`): the tunnel's far end (#194).
pub(crate) fn hub_target() -> String {
    let s = hub_settings();
    format!("{}:{}", s.hostname, if s.port == 0 { 80 } else { s.port })
}

/// `/wireguard`: `action=save` keeps the fields (while off); `on=1` / `on=0` turns it on or off.
/// Either way every device's socket is closed, so it dials again through the tunnel or not.
fn set_wireguard(
    wg: &wireguard::Wg,
    devices: &[Arc<Agent>],
    form: &std::collections::HashMap<String, String>,
) {
    let mut s = wg.settings();
    if form.get("action").is_some_and(|a| a == "save") {
        let f = |k: &str| form.get(k).map(|v| v.trim().to_owned()).unwrap_or_default();
        s.endpoint = f("endpoint");
        s.peer_public_key = f("public_key");
        s.address = f("address");
        s.preshared_key = f("preshared_key");
        s.keepalive = f("keepalive");
        wg.save(s);
        return;
    }
    let on = form.get("on").is_some_and(|v| v == "1");
    s.on = on;
    wg.save(s);
    if on {
        wg.start(&hub_target());
    } else {
        wg.stop();
    }
    for d in devices {
        if let Some(ws) = d.ws.lock().unwrap().clone() {
            ws.disconnect();
        }
    }
}

/// The WireGuard card's pill (ours, the agent's page only).
fn wg_state(wg: &wireguard::Wg) -> (&'static str, &'static str) {
    let on = wg.settings().on;
    let running = wireguard::local_hub().is_some();
    let handshake = wg.numbers().and_then(|n| n.since_handshake);
    match (on, running, handshake) {
        (false, _, _) => ("Off", "idle"),
        (true, true, Some(_)) => ("Connected", "wait"),
        (true, true, None) => ("No handshake yet", "warn"),
        (true, false, _) => ("Not running", "bad"),
    }
}

/// The tunnel's numbers for the card: boringtun's `Tunn::stats`.
fn wg_numbers(wg: &wireguard::Wg) -> String {
    match wg.numbers() {
        None => "—".into(),
        Some(n) => format!(
            "last handshake {} · {} sent · {} received",
            n.since_handshake
                .map_or("none yet".to_owned(), |d| format!("{} s ago", d.as_secs())),
            wg_bytes(n.sent),
            wg_bytes(n.received)
        ),
    }
}

fn wg_bytes(n: usize) -> String {
    if n >= 1_000_000 {
        format!("{:.1} MB", n as f64 / 1e6)
    } else if n >= 1000 {
        format!("{:.1} kB", n as f64 / 1e3)
    } else {
        format!("{n} B")
    }
}

/// The WireGuard card (#194): Turn on / Turn off as every card; the fields while off; this agent's
/// public key to put in the server as a peer.
fn wg_card(wg: &wireguard::Wg) -> String {
    let s = wg.settings();
    let on = s.on;
    let (state, class) = wg_state(wg);
    let field = |name: &str, label: &str, value: &str, hint: &str| {
        format!(
            r#"<label class=field>{label}<input name={name} value="{v}" placeholder="{hint}"{ro} autocomplete=off></label>"#,
            v = esc(value),
            ro = if on { " readonly" } else { "" },
        )
    };
    let save = if on {
        String::new()
    } else {
        r#"<div class="row btns"><span class=fw><button class=btn>Save</button></span></div>"#
            .to_owned()
    };
    format!(
        r#"<div class="card{off}"><div class=head><h2>WireGuard</h2><span class="st {class}" data-live="wg.state">{state}</span></div>
<p class=muted>Reach the hub through a WireGuard tunnel of the agent's own, with no VPN app (#194). The hub's address on this page is then its address on the far side.</p>
<dl class=kv><dt>Tunnel</dt><dd data-live="wg.status">{status}</dd><dt>Numbers</dt><dd data-live="wg.numbers">{numbers}</dd>
<dt>This agent's public key</dt><dd><code id=wg-pub>{public}</code> <button type=button class="btn small" onclick="navigator.clipboard&amp;&amp;navigator.clipboard.writeText(document.getElementById('wg-pub').textContent);this.textContent='Copied'">Copy</button></dd></dl>
<form method=post action=/wireguard><input type=hidden name=action value=save>
<div class=row>{endpoint}{public_key}</div><div class=row>{address}{keepalive}</div><div class=row>{preshared}</div>{save}</form>
<div class="row btns"><form method=post action=/wireguard><input type=hidden name=on value="{toggle}"><span class=fw><button class="btn{toggle_class}">{button}</button></span></form></div></div>"#,
        off = if on { "" } else { " is-off" },
        status = esc(&wg.status()),
        numbers = esc(&wg_numbers(wg)),
        public = esc(&s.public_key()),
        endpoint = field(
            "endpoint",
            "Endpoint (the server)",
            &s.endpoint,
            "home.example.net:13231"
        ),
        public_key = field(
            "public_key",
            "The server's public key",
            &s.peer_public_key,
            "base64"
        ),
        address = field(
            "address",
            "This agent's tunnel address",
            &s.address,
            "10.10.10.2"
        ),
        keepalive = field(
            "keepalive",
            "Keepalive, seconds (optional)",
            &s.keepalive,
            "none"
        ),
        preshared = field(
            "preshared_key",
            "Pre-shared key (optional)",
            &s.preshared_key,
            "base64"
        ),
        toggle = if on { "0" } else { "1" },
        toggle_class = if on { "" } else { " primary" },
        button = if on { "Turn off" } else { "Turn on" },
    )
}

/// What the Stream Deck shows: each device as its card on this page has it, the hub's link.
pub(crate) fn deck_snapshot(devices: &[Arc<Agent>]) -> deck::Snapshot {
    let (hub_text, hub_class) = hub_state(devices);
    deck::Snapshot {
        host: maker_connect_system::computer().host.unwrap_or_default(),
        devices: devices
            .iter()
            .map(|d| {
                let c = card_live(d);
                deck::DeviceSnap {
                    short: format!(
                        "{}{}",
                        match d.kind {
                            Kind::Pnp => "PnP",
                            Kind::LabelWriter => "LW",
                            Kind::Marlin => "Marlin",
                            Kind::Laser => "Laser",
                            Kind::Cameras => "Cams",
                            Kind::Psu => "PSU",
                            Kind::MegaCell => "Cells",
                            Kind::Cutter => "Cutter",
                            Kind::Scale => "Scale",
                            Kind::Ql580n => "QL580",
                            Kind::Ql1060n => "QL1060",
                            Kind::Tsp143 => "TSP143",
                            Kind::Scpi => "SCPI",
                            Kind::Oepl => "OEPL",
                            Kind::OpenOsc => "ZOYI",
                        },
                        d.kind
                            .number(&d.id())
                            .filter(|n| *n > 1)
                            .map_or(String::new(), |n| format!(" {n}"))
                    ),
                    title: d.title(),
                    state: c.state,
                    class: c.class,
                    status: c.status,
                    hub: c.hub,
                    registered: c.registered,
                }
            })
            .collect(),
        hub: (hub_text.to_owned(), hub_class, hub_devices(devices)),
    }
}

/// The Stream Deck's pill (ours, the agent's page only).
fn deck_state(deck: &deck::Deck) -> (&'static str, &'static str) {
    match (deck.on(), deck.connected()) {
        (false, _) => ("Off", "idle"),
        (true, true) => ("Connected", "wait"),
        (true, false) => ("Not connected", "warn"),
    }
}

/// The Stream Deck's row: local to the agent, not at the hub (no registration, no code: part 10
/// of the SDK extension is still to be written); Turn on / Turn off as every device (#191).
fn deck_card(deck: &deck::Deck) -> String {
    let on = deck.on();
    let (state, class) = deck_state(deck);
    format!(
        r#"<div class="dev {class}"><div class=dev-main>{glyph}<span class=who><b>Stream Deck</b><small>Keys and overview · USB · not at the hub yet (idea, work in progress)</small></span>
<span class=now><span class=state data-live="deck.state" data-row>{state}</span><small data-live="deck.status">{status}</small></span>
<form method=post action=/deck><input type=hidden name=on value="{toggle}"><span class=fw><button class="btn{toggle_class}">{button}</button></span></form></div></div>"#,
        glyph = glyph("deck"),
        status = esc(&deck.status()),
        toggle = if on { "0" } else { "1" },
        toggle_class = if on { "" } else { " primary" },
        button = if on { "Turn off" } else { "Turn on" },
    )
}

/// The Devices tab (mockup `challenge.html`, "The agent"): a row per device, grouped by kind as the
/// hub's Now groups its machines (owner, 2026-11-26: rows, the details folded away).
pub(crate) fn page(devices: &[Arc<Agent>], refused: Option<&str>) -> String {
    let mut main = String::new();
    if let Some(why) = refused {
        main.push_str(&format!(
            r#"<div class="banner warn"><span><b>Not added.</b> {}</span></div>"#,
            esc(why)
        ));
    }
    for (key, name) in [
        ("label", "Label printers"),
        ("fdm", "3D printers"),
        ("laser", "Lasers"),
        ("psu", "Bench power supplies"),
        ("cells", "Cell testers"),
        ("cutter", "Cutting plotters"),
        ("scale", "Scales"),
        ("instrument", "Test instruments"),
        ("radio", "E-paper radios"),
    ] {
        let rows: Vec<String> = devices
            .iter()
            .filter(|d| d.kind != Kind::Cameras && group(d.kind) == key)
            .map(|d| device_card(d))
            .collect();
        if !rows.is_empty() {
            main.push_str(&format!(
                "<div class=kindhead><h2>{name}</h2><span class=muted>{}</span></div><div class=rows>{}</div>\n",
                rows.len(),
                rows.concat()
            ));
        }
    }
    main.push_str(&add_device(devices));
    if let Some(deck) = DECK.get() {
        main.push_str(&format!(
            "<div class=kindhead><h2>On this agent</h2></div><div class=rows>{}</div>\n",
            deck_card(deck)
        ));
    }
    layout(devices, "Devices", &main)
}

/// Add device (#219, owner 2026-12-06: "je kiest ... het devicetype wat je toe wil voegen uit een
/// lijst"): the types by brand, those of which the agent runs one only and has one left out, with
/// why. Each added one is its own instance, off until turned on.
fn add_device(devices: &[Arc<Agent>]) -> String {
    let full = |k: Kind| k.one_only().is_some() && devices.iter().any(|d| d.kind == k);
    let options: String = Kind::ALL
        .into_iter()
        .filter(|k| !full(*k) && *k != Kind::LabelWriter)
        .map(|k| {
            format!(
                r#"<option value="{}">{}</option>"#,
                k.printer_type(),
                esc(k.title())
            )
        })
        .collect();
    let notes: String = Kind::ALL
        .into_iter()
        .filter_map(|k| Some((k, k.one_only()?)))
        .map(|(k, why)| format!("<dt>{}</dt><dd>{}</dd>", esc(k.title()), esc(why)))
        .collect();
    // #220: a LabelWriter is picked from those attached, never by model (owner)
    let added = |uri: &str| devices.iter().any(|d| d.settings().device_uri == uri);
    let labelwriters: String = labelwriters_attached()
        .iter()
        .filter(|f| !added(&f.uri))
        .map(|f| {
            let (name, off) = match Model::by_device_id(&f.device_id) {
                Some(m) => (m.model_name.to_owned(), ""),
                None => (format!("DYMO {} (not supported)", f.mdl), " disabled"),
            };
            let name = match uri_serial(&f.uri) {
                Some(sn) => format!("{name} · {sn}"),
                None => name,
            };
            format!(
                r#"<form method=post action=/add class=row><input type=hidden name=uri value="{}"><span style="flex:1 1 18rem">{}</span><span class=fw><button class="btn primary"{off}>Add device</button></span></form>"#,
                esc(&f.uri),
                esc(&name)
            )
        })
        .collect();
    format!(
        r#"<div class=kindhead><h2>Add device</h2></div><div class=card>{labelwriters}<form method=post action=/add class=row><label class=field style="flex:1 1 18rem;min-width:0;grid-template-columns:minmax(0,1fr)">Device type<select name=type required>{options}</select></label><span class=fw><button class="btn primary">Add device</button></span></form>
<details><summary>One per agent</summary><dl class=kv>{notes}</dl></details></div>
"#
    )
}

/// The Cameras tab (owner, 2026-11-23: "cameras horen in de agent in een eigen tab"): the cameras
/// device's card. A camera is set up in the hub (Space → Cameras), not here.
fn cameras_page(devices: &[Arc<Agent>]) -> String {
    let mut cards: String = devices
        .iter()
        .filter(|d| d.kind == Kind::Cameras)
        .map(|d| device_card(d))
        .collect();
    // #286: each camera as PrusaLink lists it (`cameras.rs` `list`)
    for d in devices.iter().filter(|d| d.kind == Kind::Cameras) {
        if let Some(cameras) = d.cameras.lock().unwrap().as_ref() {
            let rows: String = cameras
                .list()
                .into_iter()
                .map(|(name, connected, detected)| {
                    format!(
                        "<dt>{}</dt><dd>{} · {}</dd>",
                        esc(&name),
                        if connected {
                            "connected"
                        } else {
                            "disconnected"
                        },
                        if detected { "detected" } else { "not detected" }
                    )
                })
                .collect();
            if !rows.is_empty() {
                cards.push_str(&format!("<div class=card><dl class=kv>{rows}</dl></div>"));
            }
        }
    }
    let main = format!(
        "<div class=rows>{cards}</div>\n<p class=muted>A camera is set up in the hub, under Space → Cameras.</p>"
    );
    layout(devices, "Cameras", &main)
}

/// The Settings tab (owner, 2026-11-23: "WireGuard en Hub IP horen in een eigen setting tab"): the
/// hub's address, and WireGuard (#194).
fn settings_page(devices: &[Arc<Agent>]) -> String {
    // The agent's hub (`devices.ini`; the form writes every device's file too).
    let s = hub_settings();
    let (hub_state, hub_class) = hub_state(devices);
    let devices_text = hub_devices(devices);
    // the address as entered (not the tunnel's local port while WireGuard runs)
    let address = if s.hostname.is_empty() {
        "not set".to_owned()
    } else {
        let plain = format!(
            "{}{}{}",
            if s.tls { "https://" } else { "http://" },
            esc(&s.hostname),
            if s.port == 0 {
                String::new()
            } else {
                format!(":{}", s.port)
            }
        );
        if wireguard::local_hub().is_some() {
            format!("{plain} · through WireGuard")
        } else {
            plain
        }
    };
    let wg = WG.get().map(|wg| wg_card(wg)).unwrap_or_default();
    let main = format!(
        r#"<div class=solo-stack>
<div class=card><div class=head><h2>Hub</h2><span class="st {hub_class}" data-live="hub.state">{hub_state}</span></div>
<dl class=kv><dt>Address</dt><dd>{address}</dd><dt>Devices</dt><dd data-live="hub.devices">{devices_text}</dd></dl>
<details{open} style="margin-top:var(--s-3)"><summary>Change the address</summary><form method=post action=/hub style="margin-top:var(--s-3)">
<div class=row><label class=field>Address<input name=hostname value="{host}" placeholder="192.168.60.67"></label>
<label class=field style="flex:0 1 7rem">Port<input name=port inputmode=numeric value="{port}" placeholder="8460"></label></div>
<label class=check><input type=checkbox name=tls {tls}> TLS</label>
<div class="row btns"><span class=fw><button class="btn primary">Save</button></span></div></form></details></div>
{wg}
</div>"#,
        open = if s.hostname.is_empty() { " open" } else { "" },
        host = esc(&s.hostname),
        port = if s.port == 0 {
            String::new()
        } else {
            s.port.to_string()
        },
        tls = if s.tls { "checked" } else { "" },
    );
    layout(devices, "Settings", &main)
}

/// The About tab (mockup `agent.html#about`): the agent, its load, the computer; the same rows as
/// the hub's About (crate `maker-connect-system`; ours, UI only). What a system does not tell
/// is left out.
fn about_page(devices: &[Arc<Agent>], check: bool) -> String {
    let (computer, load, me) = (
        maker_connect_system::computer(),
        maker_connect_system::load(),
        maker_connect_system::process(),
    );
    let kv = |rows: Vec<(&str, String)>| -> String {
        rows.into_iter()
            .map(|(k, v)| format!("<dt>{k}</dt><dd>{}</dd>", esc(&v)))
            .collect()
    };
    let mut agent = vec![("Release", VERSION.to_owned())];
    if let Some(running) = me.running {
        agent.push(("Agent up", maker_connect_system::duration(running)));
    }
    if let Some(memory) = me.memory {
        agent.push(("Agent memory", maker_connect_system::bytes(memory)));
    }
    let mut system = maker_connect_system::computer_rows(&computer);
    if let Some(up) = load.up {
        system.push(("Computer up", maker_connect_system::duration(up)));
    }
    let load_rows = maker_connect_system::load_rows(&load);
    let load_card = if load_rows.is_empty() {
        String::new()
    } else {
        format!(
            "<div class=card><h2>Load</h2><dl class=kv>{}</dl></div>",
            kv(load_rows)
        )
    };
    // Part 6a: whether each device fits the hub, as its card says it.
    let fit: String = devices
        .iter()
        .map(|d| {
            format!(
                r#"<dt>{}</dt><dd style="white-space:pre-line">{}</dd>"#,
                esc(&d.title()),
                esc(&fit_text(d))
            )
        })
        .collect();
    let main = format!(
        r#"<div class=cols-even>
<div class=card><h2>This agent</h2><dl class=kv>{agent}</dl></div>
<div class=card><h2>Fits the hub</h2><dl class=kv>{fit}</dl></div>
{update}
{load_card}
<div class=card><h2>Computer</h2><dl class=kv>{system}</dl></div>
</div>"#,
        agent = kv(agent),
        system = kv(system),
        update = update_card(
            std::env::current_exe()
                .ok()
                .and_then(|exe| maker_connect_update::last(&exe))
                .as_ref(),
            update::under_way(),
            hub_release(devices).as_deref(),
            check.then(update::newer_releases).as_ref(),
        ),
    );
    layout(devices, "About", &main)
}

/// The hub's release as its `SET_SERVER_INFO` said it (part 6a), from the first device told.
fn hub_release(devices: &[Arc<Agent>]) -> Option<String> {
    devices.iter().find_map(|d| {
        let server = d.server.lock().unwrap();
        server
            .as_ref()
            .map(|s| s.release.clone())
            .filter(|r| !r.is_empty())
    })
}

/// The About tab's Update card (#59; ours, UI only): the last update's result (the new build
/// writes it, `.update-result.json` beside the program), and on Check the newer agent releases on
/// the release host, as PrusaLink's page asks its own source (Prusa-Link
/// `prusa/link/web/main.py:669-701`). Only the hub's own release gets an Update button (part 6b:
/// the agent and the hub fit by construction); the others are shown, not offered.
pub(crate) fn update_card(
    last: Option<&maker_connect_update::Outcome>,
    under_way: bool,
    hub: Option<&str>,
    newer: Option<&Result<Vec<String>, String>>,
) -> String {
    let mut rows = String::new();
    if let Some(o) = last {
        let what = if o.ok {
            format!("{} → {}: works", o.from, o.to)
        } else if o.to.is_empty() {
            format!("{}: not updated, {}", o.from, o.note)
        } else {
            format!("{} → {}: went back, {}", o.from, o.to, o.note)
        };
        rows += &format!("<dt>Last update</dt><dd>{}</dd>", esc(&what));
    }
    let body = if under_way {
        "<p class=muted>An update is under way: the agent restarts with the new build.</p>"
            .to_owned()
    } else {
        match newer {
            None => r#"<form method=get action=/about><input type=hidden name=check value=1><span class=fw><button class="btn small">Check for updates</button></span></form>"#.to_owned(),
            Some(Err(why)) => format!("<p class=muted>Could not check: {}</p>", esc(why)),
            Some(Ok(tags)) if tags.is_empty() => "<p class=muted>No update available</p>".to_owned(),
            Some(Ok(tags)) => {
                let mut out = String::new();
                if hub.is_none() {
                    out += "<p class=muted>The hub does not say its release: nothing is offered.</p>";
                }
                out += "<dl class=kv>";
                for raw in tags {
                    let tag = esc(raw);
                    let action = match hub {
                        Some(hub) if update::fits_hub(raw, hub) => format!(
                            r#"<form method=post action=/update onsubmit="return confirm('Update the agent to {tag}? It restarts, and all its devices with it.')"><input type=hidden name=tag value="{tag}"><span class=fw><button class="btn small">Update</button></span></form>"#
                        ),
                        Some(_) => "not this hub's release".to_owned(),
                        None => String::new(),
                    };
                    out += &format!("<dt>{tag}</dt><dd>{action}</dd>");
                }
                out + "</dl>"
            }
        }
    };
    format!("<div class=card><h2>Update</h2><dl class=kv>{rows}</dl>{body}</div>")
}

/// The hub's stylesheet and logo mark, so the agent's page is in the house style.
const CSS: &str = include_str!("../../hub/src/web/mc.css");
const MARK: &str = include_str!("../../../assets/logo-v2-mark.svg");
/// The hub's theme switch (Auto, Light, Dark), as its pages have it (`crates/hub/src/web/shell.rs`):
/// the choice before the first paint, and the button's script.
const THEME_FIRST: &str = r#"<script>try{var t=localStorage.getItem("mc-theme");if(t==="light"||t==="dark")document.documentElement.dataset.theme=t;}catch(e){}</script>"#;
pub(crate) const THEME_SWITCH: &str = include_str!("../../hub/src/theme.js");

/// #220: the serial a LabelWriter's device URI carries (`?serial=`, `make_device_uri`), if any.
pub(crate) fn uri_serial(uri: &str) -> Option<&str> {
    let s = &uri[uri.find("?serial=")? + 8..];
    Some(s.split('&').next().unwrap_or(s))
}

/// #220: the DYMO printers the `usb` backend lists (`find_device(list_cb, NULL)`).
fn labelwriters_attached() -> Vec<Found> {
    let mut all = NusbHost.list();
    all.retain(|f| f.mfg == "DYMO");
    all
}

pub(crate) fn parse_form(body: &str) -> std::collections::HashMap<String, String> {
    body.split('&')
        .filter_map(|pair| {
            let (k, v) = pair.split_once('=')?;
            Some((decode(k), decode(v)))
        })
        .collect()
}

fn decode(s: &str) -> String {
    let s = s.replace('+', " ");
    let bytes = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(b) = u8::from_str_radix(&s[i + 1..i + 3], 16)
        {
            out.push(b);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}
