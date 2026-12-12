//! A space's G-code files, and printing one on a machine. Files are kept on disk beside the
//! database (`<id>.gcode`, with `<id>.png` for a thumbnail found in it); their metadata
//! ([`crate::gcode`]) in the store. Printing makes a job on the machine: virtual machines
//! play it (`devices::virtual_machines`, feature `dev-virtual`), Moonraker fetches it, and a Prusa on built-in
//! Connect fetches it onto its USB stick.

use crate::store::{JobState, Machine, StoredFile};
use crate::{Store, failed, profiles};
use axum::{
    Form, Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;

/// The largest file taken.
pub(crate) const MAX_BYTES: u64 = 1024 * 1024 * 1024;

pub fn routes() -> Router<Store> {
    Router::new()
        .route(
            "/api/files",
            get(list).post(upload).layer(DefaultBodyLimit::disable()),
        )
        .route("/files/{id}/thumbnail.png", get(thumbnail))
        .route("/files/{id}/download", get(download))
        .route("/files/{id}/gcode", get(viewer_gcode))
        .route("/files/{id}/remove", post(remove))
        .route("/api/files/remove", post(remove_many))
        .route("/api/storage", get(storage))
        .route("/files/{id}/print", post(print))
        .route("/files/{id}/frame", post(frame))
        .route("/machines/{id}/job", post(control_job))
        .route("/machines/{id}/start-burn", post(start_burn))
}

/// Whether the slicer's printer model is this one: PrusaSlicer writes `MK3S`, OrcaSlicer
/// `Prusa MK3S`; the brand in front, and the case, do not matter.
pub(crate) fn same_model(sliced: &str, known: &str) -> bool {
    let sliced = sliced.trim().to_ascii_lowercase();
    let known = known.trim().to_ascii_lowercase();
    sliced == known || sliced.ends_with(&format!(" {known}"))
}

/// Whether a file can go on a machine now: Ok with a warning, or why not.
pub fn fit(file: &StoredFile, machine: &Machine) -> Result<Option<String>, String> {
    let warning = suits(file, machine)?;
    if let Some(out) = &machine.out_of_use {
        return Err(if out.reason.is_empty() {
            "out of use".to_owned()
        } else {
            format!("out of use: {}", out.reason)
        });
    }
    if !machine.online {
        return Err("offline".to_owned());
    }
    // A label printer with a problem (no tape, out of labels): its label waits in the queue.
    if machine.kind == maker_connect_protocol::MachineKind::Label
        && let Some(problem) = machine.telemetry.as_ref().and_then(|t| t.problem.as_ref())
    {
        return Err(problem.clone());
    }
    if machine.on_bed.is_some() {
        return Err("a print is still on the bed: take it off first".to_owned());
    }
    if machine.confirm.is_some() {
        return Err("a plate waits to be confirmed".to_owned());
    }
    if let Some(how) = &machine.queue_held {
        return Err(format!("the last job {how}: is the bed clear?"));
    }
    if let Some(job) = &machine.job {
        return Err(format!("busy with {}", job.file_name));
    }
    Ok(warning)
}

/// Whether a printer takes binary G-code: a printer on the Prusa Connect protocol, or a virtual
/// Buddy printer. Owner, 2026-11-25 (#279, replacing #153's rule): "the hub accepts a `.bgcode`
/// for every printer; a Marlin or a MK3 gets only the converted text G-code, never a
/// `.bgcode`". A Buddy printer gets the `.bgcode` itself (over its socket). A Marlin (or MK3) on
/// the agent gets it converted by the libbgcode port (`crate::bgcode`) when the agent downloads
/// it (`prusa_connect.rs` `raw_file`): its references, OctoPrint 1.11.8
/// (`["gcode", "gco", "g", "gc~"]`, `src/octoprint/filemanager/__init__.py:29-30`) and the
/// Connect SDK (`(".gcode", ".gc", ".g", ".gco")`, `prusa/connect/printer/const.py:9`), know
/// text G-code only. Other links (Moonraker, SimplyPrint, a virtual Marlin) are not in #279:
/// they still take none.
fn takes_bgcode(link: &str, virtual_buddy: bool) -> bool {
    link == "prusa-connect" || virtual_buddy
}

/// `takes_bgcode` for this machine. A virtual Buddy printer (a MINI, an MK4, a CORE One) takes
/// it as the real one would.
pub fn machine_takes_bgcode(machine: &Machine) -> bool {
    let virtual_buddy = machine.link == "virtual"
        && machine
            .profile
            .as_deref()
            .and_then(profiles::find)
            .and_then(|p| p.firmware.as_deref())
            == Some("prusa-buddy");
    takes_bgcode(&machine.link, virtual_buddy)
}

/// Whether a file is for this machine at all, whatever it does now (busy, offline, a print
/// on its bed): then it can wait in the machine's queue (crate::queue).
pub fn suits(file: &StoredFile, machine: &Machine) -> Result<Option<String>, String> {
    if is_design(&file.name) {
        return Err("a model or design; slice or prepare it first".to_owned());
    }
    let profile = machine.profile.as_deref().and_then(profiles::find);
    if file.name.to_ascii_lowercase().ends_with(".bgcode") && !machine_takes_bgcode(machine) {
        return Err("binary G-code (.bgcode) goes to a printer on Prusa Connect".to_owned());
    }
    if let Some(kind) = file.meta.kind
        && kind != machine.kind
    {
        return Err(format!("a file for a {}", kind.label().to_lowercase()));
    }
    if machine.kind == maker_connect_protocol::MachineKind::Label {
        return label_check(file, machine, profile);
    }
    let mut warning = None;
    if let Some(note) = laser_check(file, machine, profile)? {
        warning = Some(note);
    }
    if let Some(model) = &file.meta.printer_model {
        match profile.map(|p| &p.printer_models) {
            Some(models) if models.iter().any(|m| same_model(model, m)) => {}
            Some(models) if !models.is_empty() => return Err(format!("sliced for {model}")),
            _ => warning = Some(format!("sliced for {model}; not known for this machine")),
        }
    } else if file.meta.kind.is_none() {
        warning = Some("the file does not say what it is for".to_owned());
    }
    match machine.link.as_str() {
        "virtual" => {}
        // Moonraker fetches the file from here and prints it.
        "simplyprint" => {}
        // A Prusa on its own Connect fetches it onto its USB stick, then prints it
        // (crate::printer_files).
        "prusa-connect" => {}
        _ => return Err("this machine takes no files from here".to_owned()),
    }
    Ok(warning)
}

/// HS2: whether a page is for this LabelWriter (whether it is free is `fit`'s): the PNG must be exactly the loaded roll's page
/// as its port gives it (`ports::geometry::lw450`: width across the head, `cupsWidth` ×
/// `cupsHeight`); the job then says the roll's length (`label_length_mm`).
fn labelwriter_check(
    file: &StoredFile,
    machine: &Machine,
    profile: Option<&profiles::Profile>,
) -> Result<Option<String>, String> {
    let Some([w, h]) = file.meta.png_dots else {
        return Err("not a label".to_owned());
    };
    // The Star takes any of its X72MM pages: the job says which (`star_page_of`).
    if profiles::star_page_of(profile, [w, h]).is_none() {
        labelwriter_fits([w, h], profile, machine.media.as_deref())?;
    }
    // The agent's LabelWriter takes its labels over the Prusa Connect protocol (link `prusa-connect`).
    if !matches!(machine.link.as_str(), "virtual" | "prusa-connect") {
        return Err("this machine takes no labels from here".to_owned());
    }
    Ok(None)
}

/// A Brother QL's picture as brother_ql's `convert` takes it (#307): on an endless roll as wide
/// as the roll prints (`dots_printable`, else it is scaled: `conversion.py:108-115`), on a
/// die-cut label its exact size either way round (`rotate='auto'`, `conversion.py:121-123`).
fn brother_ql_check(
    file: &StoredFile,
    machine: &Machine,
    profile: Option<&profiles::Profile>,
) -> Result<Option<String>, String> {
    let Some([w, h]) = file.meta.png_dots else {
        return Err("not a label".to_owned());
    };
    let Some(media) = profile
        .zip(machine.media.as_deref())
        .and_then(|(p, m)| profiles::media(p, m))
    else {
        return Err("say which roll is loaded, on its Label tab".to_owned());
    };
    let (across, along) = profiles::media_dots(profile.unwrap(), media);
    let fits = match along {
        None => w as usize == across,
        Some(along) => {
            [w as usize, h as usize] == [across, along]
                || [w as usize, h as usize] == [along, across]
        }
    };
    if !fits {
        return Err(match along {
            None => format!("{w} dots wide; {} takes {across}", media.name),
            Some(along) => format!("{w} × {h} dots; {} takes {across} × {along}", media.name),
        });
    }
    if !matches!(machine.link.as_str(), "virtual" | "prusa-connect") {
        return Err("this machine takes no labels from here".to_owned());
    }
    Ok(None)
}

/// HS2: a page of `[w, h]` dots against the roll loaded (`media`, the PPD's choice name).
fn labelwriter_fits(
    [w, h]: [u32; 2],
    profile: Option<&profiles::Profile>,
    media: Option<&str>,
) -> Result<(), String> {
    let Some(media) = media else {
        return Err("say which labels are loaded, on its Label tab".to_owned());
    };
    let Some(page) = profiles::labelwriter_page(profile, media) else {
        return Err("say which labels are loaded, on its Label tab".to_owned());
    };
    if [w, h] != page.dots {
        return Err(format!(
            "this page is {w} × {h} dots; the loaded roll {} takes {} × {}",
            profile
                .and_then(|p| profiles::media(p, media))
                .map_or(media, |m| m.name.as_str()),
            page.dots[0],
            page.dots[1]
        ));
    }
    Ok(())
}

/// Whether a label fits a label printer now: the tape loaded (as the owner said) must be
/// as high as the label.
fn label_check(
    file: &StoredFile,
    machine: &Machine,
    profile: Option<&profiles::Profile>,
) -> Result<Option<String>, String> {
    // HS2: a LabelWriter's page is the port's raster exactly; the PnP below as it was.
    if profiles::ppd_page_printer(profile) {
        return labelwriter_check(file, machine, profile);
    }
    if profile.is_some_and(|p| p.firmware.as_deref() == Some("brother-ql")) {
        return brother_ql_check(file, machine, profile);
    }
    let Some([length, height]) = file.meta.label_dots else {
        return Err("not a label".to_owned());
    };
    let Some(profile) = profile else {
        return Err("choose the printer's profile under Settings".to_owned());
    };
    let Some(media) = machine
        .media
        .as_deref()
        .and_then(|m| profiles::media(profile, m))
    else {
        return Err("say which tape is loaded, on its Label tab".to_owned());
    };
    let (dots, along) = profiles::media_dots(profile, media);
    if height as usize > dots {
        let what = if along.is_some() { "a label" } else { "tape" };
        return Err(format!(
            "{height} dots high; {} mm {what} takes {dots}",
            media.width_mm
        ));
    }
    if let Some(along) = along
        && length as usize > along
    {
        return Err(format!(
            "{length} dots long; a {} mm label takes {along}",
            media.length_mm.unwrap_or_default()
        ));
    }
    // The agent's DYMO takes its labels over the Prusa Connect protocol (link `prusa-connect`).
    if !matches!(machine.link.as_str(), "virtual" | "prusa-connect") {
        return Err("this machine takes no labels from here".to_owned());
    }
    Ok(None)
}

/// What a laser's own settings (`$$`, in its telemetry) and its profile say about a file:
/// refused with laser mode off or outside its travel; a warning when the power range differs.
fn laser_check(
    file: &StoredFile,
    machine: &Machine,
    profile: Option<&profiles::Profile>,
) -> Result<Option<String>, String> {
    if machine.kind != maker_connect_protocol::MachineKind::Laser {
        return Ok(None);
    }
    let settings = machine.telemetry.as_ref().and_then(|t| t.grbl.as_ref());
    if settings.and_then(|s| s.laser_mode) == Some(false) {
        return Err(
            "laser mode is off ($32=0): the beam would stay on where the head stops".to_owned(),
        );
    }
    let travel = settings
        .and_then(|s| s.travel_mm)
        .map(|[x, y, _]| (x, y, "the machine's travel"))
        .or_else(|| profile.map(|p| (p.build_volume_mm[0], p.build_volume_mm[1], "its work area")));
    if let (Some((width, depth, what)), Some([x0, y0, x1, y1])) = (travel, file.meta.bounds_mm)
        && (x0 < 0.0 || y0 < 0.0 || x1 > width || y1 > depth)
    {
        return Err(format!("goes outside {what} ({width:.0} × {depth:.0} mm)"));
    }
    match (settings.and_then(|s| s.max_power), file.meta.max_power) {
        (Some(full), Some(asked)) if asked > full => Ok(Some(format!(
            "asks up to S{asked:.0}; full power is S{full:.0}, so it runs at full power from there"
        ))),
        (Some(full), Some(asked)) if full >= 1000.0 && asked <= 255.0 && asked > 0.0 => {
            Ok(Some(format!(
                "asks at most S{asked:.0} of S{full:.0}: made for a 0 to 255 range? It would burn weakly"
            )))
        }
        _ => Ok(None),
    }
}

/// A machine as a file's list shows it: whether the file can go on it.
#[derive(Serialize)]
struct Target {
    id: String,
    name: String,
    ok: bool,
    /// Not now, but into its queue (busy, offline, others waiting).
    queue: bool,
    note: Option<String>,
}

#[derive(Serialize)]
struct Listed {
    #[serde(flatten)]
    file: StoredFile,
    machines: Vec<Target>,
    /// Where it was printed, newest first (a few).
    printed: Vec<crate::store::Printed>,
}

async fn list(access: crate::access::Access, State(store): State<Store>) -> Response {
    let grants = match store.grants_of(&access).await {
        Ok(grants) => grants,
        Err(error) => return failed(error),
    };
    let found: Result<_, crate::store::BoxError> = async {
        Ok((
            store.files(access.space).await?,
            store.machines(access.space).await?,
            store.prints(access.space, 5).await?,
        ))
    }
    .await;
    let (files, machines, mut prints) = match found {
        Ok(found) => found,
        Err(error) => return failed(error),
    };
    let store = store.lock().unwrap();
    // Which machines this person may use (by permission, whatever their role): the others say
    // so here, before the button, rather than refusing after it. Granted only in Space.
    let mut may_use = std::collections::HashSet::new();
    for machine in &machines {
        if let Some(true) = store.may(&access, &machine.id, crate::access::Level::Use, &grants) {
            may_use.insert(machine.id.clone());
        }
    }
    let no_permission = if access.role >= crate::access::Role::Admin {
        "you have no permission to use it yet: Space → Members"
    } else {
        "you have no permission to use it: ask the staff"
    };
    let listed: Vec<Listed> = files
        .into_iter()
        // A label is printed once and done (owner, 2026-11-26; D-G #74): its picture only carries
        // its job to the agent, so Files never lists it.
        .filter(|file| file.meta.kind != Some(maker_connect_protocol::MachineKind::Label))
        // A copy uploaded straight to a printer's storage is not one of the space's files (D-J #225).
        .filter(|file| !file.incoming)
        .map(|file| {
            let mut targets: Vec<Target> = machines
                .iter()
                .map(|machine| {
                    // HS7b: a laser takes one loaded job and has no queue: loaded here already, or
                    // it replaces what is loaded (the person is asked first).
                    if machine.kind == maker_connect_protocol::MachineKind::Laser {
                        let loaded = machine
                            .job
                            .as_ref()
                            .filter(|j| j.state == crate::store::JobState::Loaded);
                        let mut free = machine.clone();
                        if loaded.is_some() {
                            free.job = None;
                        }
                        let (ok, note) = match (fit(&file, &free), loaded) {
                            (Err(why), _) => (false, Some(why)),
                            (Ok(_), Some(j)) if j.file_id == file.id => (
                                false,
                                Some(
                                    "loaded here: frame it and press Start burn at the laser"
                                        .to_owned(),
                                ),
                            ),
                            (Ok(_), Some(j)) => {
                                (true, Some(format!("replaces {} (asks first)", j.file_name)))
                            }
                            (Ok(warning), None) => (true, warning),
                        };
                        return Target {
                            id: machine.id.clone(),
                            name: machine.name.clone(),
                            ok,
                            queue: false,
                            note,
                        };
                    }
                    let waiting = machine.queue.len();
                    let (ok, queue, note) = match fit(&file, machine) {
                        Ok(warning) if waiting == 0 => (true, false, warning),
                        now => match suits(&file, machine) {
                            Ok(_) => (
                                false,
                                true,
                                Some(match now {
                                    Err(why) => format!("{why}: to its queue"),
                                    Ok(_) => format!("{waiting} waiting: to its queue"),
                                }),
                            ),
                            Err(why) => (false, false, Some(why)),
                        },
                    };
                    Target {
                        id: machine.id.clone(),
                        name: machine.name.clone(),
                        ok,
                        queue,
                        note,
                    }
                })
                .collect();
            for t in &mut targets {
                if !may_use.contains(&t.id) {
                    t.ok = false;
                    t.queue = false;
                    t.note = Some(no_permission.to_owned());
                }
            }
            targets.sort_by_key(|t| (!t.ok, !t.queue));
            Listed {
                printed: prints.remove(&file.id).unwrap_or_default(),
                file,
                machines: targets,
            }
        })
        .collect();
    Json(listed).into_response()
}

#[derive(Deserialize)]
pub(crate) struct UploadQuery {
    pub(crate) name: String,
}

/// The endings of a file the hub takes: G-code, binary G-code, a cut job (`.json`, part 13), a
/// label, and the models and
/// designs of [`DESIGN_TYPES`]. The Files page's Upload button offers the same (`files_page.rs`).
pub(crate) const UPLOAD_TYPES: [&str; 12] = [
    ".gcode",
    ".json",
    ".gco",
    ".g",
    ".bgcode",
    ".png",
    ".stl",
    ".3mf",
    ".svg",
    ".dxf",
    ".jpg",
    ".laserfoundry",
];

/// A model or design (owner, 2026-11-28): kept and served as it is, never read as G-code and
/// never sent to a machine; only the G-code made from it is.
const DESIGN_TYPES: [&str; 6] = [".stl", ".3mf", ".svg", ".dxf", ".jpg", ".laserfoundry"];

/// Whether a file is part 13's job file: one JSON object with the objects `setup` and `plot`.
async fn is_cut_job(path: &std::path::Path) -> bool {
    let Ok(bytes) = tokio::fs::read(path).await else {
        return false;
    };
    serde_json::from_slice::<serde_json::Value>(&bytes)
        .is_ok_and(|v| v["setup"].is_object() && v["plot"].is_object())
}

/// Whether a file is a model or design, by its name.
pub(crate) fn is_design(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    DESIGN_TYPES.iter().any(|end| lower.ends_with(end))
}

/// A file's name as kept: its last part, plain, at most 120 characters.
fn clean_name(name: &str) -> Option<String> {
    let name = name.rsplit(['/', '\\']).next()?.trim();
    let lower = name.to_ascii_lowercase();
    if !UPLOAD_TYPES.iter().any(|end| lower.ends_with(end)) {
        return None;
    }
    let name: String = name.chars().filter(|c| !c.is_control()).take(120).collect();
    (!name.is_empty()).then_some(name)
}

/// `POST /api/files?name=part.gcode`, the file as the body: streamed to disk, read for its
/// metadata and thumbnail, added to the space.
pub(crate) async fn upload(
    access: crate::access::Access,
    State(store): State<Store>,
    Query(query): Query<UploadQuery>,
    body: Body,
) -> Response {
    match keep(&store, access.space, &query.name, body, false).await {
        Ok((id, name, size)) => {
            println!("file kept: {name} ({size} bytes)");
            (StatusCode::CREATED, Json(serde_json::json!({ "id": id }))).into_response()
        }
        Err(response) => *response,
    }
}

/// An uploaded file kept as one of the space's, or as a temporary copy on its way to a printer's
/// storage (`incoming`, D-J #225), with its id, its name as kept and its size: streamed to disk,
/// read for its metadata and thumbnail. Else the answer to give.
pub(crate) async fn keep(
    store: &Store,
    space: i64,
    name: &str,
    body: Body,
    incoming: bool,
) -> Result<(String, String, u64), Box<Response>> {
    let Some(name) = clean_name(name) else {
        return Err(Box::new(
            (
                StatusCode::BAD_REQUEST,
                "a G-code file (.gcode, .bgcode), a cut job (.json), a label (.png), or a model \
                 or design (.stl, .3mf, .svg, .dxf, .jpg, .laserfoundry)",
            )
                .into_response(),
        ));
    };
    let (id, path, thumbnail_path) = {
        let store = store.lock().unwrap();
        let id = crate::store::random_id();
        let path = store.file_path(&id);
        let thumbnail = store.thumbnail_path(&id);
        (id, path, thumbnail)
    };
    let partial = path.with_extension("part");
    let written = async {
        let mut file = tokio::fs::File::create(&partial).await?;
        let mut size = 0u64;
        let mut stream = body.into_data_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(std::io::Error::other)?;
            size += chunk.len() as u64;
            if size > MAX_BYTES {
                return Err(std::io::Error::other("larger than 1 GB"));
            }
            file.write_all(&chunk).await?;
        }
        file.flush().await?;
        tokio::fs::rename(&partial, &path).await?;
        Ok::<_, std::io::Error>(size)
    }
    .await;
    let size = match written {
        Ok(size) if size > 0 => size,
        Ok(_) => {
            let _ = tokio::fs::remove_file(&path).await;
            return Err(Box::new(
                (StatusCode::BAD_REQUEST, "the file is empty").into_response(),
            ));
        }
        Err(error) => {
            let _ = tokio::fs::remove_file(&partial).await;
            return Err(Box::new(
                (StatusCode::BAD_REQUEST, format!("not kept: {error}")).into_response(),
            ));
        }
    };
    let read_path = path.clone();
    let design = is_design(&name);
    let (mut meta, png): (crate::gcode::FileMeta, Option<Vec<u8>>) = if design {
        Default::default()
    } else {
        match tokio::task::spawn_blocking(move || crate::gcode::read(&read_path)).await {
            Ok(Ok(read)) => read,
            _ => Default::default(),
        }
    };
    // A cut job (part 13's job file, `{"setup": {...}, "plot": {...}}`): for a cutter; anything
    // else by that ending is not kept. `mc-silhouette` checks each field.
    if name.to_ascii_lowercase().ends_with(".json") {
        if !is_cut_job(&path).await {
            let _ = tokio::fs::remove_file(&path).await;
            return Err(Box::new(
                (
                    StatusCode::BAD_REQUEST,
                    "a .json file is a cut job: {\"setup\": {...}, \"plot\": {...}}",
                )
                    .into_response(),
            ));
        }
        meta = Default::default();
        meta.kind = Some(maker_connect_protocol::MachineKind::Cutter);
    }
    // What its name tells, where its contents did not (PrusaSlicer's naming).
    if !design
        && meta.kind != Some(maker_connect_protocol::MachineKind::Cutter)
        && meta.kind != Some(maker_connect_protocol::MachineKind::Laser)
    {
        crate::gcode::from_name(&mut meta, &name);
    }
    if let Some(png) = png {
        let _ = tokio::fs::write(&thumbnail_path, png).await;
    }
    match store
        .add_file_as(space, &id, &name, size, &meta, incoming)
        .await
    {
        Ok(()) => Ok((id, name, size)),
        Err(error) => Err(Box::new(failed(error))),
    }
}

/// A file of the space, or the answer to give when there is none.
async fn find(
    access: &crate::access::Access,
    store: &Store,
    id: &str,
) -> Result<(i64, StoredFile, std::path::PathBuf), Box<Response>> {
    let space = access.space;
    match store.file(space, id).await {
        Ok(Some(file)) => Ok((space, file, store.files_dir().to_owned())),
        Ok(None) => Err(Box::new(
            (StatusCode::NOT_FOUND, "no such file").into_response(),
        )),
        Err(error) => Err(Box::new(failed(error))),
    }
}

async fn thumbnail(
    access: crate::access::Access,
    State(store): State<Store>,
    Path(id): Path<String>,
) -> Response {
    let (_, file, dir) = match find(&access, &store, &id).await {
        Ok(found) => found,
        Err(response) => return *response,
    };
    match tokio::fs::read(dir.join(format!("{}.png", file.id))).await {
        Ok(png) => (
            [
                ("content-type", "image/png"),
                ("cache-control", "max-age=86400"),
            ],
            png,
        )
            .into_response(),
        Err(_) => (StatusCode::NOT_FOUND, "no thumbnail").into_response(),
    }
}

async fn download(
    access: crate::access::Access,
    State(store): State<Store>,
    Path(id): Path<String>,
) -> Response {
    let (_, file, dir) = match find(&access, &store, &id).await {
        Ok(found) => found,
        Err(response) => return *response,
    };
    serve(&file, &dir).await
}

/// The file for OctoPrint's G-code viewer (#113 step 2): its text G-code, a `.bgcode` as our libbgcode
/// port writes it out, with `StorageFileDownloadHandler`'s headers (OctoPrint 2.0.2
/// `server/util/tornado.py:1569-1586`): `Content-Length` and `X-Original-Content-Length` the size sent,
/// which the viewer's worker reads for its per-line percentage (`worker.js`, `X-Original-Content-Length`),
/// `get_mime_type`'s `text/plain` for machine code (`filemanager/__init__.py:44`), the attachment, and
/// no caching. Who may: whoever may download the file (owner 2026-12-12).
async fn viewer_gcode(
    access: crate::access::Access,
    State(store): State<Store>,
    Path(id): Path<String>,
) -> Response {
    let (_, file, dir) = match find(&access, &store, &id).await {
        Ok(found) => found,
        Err(response) => return *response,
    };
    let lower = file.name.to_ascii_lowercase();
    let bgcode = lower.ends_with(".bgcode");
    if !bgcode && content_type(&file.name) != "text/x.gcode" {
        return (StatusCode::NOT_FOUND, "not G-code").into_response();
    }
    let bytes = match tokio::fs::read(dir.join(format!("{}.gcode", file.id))).await {
        Ok(bytes) => bytes,
        Err(error) => return failed(error),
    };
    let bytes = if bgcode {
        match crate::bgcode::to_gcode(&bytes) {
            Ok(text) => text,
            Err(_) => {
                return (StatusCode::UNPROCESSABLE_ENTITY, "not a readable .bgcode")
                    .into_response();
            }
        }
    } else {
        bytes
    };
    let name = if bgcode {
        format!("{}.gcode", &file.name[..file.name.len() - ".bgcode".len()])
    } else {
        file.name.clone()
    };
    // `tornado.escape.url_escape(filename, plus=False)`: urllib's `quote` (`escape.py:127-128`), which
    // keeps `/` as well (its default `safe`).
    let escaped = crate::octoprint_upload::urlquote(&name);
    let size = bytes.len().to_string();
    (
        [
            ("content-length", size.clone()),
            ("x-original-content-length", size),
            ("content-type", "text/plain".to_owned()),
            (
                "content-disposition",
                format!("attachment; filename=\"{escaped}\"; filename*=UTF-8''{escaped}"),
            ),
            (
                "cache-control",
                "max-age=0, must-revalidate, private".to_owned(),
            ),
            ("expires", "-1".to_owned()),
        ],
        bytes,
    )
        .into_response()
}

/// The file of job `job`, for the Klipper printer whose token is `token`: only that machine's
/// jobs, only files of its space; else 404.
pub(crate) async fn job_file(store: &Store, token: &str, job: i64) -> Response {
    let found: Result<Option<(StoredFile, std::path::PathBuf)>, crate::store::BoxError> = async {
        if token.is_empty() {
            return Ok(None);
        }
        let Some((machine, space)) = store.placed(token).await? else {
            return Ok(None);
        };
        let job = store.job(space, job).await?;
        let Some(job) = job.filter(|j| j.machine_id == machine) else {
            return Ok(None);
        };
        Ok(store
            .file(space, &job.file_id)
            .await?
            .map(|f| (f, store.files_dir().to_owned())))
    }
    .await;
    match found {
        Ok(Some((file, dir))) => serve(&file, &dir).await,
        Ok(None) => (StatusCode::NOT_FOUND, "no such job for this machine").into_response(),
        Err(error) => failed(error),
    }
}

/// A kept file, streamed.
async fn serve(file: &StoredFile, dir: &std::path::Path) -> Response {
    match tokio::fs::File::open(dir.join(format!("{}.gcode", file.id))).await {
        Ok(handle) => {
            let stream = tokio_util_stream(handle);
            (
                [
                    ("content-type", content_type(&file.name).to_owned()),
                    ("content-length", file.size.to_string()),
                    (
                        "content-disposition",
                        format!("attachment; filename=\"{}\"", file.name.replace('"', "")),
                    ),
                ],
                Body::from_stream(stream),
            )
                .into_response()
        }
        Err(error) => failed(error),
    }
}

/// What a file is, by its name: a label (PNG), a model or design, else G-code.
fn content_type(name: &str) -> &'static str {
    let lower = name.to_ascii_lowercase();
    let ext = lower.rsplit('.').next().unwrap_or("");
    match ext {
        "png" => "image/png",
        "jpg" => "image/jpeg",
        "svg" => "image/svg+xml",
        "stl" => "model/stl",
        "3mf" => "model/3mf",
        "dxf" => "image/vnd.dxf",
        "bgcode" | "laserfoundry" => "application/octet-stream",
        _ => "text/x.gcode",
    }
}

/// A file as a stream of chunks, for a download that does not sit in memory.
fn tokio_util_stream(
    file: tokio::fs::File,
) -> impl futures_util::Stream<Item = std::io::Result<Vec<u8>>> {
    futures_util::stream::unfold(file, |mut file| async move {
        use tokio::io::AsyncReadExt;
        let mut buffer = vec![0; 64 * 1024];
        match file.read(&mut buffer).await {
            Ok(0) => None,
            Ok(n) => {
                buffer.truncate(n);
                Some((Ok(buffer), file))
            }
            Err(error) => Some((Err(error), file)),
        }
    })
}

async fn remove(
    access: crate::access::Access,
    State(store): State<Store>,
    Path(id): Path<String>,
) -> Response {
    let removed = store.remove_file(access.space, &id).await;
    match removed {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => (
            StatusCode::CONFLICT,
            "not removed: no such file, or a machine runs it",
        )
            .into_response(),
        Err(error) => failed(error),
    }
}

/// `GET /api/storage`: what the files take, and what the disk under them has left.
async fn storage(access: crate::access::Access, State(store): State<Store>) -> Response {
    let (dir, used, count) = {
        let files = store.files(access.space).await.unwrap_or_default();
        let used: u64 = files.iter().map(|f| f.size).sum();
        (store.files_dir().to_owned(), used, files.len())
    };
    Json(serde_json::json!({
        "files": count,
        "used_bytes": used,
        "free_bytes": fs2::available_space(&dir).ok(),
        "disk_bytes": fs2::total_space(&dir).ok(),
    }))
    .into_response()
}

#[derive(Deserialize)]
struct Many {
    ids: Vec<String>,
}

/// `POST /api/files/remove` with `{"ids": [...]}`: removes them all, but not one a machine
/// runs or has queued. Says how many went, and which stayed.
async fn remove_many(
    access: crate::access::Access,
    State(store): State<Store>,
    Json(many): Json<Many>,
) -> Response {
    let space = access.space;
    let mut removed = 0;
    let mut kept = Vec::new();
    for id in many.ids.iter().take(10_000) {
        match store.remove_file(space, id).await {
            Ok(true) => removed += 1,
            Ok(false) => kept.push(id.clone()),
            Err(error) => return failed(error),
        }
    }
    Json(serde_json::json!({ "removed": removed, "kept": kept })).into_response()
}

#[derive(Deserialize)]
struct PrintForm {
    machine: String,
    /// How many times: the first now (when the machine is free), the rest in its queue.
    copies: Option<u32>,
    /// HS7b: a laser with a loaded job: take it off and load this one instead (the person
    /// confirmed).
    replace: Option<bool>,
}

/// Copies at most, in one go.
const MAX_COPIES: u32 = 50;

/// What putting a file on a machine did ([`put_on_machine`]).
pub(crate) enum Put {
    /// Loaded on a laser (HS7b): it starts with someone at the laser.
    Loaded { name: String },
    /// Started now, `copies` in all: the rest wait in its queue.
    Started { copies: u32 },
    /// Waiting in the machine's queue: the last copy's place (1 is next).
    /// `awaiting`: it waits for a Host, Admin or Owner to approve it first (item 5).
    Queued {
        place: usize,
        copies: u32,
        awaiting: bool,
    },
}

/// Puts a file on a machine, when it fits ([`fit`]): the Files page's Print, and a slicer's
/// "upload and print" (`crate::octoprint_upload`). Free, and nothing waiting before it: now.
/// Busy, or others waiting: to the back of its queue (crate::queue). A laser: loaded, not
/// started. Refused: the answer to give.
pub(crate) async fn put_on_machine(
    access: &crate::access::Access,
    store: &Store,
    id: &str,
    machine_id: &str,
    copies: Option<u32>,
    replace: Option<bool>,
) -> Result<Put, Box<Response>> {
    let (space, file, _) = find(access, store, id).await?;
    let ppe_checks = store.ppe_rule(access.space, machine_id).await;
    let grants = store
        .grants_of(access)
        .await
        .map_err(|e| Box::new(failed(e)))?;
    let found_machine = store.machine(access.space, machine_id).await;
    // Outside the space's or the group's times a new job does not start (wiki Design: Devices
    // and Rights, "What a time window does").
    crate::access::times::check_times(
        store,
        access,
        crate::access::times::Right::Machine(machine_id, crate::access::Level::Use),
    )
    .await
    .map_err(Box::new)?;
    {
        let store = store.lock().unwrap();
        // Running a job, or framing one, is using the machine.
        crate::access::check_machine(
            &store,
            access,
            machine_id,
            crate::access::Level::Use,
            &grants,
        )?;
        crate::safety::check_ppe(&store, &ppe_checks, access, machine_id)?;
    }
    let machine = match found_machine {
        Ok(Some(machine)) => machine,
        Ok(None) => {
            return Err(Box::new(
                (StatusCode::NOT_FOUND, "no such machine").into_response(),
            ));
        }
        Err(error) => return Err(Box::new(failed(error))),
    };
    // HS7b (owner, 2026-11-17): a laser takes one loaded job, no queue and no copies; it is
    // loaded, not started (the person at the laser frames, sets the origin, presses Start burn).
    if machine.kind == maker_connect_protocol::MachineKind::Laser {
        if copies.unwrap_or(1) > 1 {
            return Err(Box::new(
                (
                    StatusCode::CONFLICT,
                    "a laser takes one job at a time: no copies",
                )
                    .into_response(),
            ));
        }
        // its loaded job is the one asked about below, not "busy"
        let mut free = machine.clone();
        if free
            .job
            .as_ref()
            .is_some_and(|j| j.state == crate::store::JobState::Loaded)
        {
            free.job = None;
        }
        if let Err(why) = fit(&file, &free) {
            return Err(Box::new((StatusCode::CONFLICT, why).into_response()));
        }
        match store.active_job(space, &machine.id).await {
            Ok(Some(job)) if job.state == crate::store::JobState::Loaded => {
                // Only who may load one replaces it (a person at a session,
                // crate::store::LASER_NEVER_ALONE): refused before it is asked, nothing removed.
                if !crate::store::StartedBy::person(access).is_person_at_a_session() {
                    return Err(Box::new(
                        (StatusCode::CONFLICT, crate::store::LASER_NEVER_ALONE).into_response(),
                    ));
                }
                if replace != Some(true) {
                    return Err(Box::new((
                        StatusCode::CONFLICT,
                        Json(serde_json::json!({
                            "loaded": job.file_name,
                            "confirm": format!("{} is loaded on this laser: replace it with {}?", job.file_name, file.name),
                        })),
                    )
                        .into_response()));
                }
                store
                    .unload_laser_job(space, &machine.id)
                    .await
                    .map_err(|e| Box::new(failed(e)))?;
            }
            Ok(Some(job)) => {
                return Err(Box::new(
                    (StatusCode::CONFLICT, format!("busy with {}", job.file_name)).into_response(),
                ));
            }
            Ok(None) => {}
            Err(error) => return Err(Box::new(failed(error))),
        }
        return match store
            .add_job(
                space,
                &machine.id,
                &file,
                None,
                crate::store::StartedBy::person(access),
            )
            .await
        {
            Ok(Ok(_)) => Ok(Put::Loaded { name: file.name }),
            // removed meanwhile: what `find` answers
            Ok(Err(why)) if why == crate::store::NO_SUCH_FILE => {
                Err(Box::new((StatusCode::NOT_FOUND, why).into_response()))
            }
            Ok(Err(why)) => Err(Box::new((StatusCode::CONFLICT, why).into_response())),
            Err(error) => Err(Box::new(failed(error))),
        };
    }
    let copies = copies.unwrap_or(1).clamp(1, MAX_COPIES);
    let by = Some((access.user_id, access.actor.as_str()));
    // Hours per week per member on its groups (crate::quota, item 6): used up, nothing new.
    if let Some(why) = crate::quota::refusal(store, space, access.user_id, access.role, &machine.id)
        .await
        .map_err(|e| Box::new(failed(e)))?
    {
        return Err(Box::new((StatusCode::CONFLICT, why).into_response()));
    }
    // A printer whose group's jobs need approval, and someone below Host (item 5): every copy
    // waits in its queue for a Host, Admin or Owner, also when the printer is free.
    let awaiting = store
        .needs_approval(access, &machine)
        .await
        .map_err(|e| Box::new(failed(e)))?;
    // Copies after the first wait in the queue, one after another.
    let queue_rest = async |store: &Store, n: u32| -> sqlx::Result<usize> {
        let mut w = store.work(space).await?;
        let mut place = 0;
        for _ in 0..n {
            place = w.queue_add_as(&machine.id, &file, by, awaiting).await?;
        }
        w.commit(store).await?;
        Ok(place)
    };
    if awaiting || !machine.queue.is_empty() || fit(&file, &machine).is_err() {
        if let Err(why) = suits(&file, &machine) {
            return Err(Box::new((StatusCode::CONFLICT, why).into_response()));
        }
        let place = queue_rest(store, copies)
            .await
            .map_err(|e| Box::new(failed(e)))?;
        return Ok(Put::Queued {
            place,
            copies,
            awaiting,
        });
    }
    match store
        .add_job(
            space,
            &machine.id,
            &file,
            None,
            crate::store::StartedBy::person(access),
        )
        .await
    {
        Ok(Ok(job)) => {
            crate::quota::set_job_user(store, space, job, access.user_id)
                .await
                .map_err(|e| Box::new(failed(e)))?;
            if copies > 1 {
                queue_rest(store, copies - 1)
                    .await
                    .map_err(|e| Box::new(failed(e)))?;
            }
            Ok(Put::Started { copies })
        }
        // removed meanwhile: what `find` answers
        Ok(Err(why)) if why == crate::store::NO_SUCH_FILE => {
            Err(Box::new((StatusCode::NOT_FOUND, why).into_response()))
        }
        Ok(Err(why)) => Err(Box::new((StatusCode::CONFLICT, why).into_response())),
        Err(error) => Err(Box::new(failed(error))),
    }
}

/// The Files page's Print ([`put_on_machine`]): an answer for its script, or a page.
async fn print(
    access: crate::access::Access,
    State(store): State<Store>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Form(form): Form<PrintForm>,
) -> Response {
    let script = headers.contains_key("x-requested-with");
    let to = |tab: &str| Redirect::to(&format!("/machines/{}#{tab}", form.machine)).into_response();
    match put_on_machine(
        &access,
        &store,
        &id,
        &form.machine,
        form.copies,
        form.replace,
    )
    .await
    {
        Err(refused) => *refused,
        Ok(Put::Loaded { name }) if script => {
            Json(serde_json::json!({ "loaded": name })).into_response()
        }
        Ok(Put::Loaded { .. }) => to("control"),
        Ok(Put::Queued {
            place,
            copies,
            awaiting,
        }) if script => (
            StatusCode::ACCEPTED,
            Json(serde_json::json!({ "queued": place, "copies": copies, "awaiting": awaiting })),
        )
            .into_response(),
        Ok(Put::Queued { .. }) => to("queue"),
        Ok(Put::Started { copies }) if copies > 1 && script => Json(serde_json::json!({
            "started": true,
            "copies": copies,
        }))
        .into_response(),
        Ok(Put::Started { copies }) if copies > 1 => to("queue"),
        Ok(Put::Started { .. }) if script => StatusCode::NO_CONTENT.into_response(),
        Ok(Put::Started { .. }) => to("control"),
    }
}

/// Runs a laser file's outline with the beam off (GRBL jogs), to see where it will go.
async fn frame(
    access: crate::access::Access,
    State(store): State<Store>,
    Path(id): Path<String>,
    Form(form): Form<PrintForm>,
) -> Response {
    let (_, file, dir) = match find(&access, &store, &id).await {
        Ok(found) => found,
        Err(response) => return *response,
    };
    // Files kept before the hub read where moves go: read it now.
    let bounds = file.meta.bounds_mm.or_else(|| {
        let path = dir.join(format!("{}.gcode", file.id));
        let reader = std::io::BufReader::new(std::fs::File::open(path).ok()?);
        crate::gcode::extent(reader).0
    });
    let Some([x0, y0, x1, y1]) = bounds else {
        return (StatusCode::CONFLICT, "the file has no moves to frame").into_response();
    };
    let ppe_checks = store.ppe_rule(access.space, &form.machine).await;
    let grants = match store.grants_of(&access).await {
        Ok(grants) => grants,
        Err(error) => return failed(error),
    };
    let found_machine = store.machine(access.space, &form.machine).await;
    let mut store = store.lock().unwrap();
    // Running a job, or framing one, is using the machine.
    if let Err(refused) = crate::access::check_machine(
        &store,
        &access,
        &form.machine,
        crate::access::Level::Use,
        &grants,
    ) {
        return *refused;
    }
    if let Err(refused) = crate::safety::check_ppe(&store, &ppe_checks, &access, &form.machine) {
        return *refused;
    }
    let machine = match found_machine {
        Ok(Some(machine)) => machine,
        Ok(None) => return (StatusCode::NOT_FOUND, "no such machine").into_response(),
        Err(error) => return failed(error),
    };
    if machine.kind != maker_connect_protocol::MachineKind::Laser {
        return (StatusCode::CONFLICT, "framing is for lasers").into_response();
    }
    // HS7b: the loaded job is framed on its laser; it does not make the laser busy for its own frame.
    let mut machine = machine;
    if machine
        .job
        .as_ref()
        .is_some_and(|j| j.state == crate::store::JobState::Loaded && j.file_id == file.id)
    {
        machine.job = None;
    }
    if let Err(why) = fit(&file, &machine) {
        return (StatusCode::CONFLICT, why).into_response();
    }
    let corner = |x: f64, y: f64| format!("$J=G90 G21 X{x:.3} Y{y:.3} F3000");
    let gcode = [
        corner(x0, y0),
        corner(x1, y0),
        corner(x1, y1),
        corner(x0, y1),
        corner(x0, y0),
    ]
    .join("\n");
    match store.queue_command(
        Some(machine.link.as_str()),
        &machine.id,
        &format!("Frame {}", file.name),
        &gcode,
    ) {
        Some(_) => StatusCode::NO_CONTENT.into_response(),
        None => (StatusCode::CONFLICT, "the machine takes no commands").into_response(),
    }
}

#[derive(Deserialize)]
struct StartBurnForm {
    /// The person confirmed the job's place on the bed is not checked (after a Set origin).
    confirm: Option<bool>,
}

/// HS7b: the confirm of every Start burn (ours).
pub(crate) fn start_confirm(file: &str) -> String {
    format!("Start burn: the laser fires on {file}. Framed, in place, glasses on?")
}

/// HS7b: the confirm after a Set origin (ours, after LaserFoundry's own: `ui-egui` `lib.rs:1250`).
pub(crate) const ORIGIN_CONFIRM: &str = "An origin was set on this laser: the job's place on the bed is not checked by the hub. Framed and in place?";

/// HS7b: Start burn, on the laser's machine page: the loaded job goes to the laser. Only a person at
/// the laser (operate, PPE, a session; never an API token), only when the job is loaded and was framed
/// completely after the last Set origin (owner, 2026-11-17), the laser idle with laser mode on (`$32`,
/// as LaserFoundry refuses otherwise), and after a Set origin with the person's confirm.
async fn start_burn(
    access: crate::access::Access,
    State(store): State<Store>,
    Path(id): Path<String>,
    Form(form): Form<StartBurnForm>,
) -> Response {
    let ppe_checks = store.ppe_rule(access.space, &id).await;
    let grants = match store.grants_of(&access).await {
        Ok(grants) => grants,
        Err(error) => return failed(error),
    };
    let found_machine = store.machine(access.space, &id).await;
    let active = store.active_job(access.space, &id).await;
    if let Err(refused) = crate::access::times::check_times(
        &store,
        &access,
        crate::access::times::Right::Machine(&id, crate::access::Level::Operate),
    )
    .await
    {
        return refused;
    }
    // The checks, with the store held only this long (a refusal is the response itself).
    #[allow(clippy::result_large_err)]
    let checked = (|| -> Result<(crate::store::Machine, crate::store::Job), Response> {
        let store = store.lock().unwrap();
        if let Err(refused) = crate::access::check_machine(
            &store,
            &access,
            &id,
            crate::access::Level::Operate,
            &grants,
        ) {
            return Err(*refused);
        }
        if let Err(refused) = crate::safety::check_ppe(&store, &ppe_checks, &access, &id) {
            return Err(*refused);
        }
        if !crate::store::StartedBy::person(&access).is_person_at_a_session() {
            return Err((StatusCode::FORBIDDEN, crate::store::LASER_NEVER_ALONE).into_response());
        }
        let machine = match found_machine {
            Ok(Some(machine)) => machine,
            Ok(None) => return Err((StatusCode::NOT_FOUND, "no such machine").into_response()),
            Err(error) => return Err(failed(error)),
        };
        if machine.kind != maker_connect_protocol::MachineKind::Laser {
            return Err((StatusCode::CONFLICT, "Start burn is for lasers").into_response());
        }
        let job = match active {
            Ok(Some(job)) if job.state == crate::store::JobState::Loaded => job,
            Ok(Some(job)) => {
                return Err(
                    (StatusCode::CONFLICT, format!("busy with {}", job.file_name)).into_response(),
                );
            }
            Ok(None) => {
                return Err(
                    (StatusCode::CONFLICT, "no job is loaded on this laser").into_response()
                );
            }
            Err(error) => return Err(failed(error)),
        };
        let telemetry = machine.telemetry.as_ref().filter(|_| machine.online);
        let Some(t) = telemetry else {
            return Err((StatusCode::CONFLICT, "offline").into_response());
        };
        if t.state != maker_connect_protocol::MachineState::Idle {
            return Err((StatusCode::CONFLICT, "the laser is not idle").into_response());
        }
        if let Some(problem) = &t.problem {
            return Err((StatusCode::CONFLICT, problem.clone()).into_response());
        }
        // LaserFoundry's own refusal and text (`ui-egui` `lib.rs:1240-1247`)
        if t.grbl.as_ref().and_then(|g| g.laser_mode) != Some(true) {
            return Err((
                StatusCode::CONFLICT,
                "Laser mode ($32) is off on this controller: turn it on in the machine settings before running a job",
            )
                .into_response());
        }
        if store.laser_framed_file(&machine.id) != Some(job.file_id.as_str()) {
            return Err((
                StatusCode::CONFLICT,
                "frame the loaded job first (after a Set origin it is framed again)",
            )
                .into_response());
        }
        // The person confirms every Start burn (ours); after a Set origin the confirm says the hub does not
        // check the job's place on the bed (LaserFoundry's own confirm, `ui-egui` `lib.rs:1250`). After a hub
        // restart the hub no longer knows whether an origin was set: the confirm is asked all the same.
        if form.confirm != Some(true) {
            let text = if store.laser_origin_was_set(&machine.id) {
                ORIGIN_CONFIRM.to_owned()
            } else {
                start_confirm(&job.file_name)
            };
            return Err((
                StatusCode::CONFLICT,
                Json(serde_json::json!({ "confirm": text })),
            )
                .into_response());
        }
        Ok((machine, job))
    })();
    let (machine, job) = match checked {
        Ok(checked) => checked,
        Err(refused) => return refused,
    };
    // Hours per week per member on its groups (crate::quota, item 6; owner: "Lasers too").
    match crate::quota::refusal(
        &store,
        access.space,
        access.user_id,
        access.role,
        &machine.id,
    )
    .await
    {
        Ok(Some(why)) => return (StatusCode::CONFLICT, why).into_response(),
        Ok(None) => {}
        Err(error) => return failed(error),
    }
    match store
        .start_burn(
            access.space,
            &machine.id,
            job.id,
            Some(access.actor.as_str()),
        )
        .await
    {
        Ok(true) => {
            match crate::quota::set_job_user(&store, access.space, job.id, access.user_id).await {
                Ok(()) => StatusCode::NO_CONTENT.into_response(),
                Err(error) => failed(error),
            }
        }
        Ok(false) => (StatusCode::CONFLICT, "the loaded job changed: look again").into_response(),
        Err(error) => failed(error),
    }
}

#[derive(Deserialize)]
struct JobForm {
    action: String,
}

/// Pause, resume or stop a machine's job.
async fn control_job(
    access: crate::access::Access,
    State(store): State<Store>,
    Path(id): Path<String>,
    Form(form): Form<JobForm>,
) -> Response {
    let ppe_checks = store.ppe_rule(access.space, &id).await;
    let found_machine = store
        .machine(access.space, &id)
        .await
        .map_err(|e| e.to_string());
    // Starting and resuming wait for PPE; pausing and stopping never do.
    if matches!(form.action.as_str(), "restart" | "resume")
        && let Err(refused) =
            crate::safety::check_ppe(&store.lock().unwrap(), &ppe_checks, &access, &id)
    {
        return *refused;
    }
    // Start an interrupted job again, a little before where it stopped: a new job, so its times
    // count (resuming a paused one does not start one).
    if form.action == "restart" {
        if let Err(refused) = crate::access::times::check_times(
            &store,
            &access,
            crate::access::times::Right::Machine(&id, crate::access::Level::Use),
        )
        .await
        {
            return refused;
        }
        let space = access.space;
        let last = match store.resumable_job(space, &id).await {
            Ok(Some(job)) => job,
            Ok(_) => {
                return (StatusCode::CONFLICT, "no interrupted job to start again").into_response();
            }
            Err(error) => return failed(error),
        };
        let file = match store.file(space, &last.file_id).await {
            Ok(Some(file)) => file,
            Ok(None) => return (StatusCode::CONFLICT, "its file is gone").into_response(),
            Err(error) => return failed(error),
        };
        return match store
            .add_job(
                space,
                &id,
                &file,
                last.restart_line,
                crate::store::StartedBy::person(&access),
            )
            .await
        {
            Ok(Ok(_)) => StatusCode::NO_CONTENT.into_response(),
            // removed meanwhile: what the lookup above answers
            Ok(Err(crate::store::NO_SUCH_FILE)) => {
                (StatusCode::CONFLICT, "its file is gone").into_response()
            }
            Ok(Err(why)) => (StatusCode::CONFLICT, why).into_response(),
            Err(error) => failed(error),
        };
    }
    let job = match store.active_job(access.space, &id).await {
        Ok(Some(job)) => job,
        Ok(None) => {
            // A print it started itself (from its SD card, or a Prusa's USB stick at its
            // screen): no job of the hub's, so the printer is told directly.
            let own = match found_machine.clone() {
                Ok(Some(m))
                    if m.link == "prusa-connect"
                        && m.online
                        && m.telemetry.as_ref().is_some_and(|t| t.job.is_some()) =>
                {
                    m
                }
                Ok(_) => return (StatusCode::NOT_FOUND, "no job on this machine").into_response(),
                Err(error) => return failed(error),
            };
            crate::printer_files::job_control(
                &mut store.lock().unwrap(),
                Some(own.link.as_str()),
                &id,
                &form.action,
            );
            return StatusCode::NO_CONTENT.into_response();
        }
        Err(error) => return failed(error),
    };
    // HS7b: a loaded laser job never ran. "unload" takes it off the laser.
    if job.state == JobState::Loaded {
        return match form.action.as_str() {
            "unload" => match store.unload_laser_job(access.space, &id).await {
                Ok(_) => StatusCode::NO_CONTENT.into_response(),
                Err(error) => failed(error),
            },
            _ => (
                StatusCode::CONFLICT,
                "not now: the job is loaded, not started",
            )
                .into_response(),
        };
    }
    let next = match (form.action.as_str(), job.state) {
        ("pause", JobState::Printing) => JobState::Paused,
        ("resume", JobState::Paused) => JobState::Printing,
        ("stop", JobState::Queued) => JobState::Stopped,
        ("stop", JobState::Printing | JobState::Paused) => JobState::Stopping,
        _ => return (StatusCode::CONFLICT, "not now").into_response(),
    };
    // A Prusa on its built-in Connect is told so itself.
    if let Ok(Some(machine)) = &found_machine
        && machine.link == "prusa-connect"
    {
        crate::printer_files::job_control(
            &mut store.lock().unwrap(),
            Some(machine.link.as_str()),
            &id,
            &form.action,
        );
    }
    match store.set_job(access.space, job.id, next, None).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => failed(error),
    }
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use http_body_util::BodyExt;

    use tower::ServiceExt;

    async fn call(app: &axum::Router, request: Request<Body>) -> (StatusCode, String) {
        let response = app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        (status, String::from_utf8_lossy(&body).into_owned())
    }

    /// A laser's own settings decide: laser mode off refuses, a file outside its travel is
    /// refused, a file made for a 0 to 255 power range is warned about.
    /// PrusaSlicer writes `MK3S`, OrcaSlicer `Prusa MK3S`: both are the MK3S, not the MINI.
    /// #279: binary G-code to a printer on the Prusa Connect protocol, a Buddy printer or a
    /// Marlin on the agent (which gets it converted), and to a virtual Buddy printer; not to
    /// the links #279 does not name.
    #[test]
    fn bgcode_goes_to_a_printer_on_prusa_connect() {
        use super::takes_bgcode;
        assert!(
            takes_bgcode("prusa-connect", false),
            "a MINI, or a Marlin on the agent"
        );
        assert!(takes_bgcode("virtual", true), "a virtual Buddy printer");
        assert!(!takes_bgcode("virtual", false), "a virtual Marlin");
        assert!(!takes_bgcode("simplyprint", false));
        assert!(!takes_bgcode("moonraker", false));
    }

    /// A model or design is taken, but is never read as G-code nor sent to a machine.
    #[test]
    fn a_design_is_kept_not_printed() {
        for name in [
            "part.STL",
            "box.3mf",
            "sign.svg",
            "plate.dxf",
            "photo.jpg",
            "x.laserfoundry",
        ] {
            assert!(super::clean_name(name).is_some(), "{name} is taken");
            assert!(super::is_design(name), "{name} is a design");
        }
        for name in ["part.gcode", "part.bgcode", "label.png"] {
            assert!(!super::is_design(name), "{name} is not a design");
        }
        assert_eq!(super::content_type("sign.svg"), "image/svg+xml");
        assert!(super::clean_name("plan.dwg").is_none());
    }

    #[test]
    fn a_printer_model_by_either_slicer() {
        assert!(super::same_model("MK3S", "MK3S"));
        assert!(super::same_model("Prusa MK3S", "MK3S"));
        assert!(super::same_model("prusa mini", "MINI"));
        assert!(!super::same_model("Prusa MK3S", "MINI"));
        assert!(
            !super::same_model("MK3S+", "MK3S"),
            "not a model that only starts alike"
        );
    }

    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_laser_checks_its_settings(pool: sqlx::PgPool) {
        use maker_connect_protocol::{GrblSettings, MachineKind, MachineState, Telemetry};
        let store = crate::store::Store::for_test(&pool).await;
        let (space, id, token) = store.add_test_machine("ortur/lm2-pro-s2", None).await;
        let file = |bounds: [f64; 4], power: f64| crate::store::StoredFile {
            id: "f".into(),
            name: "sign.gcode".into(),
            size: 1,
            uploaded_at: 0,
            incoming: false,
            meta: crate::gcode::FileMeta {
                kind: Some(MachineKind::Laser),
                bounds_mm: Some(bounds),
                max_power: Some(power),
                ..Default::default()
            },
        };
        let report = |settings: GrblSettings| {
            let (store, token, id) = (&store, &token, &id);
            async move {
                let telemetry = Telemetry {
                    state: MachineState::Idle,
                    grbl: Some(settings),
                    ..Default::default()
                };
                store.report(token, &telemetry).await.unwrap();
                store.machine(space, id).await.unwrap().unwrap()
            }
        };
        let good = GrblSettings {
            laser_mode: Some(true),
            max_power: Some(1000.0),
            travel_mm: Some([400.0, 430.0, 0.0]),
        };
        let laser = report(good.clone()).await;
        assert_eq!(
            super::fit(&file([10.0, 10.0, 58.0, 58.0], 500.0), &laser),
            Ok(None)
        );
        assert!(
            super::fit(&file([10.0, 10.0, 500.0, 58.0], 500.0), &laser)
                .unwrap_err()
                .contains("outside")
        );
        assert!(
            super::fit(&file([10.0, 10.0, 58.0, 58.0], 255.0), &laser)
                .unwrap()
                .unwrap()
                .contains("0 to 255")
        );
        let off = report(GrblSettings {
            laser_mode: Some(false),
            ..good
        })
        .await;
        assert!(
            super::fit(&file([10.0, 10.0, 58.0, 58.0], 500.0), &off)
                .unwrap_err()
                .contains("laser mode is off")
        );
    }

    /// #113 step 2: the viewer's file with `StorageFileDownloadHandler`'s headers (OctoPrint 2.0.2
    /// `tornado.py:1569-1586`); a `.bgcode` as its text (libbgcode's own reference file), the lengths
    /// of what is sent; a design is not G-code.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn the_viewer_gets_text_gcode_with_octoprints_headers(pool: sqlx::PgPool) {
        let store = crate::store::Store::for_test(&pool).await;
        let app = crate::auth::signed_in_app(store.clone()).await;
        let up = async |name: &str, body: Vec<u8>| {
            let (status, body) = call(
                &app,
                Request::post(format!("/api/files?name={name}"))
                    .body(Body::from(body))
                    .unwrap(),
            )
            .await;
            assert_eq!(status, StatusCode::CREATED, "{body}");
            serde_json::from_str::<serde_json::Value>(&body).unwrap()["id"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        let get = async |id: &str| {
            let r = app
                .clone()
                .oneshot(
                    Request::get(format!("/files/{id}/gcode"))
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            let status = r.status();
            let h = r.headers().clone();
            (status, h, r.into_body().collect().await.unwrap().to_bytes())
        };
        let text = b"; printer_model = MINI\nG28\nG1 X10 Y10\n".to_vec();
        let id = up("my%20cube.gcode", text.clone()).await;
        let (status, h, body) = get(&id).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(&body[..], &text[..]);
        let n = text.len().to_string();
        for (key, want) in [
            ("content-length", n.as_str()),
            ("x-original-content-length", n.as_str()),
            ("content-type", "text/plain"),
            (
                "content-disposition",
                "attachment; filename=\"my%20cube.gcode\"; filename*=UTF-8''my%20cube.gcode",
            ),
            ("cache-control", "max-age=0, must-revalidate, private"),
            ("expires", "-1"),
        ] {
            assert_eq!(h[key], want, "{key}");
        }
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/libbgcode/");
        let id = up(
            "mini_cube_b.bgcode",
            std::fs::read(format!("{dir}mini_cube_b.bgcode")).unwrap(),
        )
        .await;
        let (status, h, body) = get(&id).await;
        assert_eq!(status, StatusCode::OK);
        let want = std::fs::read(format!("{dir}mini_cube_b_ref.gcode")).unwrap();
        assert!(body[..] == want[..], "the bgcode's text");
        assert_eq!(h["x-original-content-length"], want.len().to_string());
        assert!(
            h["content-disposition"]
                .to_str()
                .unwrap()
                .contains("mini_cube_b.gcode")
        );
        let id = up("part.stl", b"solid x".to_vec()).await;
        assert_eq!(get(&id).await.0, StatusCode::NOT_FOUND);
    }

    /// A large file arrives whole, through every layer of the site (the request log once
    /// held bodies up to 1 MB and passed on an empty one past that).
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_large_file_is_uploaded_whole(pool: sqlx::PgPool) {
        let store = crate::store::Store::for_test(&pool).await;
        let app = crate::auth::signed_in_app(store.clone()).await;
        let mut gcode = String::from("; printer_model = MINI\n");
        while gcode.len() < 3_000_000 {
            gcode += "G1 X10.123 Y20.456 E0.0123 F1800\n";
        }
        let size = gcode.len();
        let (status, body) = call(
            &app,
            Request::post("/api/files?name=large.gcode")
                .body(Body::from(gcode))
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        let id = serde_json::from_str::<serde_json::Value>(&body).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let path = store.file_path(&id);
        assert_eq!(std::fs::metadata(path).unwrap().len(), size as u64);
    }

    /// A file is uploaded and read; it goes on a virtual MINI once that is online, not on a
    /// laser, and not twice.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_file_is_uploaded_and_printed(pool: sqlx::PgPool) {
        let store = crate::store::Store::for_test(&pool).await;
        let app = crate::auth::signed_in_app(store.clone()).await;
        let gcode = "; generated by PrusaSlicer 2.8.1 on today\nM104 S215\nG28\n; estimated printing time (normal mode) = 2m 5s\n; printer_model = MINI\n";
        let (status, body) = call(
            &app,
            Request::post("/api/files?name=../../part.gcode")
                .body(Body::from(gcode))
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        let id = serde_json::from_str::<serde_json::Value>(&body).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let refused = Request::post("/api/files?name=part.dwg")
            .body(Body::from("x"))
            .unwrap();
        assert_eq!(call(&app, refused).await.0, StatusCode::BAD_REQUEST);

        let (space, mini, laser) = {
            let space = store.default_space().await.unwrap().0;
            let mini = store
                .add_virtual(space, crate::profiles::find("prusa/mini").unwrap())
                .await
                .unwrap();
            let laser = store
                .add_virtual(space, crate::profiles::find("ortur/lm2-pro-s2").unwrap())
                .await
                .unwrap();
            (space, mini, laser)
        };
        crate::auth::tester_may_operate(&store, &mini).await;
        crate::auth::tester_may_operate(&store, &laser).await;
        let (_, list) = call(
            &app,
            Request::get("/api/files").body(Body::empty()).unwrap(),
        )
        .await;
        let list: serde_json::Value = serde_json::from_str(&list).unwrap();
        assert_eq!(
            list[0]["name"], "part.gcode",
            "the name without its folders"
        );
        assert_eq!(list[0]["meta"]["estimated_s"], 125);
        let note = |id: &str| {
            list[0]["machines"]
                .as_array()
                .unwrap()
                .iter()
                .find(|m| m["id"] == id)
                .unwrap()["note"]
                .clone()
        };
        assert_eq!(note(&mini), "offline: to its queue");
        assert_eq!(note(&laser), "a file for a 3d printer");

        let print = |machine: &str| {
            Request::post(format!("/files/{id}/print"))
                .header("content-type", "application/x-www-form-urlencoded")
                .header("x-requested-with", "fetch")
                .body(Body::from(format!("machine={machine}")))
                .unwrap()
        };
        // Offline: into its queue (crate::queue), not refused.
        assert_eq!(
            call(&app, print(&mini)).await.0,
            StatusCode::ACCEPTED,
            "offline: queued"
        );
        assert_eq!(
            call(&app, print(&laser)).await.0,
            StatusCode::CONFLICT,
            "not for a laser, not even its queue"
        );
        {
            let token = store
                .virtual_machines()
                .await
                .unwrap()
                .into_iter()
                .find(|(m, ..)| *m == mini)
                .unwrap()
                .1;
            // Idle by its own report (#301: the queue waits for IDLE).
            let idle = maker_connect_protocol::Telemetry {
                state: maker_connect_protocol::MachineState::Idle,
                ..Default::default()
            };
            store.report(&token, &idle).await.unwrap();
            // Online and free: the queue starts it by itself.
            assert_eq!(store.start_queued().await.unwrap(), 1);
            assert!(
                store
                    .machine(space, &mini)
                    .await
                    .unwrap()
                    .unwrap()
                    .queue
                    .is_empty()
            );
        }
        // Busy: the next goes to its queue, and waits there.
        assert_eq!(
            call(&app, print(&mini)).await.0,
            StatusCode::ACCEPTED,
            "busy: queued"
        );
        assert_eq!(store.start_queued().await.unwrap(), 0, "waits while busy");
        assert_eq!(
            store
                .machine(space, &mini)
                .await
                .unwrap()
                .unwrap()
                .queue
                .len(),
            1
        );
        // Copies: two more, one after another in its queue.
        let copies = Request::post(format!("/files/{id}/print"))
            .header("content-type", "application/x-www-form-urlencoded")
            .header("x-requested-with", "fetch")
            .body(Body::from(format!("machine={mini}&copies=2")))
            .unwrap();
        let (status, body) = call(&app, copies).await;
        assert_eq!(status, StatusCode::ACCEPTED, "{body}");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&body).unwrap()["copies"],
            2
        );
        assert_eq!(
            store
                .machine(space, &mini)
                .await
                .unwrap()
                .unwrap()
                .queue
                .len(),
            3
        );
        let job = store
            .machine(space, &mini)
            .await
            .unwrap()
            .unwrap()
            .job
            .unwrap();
        assert_eq!(job.file_name, "part.gcode");

        // Listed with where it went; removing many keeps the one a machine has queued.
        let (_, list) = call(
            &app,
            Request::get("/api/files").body(Body::empty()).unwrap(),
        )
        .await;
        let list: serde_json::Value = serde_json::from_str(&list).unwrap();
        assert_eq!(list[0]["printed"][0]["machine_id"], mini.as_str());
        let (status, body) = call(
            &app,
            Request::post("/api/files/remove")
                .header("content-type", "application/json")
                .body(Body::from(format!(r#"{{"ids":["{id}","nothing"]}}"#)))
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let result: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(result["removed"], 0);
        assert_eq!(result["kept"][0], id.as_str());
    }

    /// A label (a PNG) is read as one; it goes on a label printer only once the tape loaded
    /// is said and is high enough, and the job tells the agent the tape's width.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_label_is_uploaded_and_printed(pool: sqlx::PgPool) {
        let store = crate::store::Store::for_test(&pool).await;
        let app = crate::auth::signed_in_app(store.clone()).await;
        let mut label = maker_connect_label::Label::blank(120, 40);
        label.set(3, 3, true);
        let (status, body) = call(
            &app,
            Request::post("/api/files?name=label-test.png")
                .body(Body::from(label.to_png()))
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        let file = serde_json::from_str::<serde_json::Value>(&body).unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let (space, dymo, token) = {
            let space = store.default_space().await.unwrap().0;
            let profile = crate::profiles::find("dymo/labelmanager-pnp").unwrap();
            let dymo = store.add_virtual(space, profile).await.unwrap();
            let token = store.virtual_machines().await.unwrap()[0].1.clone();
            let telemetry = maker_connect_protocol::Telemetry {
                state: maker_connect_protocol::MachineState::Idle,
                cassette: Some(true),
                ..Default::default()
            };
            store.report(&token, &telemetry).await.unwrap();
            (space, dymo, token)
        };
        crate::auth::tester_may_operate(&store, &dymo).await;
        let print = || {
            Request::post(format!("/files/{file}/print"))
                .header("content-type", "application/x-www-form-urlencoded")
                .header("x-requested-with", "fetch")
                .body(Body::from(format!("machine={dymo}")))
                .unwrap()
        };
        let (status, why) = call(&app, print()).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert!(why.contains("which tape"), "{why}");
        // 6 mm tape takes 32 dots: too low for a label of 40.
        store.set_media(space, &dymo, Some("43613")).await.unwrap();
        let (status, why) = call(&app, print()).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert!(why.contains("32"), "{why}");
        store.set_media(space, &dymo, Some("45013")).await.unwrap();
        assert_eq!(call(&app, print()).await.0, StatusCode::NO_CONTENT);
        let report = maker_connect_protocol::Telemetry {
            state: maker_connect_protocol::MachineState::Idle,
            ..Default::default()
        };
        let of = crate::agent_of(&store, &token).await.unwrap();
        let (order, _) = crate::agent_job(&store, &of, &report).await.unwrap();
        let order = order.unwrap();
        assert_eq!(order.tape_mm, Some(12));
        assert_eq!(order.name, "label-test.png");
        let listed = store.file(space, &file).await.unwrap().unwrap();
        assert_eq!(listed.meta.label_dots, Some([120, 40]));
        assert!(listed.meta.thumbnail);
        // D-G (#74): a label is printed once and done. Files never lists it, while the agent
        // still has it to download; when its job ends, its picture goes.
        let (status, body) = call(
            &app,
            Request::get("/api/files").body(Body::empty()).unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(!body.contains(&file), "a label is not in Files: {body}");
        let job = store.jobs_of(space, &dymo, 1).await.unwrap().remove(0);
        assert_eq!(job.file_id, file);
        assert_eq!(
            store.forget_old_labels().await.unwrap(),
            0,
            "its job has not ended"
        );
        store
            .set_job(space, job.id, crate::store::JobState::Finished, None)
            .await
            .unwrap();
        assert!(
            store.file(space, &file).await.unwrap().is_none(),
            "gone with its job"
        );
    }

    /// D-G (#74): label pictures kept from before, with no job that needs them, go at start;
    /// a G-code file stays.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn old_label_pictures_go_at_start(pool: sqlx::PgPool) {
        let store = crate::store::Store::for_test(&pool).await;
        let app = crate::auth::signed_in_app(store.clone()).await;
        let mut label = maker_connect_label::Label::blank(120, 40);
        label.set(3, 3, true);
        let upload = |name: &str, body: Vec<u8>| {
            Request::post(format!("/api/files?name={name}"))
                .body(Body::from(body))
                .unwrap()
        };
        assert_eq!(
            call(&app, upload("old-label.png", label.to_png())).await.0,
            StatusCode::CREATED
        );
        let (status, body) = call(&app, upload("cube.gcode", b"G28\nG1 X10\n".to_vec())).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        assert_eq!(store.forget_old_labels().await.unwrap(), 1);
        let space = store.default_space().await.unwrap().0;
        let left: Vec<String> = store
            .files(space)
            .await
            .unwrap()
            .into_iter()
            .map(|f| f.name)
            .collect();
        assert_eq!(left, ["cube.gcode"]);
    }

    /// HS2: a LabelWriter takes a page of exactly its loaded roll's raster (the port's), and
    /// the job tells the agent the roll's length, so the printer finds the next gap.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_labelwriter_page_is_its_rolls_raster(pool: sqlx::PgPool) {
        let store = crate::store::Store::for_test(&pool).await;
        let app = crate::auth::signed_in_app(store.clone()).await;
        // S0722400, DYMO's European Large Address roll (DYMO Connect's catalogue): its page and raster from the port.
        let page = crate::profiles::labelwriter_page(
            crate::profiles::find("dymo/labelwriter-450"),
            "S0722400",
        )
        .unwrap();
        let [pw, ph] = page.dots;
        let (pw, ph) = (pw as usize, ph as usize);
        let upload = |w: usize, h: usize| {
            let app = app.clone();
            async move {
                // `Label::blank(length, height)` writes a PNG of `length` × `height` pixels
                let label = maker_connect_label::Label::blank(w, h);
                let (status, body) = call(
                    &app,
                    Request::post("/api/files?name=address.png")
                        .body(Body::from(label.to_png()))
                        .unwrap(),
                )
                .await;
                assert_eq!(status, StatusCode::CREATED, "{body}");
                serde_json::from_str::<serde_json::Value>(&body).unwrap()["id"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            }
        };
        let (fits, too_wide, too_long) = (
            upload(pw, ph).await,
            upload(pw + 1, ph).await,
            upload(pw, ph + 1).await,
        );
        let (writer, token) = {
            let space = store.default_space().await.unwrap().0;
            let profile = crate::profiles::find("dymo/labelwriter-450").unwrap();
            let writer = store.add_virtual(space, profile).await.unwrap();
            let token = store.virtual_machines().await.unwrap()[0].1.clone();
            let idle = maker_connect_protocol::Telemetry {
                state: maker_connect_protocol::MachineState::Idle,
                ..Default::default()
            };
            store.report(&token, &idle).await.unwrap();
            store
                .set_media(space, &writer, Some("S0722400"))
                .await
                .unwrap();
            (writer, token)
        };
        crate::auth::tester_may_operate(&store, &writer).await;
        let print = |file: &str| {
            Request::post(format!("/files/{file}/print"))
                .header("content-type", "application/x-www-form-urlencoded")
                .header("x-requested-with", "fetch")
                .body(Body::from(format!("machine={writer}")))
                .unwrap()
        };
        for file in [&too_wide, &too_long] {
            let (status, why) = call(&app, print(file)).await;
            assert_eq!(status, StatusCode::CONFLICT);
            assert!(why.contains(&format!("takes {pw} × {ph}")), "{why}");
        }
        assert_eq!(call(&app, print(&fits)).await.0, StatusCode::NO_CONTENT);
        let report = maker_connect_protocol::Telemetry {
            state: maker_connect_protocol::MachineState::Idle,
            ..Default::default()
        };
        let of = crate::agent_of(&store, &token).await.unwrap();
        let order = crate::agent_job(&store, &of, &report)
            .await
            .unwrap()
            .0
            .unwrap();
        assert_eq!(
            (order.tape_mm, order.label_length_mm),
            (Some(page.width_mm), Some(page.length_mm))
        );
        // HS2b (W2b): the job names the roll's page, as CUPS's `-o PageSize=<name>`
        assert_eq!(order.page_size.as_deref(), Some(page.name));

        // Busy: a second label waits in its queue (202, its place), and starts by itself once
        // the first has printed.
        let (status, body) = call(&app, print(&fits)).await;
        assert_eq!(status, StatusCode::ACCEPTED, "{body}");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&body).unwrap()["queued"],
            1
        );
        let space = store.default_space().await.unwrap().0;
        let first = store.active_job(space, &writer).await.unwrap().unwrap();
        assert_eq!(store.start_queued().await.unwrap(), 0, "waits while busy");
        store
            .set_job(space, first.id, crate::store::JobState::Finished, None)
            .await
            .unwrap();
        assert_eq!(store.start_queued().await.unwrap(), 1);
        let second = store.active_job(space, &writer).await.unwrap().unwrap();
        assert_ne!(second.id, first.id);
        assert!(store.queue_of(space, &writer).await.unwrap().is_empty());
    }

    /// HS2: every die-cut roll of the 450 takes a page of its own raster and no other.
    #[test]
    fn every_labelwriter_roll_takes_its_own_raster() {
        let profile = crate::profiles::find("dymo/labelwriter-450").unwrap();
        for media in &profile.media {
            let page = crate::profiles::labelwriter_page(Some(profile), &media.id).unwrap();
            let [w, h] = page.dots;
            assert_eq!(
                super::labelwriter_fits([w, h], Some(profile), Some(&media.id)),
                Ok(()),
                "{}",
                media.id
            );
            assert!(super::labelwriter_fits([w + 1, h], Some(profile), Some(&media.id)).is_err());
            assert!(super::labelwriter_fits([w, h + 1], Some(profile), Some(&media.id)).is_err());
            assert_eq!(page.length_mm, media.length_mm.unwrap());
        }
    }
}
