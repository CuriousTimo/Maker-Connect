//! A slicer sends a job to a printer on the hub as it sends one to OctoPrint: PrusaSlicer's and
//! OrcaSlicer's "OctoPrint" host type (proposal `docs/notes/prusaslicer-upload-a1.md`, the owner's
//! route A1, 2026-11-30).
//!
//! **Reference:** OctoPrint 1.11.8, `reference/OctoPrint-1.11.8` at `42be740` (AGPL-3.0), the
//! server side of what such a host sends, ported for these requests (paths under
//! `src/octoprint/`):
//! - `GET /api/version`: `server/api/__init__.py:283-290` (`apiVersion`), `VERSION = "0.1"` (`:66`).
//! - The API key: `server/util/__init__.py:320-361` (`get_api_key`), and a missing or unknown key
//!   is `abort(403)` (`server/__init__.py:258-261`, `unauthorized_user`).
//! - `POST /api/files/<target>`: `server/api/files.py:535-842` (`uploadGcodeFile`), the branch for
//!   an uploaded file to `local`.
//! - `GET /api/files/<target>/<filename>`: `server/api/files.py:260-290` (`readGcodeFile`).
//! - `GET /downloads/files/local/<filename>`: `server/__init__.py:2107-2121`, its headers
//!   `server/util/tornado.py` (`set_extra_headers`).
//!
//! **Ours, the owner's** (2026-11-30, recorded in `docs/audits/octoprint-upload.md`):
//! - every path starts with `/octoprint/<machine id>/`, one OctoPrint per printer of the space;
//! - the key is a space API token (`mct_…`); uploading needs the member role;
//! - "upload and print" puts the file on that printer as the Files page's Print does
//!   (`crate::files::put_on_machine`): now when it is free, else in its queue ("1 → b"), where
//!   OctoPrint drops `print` (`files.py:592-600`); a print the hub does not start is reported as
//!   OctoPrint reports a dropped one, `effectivePrint: false`;
//! - `path` is checked as OctoPrint checks it, but the file is kept flat in Files ("a1");
//! - every upload is a new file in Files, never an overwrite ("b1");
//! - `/api/version`'s version is the hub's build ("6").

use crate::access::{Access, Role};
use crate::auth::Client;
use crate::{Store, failed};
use axum::{
    Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, Extension, Multipart, Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::json;
use std::collections::HashMap;

/// Where these routes start: one OctoPrint per printer (ours).
pub const PREFIX: &str = "/octoprint/";

pub fn routes() -> Router<Store> {
    Router::new()
        // OctoPrint's own page is at its root, which PrusaSlicer opens ("Open physical printer
        // URL"); here the printer's page is (ours).
        // With and without the slash: PrusaSlicer opens it without (the hub's log, 2026-12-02).
        .route("/octoprint/{machine}", get(to_page))
        .route("/octoprint/{machine}/", get(to_page))
        .route("/octoprint/{machine}/api/version", get(version))
        .route(
            "/octoprint/{machine}/api/files/{target}",
            post(upload).layer(DefaultBodyLimit::disable()),
        )
        .route(
            "/octoprint/{machine}/api/files/{target}/{*filename}",
            get(read),
        )
        .route(
            "/octoprint/{machine}/downloads/files/local/{*filename}",
            get(download),
        )
}

async fn to_page(
    axum::extract::Path(machine): axum::extract::Path<String>,
) -> axum::response::Redirect {
    axum::response::Redirect::to(&format!("/machines/{machine}"))
}

/// `api/__init__.py:66`.
const API_VERSION: &str = "0.1";

/// OctoPrint's `abort(403)`: no body of its own (`server/__init__.py:258-261`).
fn forbidden() -> Response {
    StatusCode::FORBIDDEN.into_response()
}

/// An error under `/api` with a description: `make_api_error` (`server/__init__.py:1753-1757`,
/// `server/util/flask.py:1758-1771`), `{"error": <description>}` with the status. An `abort`
/// without one carries werkzeug's default description, which is outside the reference: those stay
/// without a body (the audit's Not covered).
fn api_error(status: StatusCode, description: &str) -> Response {
    (status, Json(json!({ "error": description }))).into_response()
}

/// `abort(404)`, no description (`files.py:277, 280, 288`).
fn not_found() -> Response {
    StatusCode::NOT_FOUND.into_response()
}

/// `noCachingExceptGetResponseHandler` (`server/api/__init__.py:68`, `server/util/__init__.py:131-142`)
/// on an answer under `/api`: a GET gets `max-age` 0 (`add_no_max_age_response_headers`,
/// `server/util/flask.py:1502-1512`); any other method `no-store`, `no-cache`, `must-revalidate`,
/// `post-check=0`, `pre-check=0`, `max-age=0`, `Pragma: no-cache` and `Expires: -1`
/// (`add_non_caching_response_headers`, `:1477-1499`). werkzeug's exact rendering of the
/// `Cache-Control` list is outside the reference (the audit's Not covered).
fn no_caching(mut response: Response, get: bool) -> Response {
    let h = response.headers_mut();
    if get {
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("max-age=0"));
    } else {
        h.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static(
                "no-store, no-cache, must-revalidate, post-check=0, pre-check=0, max-age=0",
            ),
        );
        h.insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
        h.insert(header::EXPIRES, HeaderValue::from_static("-1"));
    }
    response
}

/// `get_api_key` (`server/util/__init__.py:320-361`): the `apikey` value of the request, then
/// `X-Api-Key`, then `Authorization: Bearer`. `form` is the upload's form fields read so far.
fn api_key(
    query: &HashMap<String, String>,
    form: &HashMap<String, String>,
    headers: &HeaderMap,
) -> Option<String> {
    // `request.values`: the address's arguments, then the form's (`:337-339`).
    if let Some(key) = query.get("apikey").or_else(|| form.get("apikey")) {
        return Some(key.clone());
    }
    // `:350-352`.
    if let Some(key) = headers.get("x-api-key").and_then(|v| v.to_str().ok()) {
        return Some(key.to_owned());
    }
    // `:354-359`: `header.replace("Bearer ", "", 1)`.
    let header = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())?;
    header
        .starts_with("Bearer ")
        .then(|| header.replacen("Bearer ", "", 1))
}

/// `load_user_from_request` (`server/__init__.py:235-240`) with our keys: only a non-empty key is
/// looked up; none, or one the hub does not know, is OctoPrint's 403. Ours (the owner, 2026-11-30):
/// unknown keys are limited as the hub's sign-in is (`crate::auth`: a pause after each, a refusal
/// after too many from one address in a quarter of an hour, 429).
async fn who(store: &Store, client: &str, key: Option<String>) -> Result<Access, Box<Response>> {
    let Some(key) = key.filter(|k| !k.is_empty()) else {
        return Err(Box::new(forbidden()));
    };
    let address = [format!("octoprint:{client}")];
    if crate::auth::blocked(&mut store.failures(), &address[0], crate::auth::PER_ADDRESS) {
        return Err(Box::new(StatusCode::TOO_MANY_REQUESTS.into_response()));
    }
    match store.token_access(&key).await {
        Ok(Some(access)) => Ok(access),
        Ok(None) => {
            crate::auth::failed_once(&mut store.failures(), &address);
            tokio::time::sleep(crate::auth::PAUSE).await;
            Err(Box::new(forbidden()))
        }
        Err(error) => Err(Box::new(failed(error))),
    }
}

/// Uploading, and downloading a file, need the member role (ours: OctoPrint's `FILES_UPLOAD` and
/// `FILES_DOWNLOAD`, the owner, 2026-11-30); a guest's key may ask the version and read a file's
/// entry.
fn member(access: &Access) -> Result<(), Box<Response>> {
    if access.role < Role::Member {
        return Err(Box::new(forbidden()));
    }
    Ok(())
}

/// The printer the address names, in the key's space (ours: OctoPrint is one printer).
async fn machine_of(
    store: &Store,
    access: &Access,
    id: &str,
) -> Result<crate::store::Machine, Box<Response>> {
    match store.machine(access.space, id).await {
        // Only a 3D printer: what PrusaSlicer slices for and OctoPrint drives (ours, O11: a laser
        // or another machine is 404, as an unknown one).
        Ok(Some(m)) if m.kind == maker_connect_protocol::MachineKind::Fdm => Ok(m),
        Ok(Some(_)) => Err(Box::new(not_found())),
        Ok(None) => Err(Box::new(not_found())),
        Err(error) => Err(Box::new(failed(error))),
    }
}

/// `GET /api/version` (`api/__init__.py:283-290`): `server` and `text` with the hub's build in
/// the place of OctoPrint's version (the owner, "6").
async fn version(
    State(store): State<Store>,
    Extension(Client(client)): Extension<Client>,
    Path(machine): Path<String>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    // Reserved field names in the address: 400 before anything else, as the API's routes go
    // through `UploadStorageFallbackHandler` (`server/__init__.py:2269-2287`, `tornado.py:333-340`).
    if reserved(query.keys()) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let access = match who(&store, &client, api_key(&query, &HashMap::new(), &headers)).await {
        Ok(access) => access,
        Err(refused) => return *refused,
    };
    if let Err(refused) = machine_of(&store, &access, &machine).await {
        return *refused;
    }
    no_caching(
        Json(json!({
            "server": crate::store::BUILD,
            "api": API_VERSION,
            "text": format!("OctoPrint {}", crate::store::BUILD),
        }))
        .into_response(),
        true,
    )
}

/// `valid_boolean_trues` (`settings/__init__.py:98`): `True, "true", "yes", "y", "1", 1`, any case.
fn is_true(value: &str) -> bool {
    matches!(
        value.to_ascii_lowercase().as_str(),
        "true" | "yes" | "y" | "1"
    )
}

/// `_STRIPPED_FILE_NAME_CHARS = ";|&?$*<>" + _UNPRINTABLE_ASCII` (`util/files.py:11-12`): the
/// ASCII characters not in Python's `string.printable`, 0x00-0x08, 0x0E-0x1F and 0x7F (tab, line
/// feed, VT, FF, CR and space are printable).
fn stripped(c: char) -> bool {
    ";|&?$*<>".contains(c) || matches!(c as u32, 0x00..=0x08 | 0x0e..=0x1f | 0x7f)
}

/// `sanitize_filename` (`util/files.py:35-77`): `/` or `\\` is an error, the stripped characters
/// go, then pathvalidate's `sanitize_filename` (`:70-75`, `sfn(stripped)`, see [`pathvalidate`]),
/// then `result.lstrip(".")` (`:77`).
fn sanitize_name(name: &str) -> Result<String, ()> {
    if name.contains('/') || name.contains('\\') {
        return Err(());
    }
    let kept: String = name.chars().filter(|c| !stripped(*c)).collect();
    Ok(pathvalidate::sanitize_filename(&kept)
        .trim_start_matches('.')
        .to_owned())
}

/// pathvalidate 3.3.1 (MIT, Tsuyoshi Hombashi; OctoPrint's `setup.py:63` `"pathvalidate>=3.2.1,<4"`),
/// `sanitize_filename(filename)` with every default, as OctoPrint calls it: platform universal
/// (`_common.py:131-132`), `max_len` 255 (`_filename.py:22`), the file system's encoding UTF-8
/// (`sys.getfilesystemencoding()`, `_base.py:66`; the hub's Linux and macOS), `replacement_text` "",
/// reserved names get a trailing `_` (`_base.py:171-172`), an empty result stays empty
/// (`_base.py:167-168`), no validation after.
mod pathvalidate {
    /// Python's `str.isspace` (`str.strip()` with no argument): Unicode White_Space plus 0x1C-0x1F.
    fn py_space(c: char) -> bool {
        c.is_whitespace() || matches!(c as u32, 0x1c..=0x1f)
    }

    /// `_is_not_null_string` / `is_null_string` (`_common.py:57-71`): empty once stripped.
    fn null(s: &str) -> bool {
        s.trim_matches(py_space).is_empty()
    }

    /// `BaseFile._INVALID_WIN_FILENAME_CHARS` (`_base.py:20-25`): the ASCII characters not in
    /// `string.printable` (`_common.py:74-78`), `/`, `:*?"<>|`, tab, LF, CR, VT, FF and `\\`; that
    /// is 0x00-0x1F, 0x7F and `/:*?"<>|\\`. The universal platform takes this set (`_filename.py:119-123`).
    fn invalid(c: char) -> bool {
        matches!(c as u32, 0x00..=0x1f | 0x7f) || "/:*?\"<>|\\".contains(c)
    }

    /// `FileNameValidator.reserved_keywords` for universal (`_filename.py:127-157`).
    fn reserved(upper: &str) -> bool {
        if matches!(upper, "CON" | "PRN" | "AUX" | "CLOCK$" | "NUL" | ":") {
            return true;
        }
        let Some(rest) = upper
            .strip_prefix("COM")
            .or_else(|| upper.strip_prefix("LPT"))
        else {
            return false;
        };
        let mut c = rest.chars();
        matches!(
            (c.next(), c.next()),
            (Some('0'..='9' | '¹' | '²' | '³'), None)
        )
    }

    /// `BaseValidator.__extract_root_name` (`_base.py:240-252`): the name before its first dot.
    fn root_name(path: &str) -> &str {
        if path == "." || path == ".." || path.starts_with("...") {
            return path;
        }
        // `re.match(r"([^\.]+)", os.path.basename(path))`; a file name has no `/` here.
        &path[..path.find('.').unwrap_or(path.len())]
    }

    /// `truncate_str` (`_common.py:159-163`): at most `max_bytes` of UTF-8, a cut character dropped.
    fn truncate(s: &str, max_bytes: usize) -> &str {
        let mut end = s.len().min(max_bytes);
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        &s[..end]
    }

    /// The first `ValidationError` `FileNameValidator.validate` raises (`_filename.py:177-211`) on a
    /// name already sanitized: no character of [`invalid`] is left, so neither the absolute path
    /// (`:213-225`, it needs `:`, `/` or `\\`), the too long (truncated) nor the invalid characters of
    /// `:227-247` can be raised; what is left, in its order:
    enum Raised {
        /// `validate_pathtype` (`_common.py:20-34`), `allow_whitespaces=False` on universal.
        NullName,
        /// `_validate_reserved_keywords` (`_base.py:217-231`): `reserved_name` is the root name.
        Reserved(String),
        /// `__validate_win_filename` (`_filename.py:249-274`): ends in a space or a dot, or starts
        /// with a space.
        InvalidCharacter,
    }

    fn validate(name: &str) -> Option<Raised> {
        if null(name) {
            return Some(Raised::NullName);
        }
        let root = root_name(name);
        // `for name in (root_name, base_name)`; the base name is the name itself.
        if [root, name].iter().any(|n| reserved(&n.to_uppercase())) {
            return Some(Raised::Reserved(root.to_owned()));
        }
        if name == "." || name == ".." {
            return None;
        }
        if name.ends_with([' ', '.']) || name.starts_with(' ') {
            return Some(Raised::InvalidCharacter);
        }
        None
    }

    /// `FileNameSanitizer.sanitize` (`_filename.py:68-117`).
    pub(super) fn sanitize_filename(value: &str) -> String {
        if null(value) {
            // `NULL_NAME` -> `NullValueHandler.return_null_string` (`handler.py:65-76`).
            return String::new();
        }
        let sanitized: String = value.chars().filter(|c| !invalid(*c)).collect();
        let mut sanitized = truncate(&sanitized, 255).to_owned();
        match validate(&sanitized) {
            Some(Raised::Reserved(reserved)) => {
                // `ReservedNameHandler.add_trailing_underscore` (`handler.py:110-125`), then
                // `re.sub(re.escape(reserved_name), replacement_word, sanitized_filename)`.
                if reserved != "." && reserved != ".." {
                    sanitized = sanitized.replace(&reserved, &format!("{reserved}_"));
                }
            }
            Some(Raised::InvalidCharacter) => {
                sanitized = sanitized
                    .trim_start_matches(' ')
                    .trim_end_matches(' ')
                    .to_owned();
                if sanitized != "." && sanitized != ".." {
                    sanitized = sanitized.trim_end_matches([' ', '.']).to_owned();
                }
            }
            Some(Raised::NullName) => sanitized = String::new(),
            None => {}
        }
        sanitized
    }
}

/// `LocalFileStorage.sanitize_path` (`filemanager/storage.py:1258-1282`): one leading `/`, or a
/// leading `./`, stripped (a path that is exactly `.` reads `path[1]` and fails, `:1269`); `..` and
/// `.` joined as they are, every other element sanitized (`:1274-1278`); then `realpath`, which
/// must stay inside the storage folder (`:1279-1281`). Only whether it is valid is kept: the hub
/// keeps files flat (ours, "a1"). The folder's own name is not known here, so a path that leaves the
/// storage and comes back into it by that name is refused (the audit's Not covered).
fn sanitize_path(path: &str) -> Result<(), ()> {
    let path = if let Some(rest) = path.strip_prefix('/') {
        rest
    } else if path.starts_with('.') {
        match path.as_bytes().get(1) {
            None => return Err(()),
            Some(b'/') => &path[2..],
            Some(_) => path,
        }
    } else {
        path
    };
    let mut depth: usize = 0;
    for element in path.split('/') {
        match element {
            ".." => depth = depth.checked_sub(1).ok_or(())?,
            "." => {}
            other => {
                // An element that sanitizes to nothing adds no folder (`os.path.join(p, "")`).
                if !sanitize_name(other)?.is_empty() {
                    depth += 1;
                }
            }
        }
    }
    Ok(())
}

/// `canonicalize` (`filemanager/storage.py:1230-1248`): a name with folders split into its
/// folder and its name.
fn canonicalize(name: &str) -> (String, String) {
    match name.rsplit_once('/') {
        Some((folder, last)) => (folder.to_owned(), last.to_owned()),
        None => (String::new(), name.to_owned()),
    }
}

/// `valid_file_type` with OctoPrint's own extension tree (`filemanager/__init__.py:28-32`,
/// `:194-197`): machine code, `gcode`, `gco`, `g`, `gc~`.
fn valid_file_type(name: &str) -> bool {
    let extension = std::path::Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    ["gcode", "gco", "g", "gc~"].contains(&extension.as_str())
}

/// `urlquote` as `files.py` uses it: everything but letters, digits, `_.-~` and `/` escaped.
pub(crate) fn urlquote(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'-' | b'~' | b'/' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// `url_for(..., _external=True)`: the address as the request reached the hub, the scheme from
/// `X-Forwarded-Proto` or `X-Scheme` (`server/util/flask.py:277-278`), else `http`.
fn external(headers: &HeaderMap) -> String {
    let scheme = headers
        .get("x-forwarded-proto")
        .or_else(|| headers.get("x-scheme"))
        .and_then(|v| v.to_str().ok())
        .unwrap_or("http");
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("localhost");
    format!("{scheme}://{host}")
}

/// A file's `refs` (`files.py:482-493`): its resource and its download.
fn refs(base: &str, machine: &str, path: &str) -> (String, String) {
    (
        format!("{base}{PREFIX}{machine}/api/files/local/{}", urlquote(path)),
        format!(
            "{base}{PREFIX}{machine}/downloads/files/local/{}",
            urlquote(path)
        ),
    )
}

/// The largest form field other than the file (ours, the owner, 2026-11-30): a request without a
/// key can not fill the hub's memory before it is refused. The file itself: as the hub's Files take one.
const FIELD_LIMIT: usize = 64 * 1024;

/// A form field's text, at most [`FIELD_LIMIT`] bytes; longer is 413 (ours).
async fn field_text(field: axum::extract::multipart::Field<'_>) -> Result<String, Box<Response>> {
    let mut field = field;
    let mut bytes = Vec::new();
    loop {
        match field.chunk().await {
            Ok(Some(chunk)) => {
                if bytes.len() + chunk.len() > FIELD_LIMIT {
                    return Err(Box::new(StatusCode::PAYLOAD_TOO_LARGE.into_response()));
                }
                bytes.extend_from_slice(&chunk);
            }
            Ok(None) => break,
            Err(_) => return Err(Box::new(StatusCode::BAD_REQUEST.into_response())),
        }
    }
    // A value that is not UTF-8 is read with replacement characters (ours; how Python decodes
    // it is outside the reference, Not covered).
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// `request.values.get(name)`: the address's arguments, then the form's.
fn value<'a>(
    query: &'a HashMap<String, String>,
    form: &'a HashMap<String, String>,
    name: &str,
) -> Option<&'a String> {
    query.get(name).or_else(|| form.get(name))
}

/// `if request.values.get(name):` as `files.py` tests it: only a non-empty value counts
/// (`:607-610`).
fn given<'a>(
    query: &'a HashMap<String, String>,
    form: &'a HashMap<String, String>,
    name: &str,
) -> Option<&'a String> {
    value(query, form, name).filter(|v| !v.is_empty())
}

/// `_has_reserved_field` (`server/util/tornado.py:713-731`): a name ending in one of the
/// handler's suffixes, `.name`, `.path`, `.content_type` or `.size` (`tornado.py:293-296`, with
/// `server.uploads.nameSuffix` and `pathSuffix` at their defaults, `schema/config/server.py:58-61`).
/// `_deny_reserved_fields` then raises `HTTPError(400)` (`tornado.py:706-711`); the body tornado
/// gives it is outside the reference (ours: none).
fn reserved<'a>(mut names: impl Iterator<Item = &'a String>) -> bool {
    names.any(|name| {
        [".name", ".path", ".content_type", ".size"]
            .iter()
            .any(|suffix| name.as_bytes().ends_with(suffix.as_bytes()))
    })
}

/// A part of the upload's form as `UploadStorageFallbackHandler` keeps it (`tornado.py:537-561`):
/// a file (it has a filename) in a temporary file, or a field's text.
enum Part {
    File {
        filename: String,
        path: std::path::PathBuf,
    },
    Data(String),
}

/// `POST /api/files/<target>` (`uploadGcodeFile`, `files.py:535-842`), the branch for an
/// uploaded file to `local`.
async fn upload(
    State(store): State<Store>,
    Extension(Client(client)): Extension<Client>,
    Path((machine, target)): Path<(String, String)>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
    multipart: Result<Multipart, axum::extract::multipart::MultipartRejection>,
) -> Response {
    // Reserved field names in the address: 400 before anything else, as the API's routes go
    // through `UploadStorageFallbackHandler` (`server/__init__.py:2269-2287`, `tornado.py:333-340`).
    if reserved(query.keys()) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    // Then the key, from the address or a header, before the form is read. OctoPrint reads the
    // form first and checks the key in Flask (`files.py:537`); ours checks it first and does not
    // look for a key in the form (ours, O12: nothing of a form is read for an unknown sender).
    let access = match who(&store, &client, api_key(&query, &HashMap::new(), &headers)).await {
        Ok(who) => who,
        Err(refused) => return *refused,
    };
    if let Err(refused) = member(&access) {
        return *refused;
    }
    let target_machine = match machine_of(&store, &access, &machine).await {
        Ok(m) => m,
        Err(refused) => return *refused,
    };
    // A Buddy printer prints binary G-code itself; OctoPrint's tree has no `.bgcode` (ours, O13;
    // owner, 2026-11-30: ".bgcode accepteren, de MINI kan daar direct wat mee").
    let bgcode = crate::files::machine_takes_bgcode(&target_machine);
    let Ok(mut multipart) = multipart else {
        // No form at all: no file (`:842`).
        return no_file();
    };
    // The whole form first, as `UploadStorageFallbackHandler` reads it before it hands the request
    // to Flask (`server/util/tornado.py:648-691`): a part with a filename is a file, streamed into
    // a temporary file `octoprint-file-upload-….tmp` (`server/__init__.py:2282-2283`,
    // `tornado.py:537-547`; the folder and the random part of the name are Python's `tempfile`,
    // outside the reference: ours, the system's temporary folder and `random_id`); any other part
    // is a field (`tornado.py:556-561`). A form axum can not read is 400 (ours: the parser is
    // axum's). Of a name given twice the last part counts (`self._parts[name] = part`,
    // `tornado.py:589-590`). The temporary files are removed when the request is done
    // (`on_finish`, `tornado.py:692-704`).
    let mut parts: HashMap<String, Part> = HashMap::new();
    let mut temporary: Vec<std::path::PathBuf> = Vec::new();
    let read: Result<(), Response> = async {
        use tokio::io::AsyncWriteExt;
        loop {
            let mut field = match multipart.next_field().await {
                Ok(Some(field)) => field,
                Ok(None) => return Ok(()),
                Err(_) => return Err(StatusCode::BAD_REQUEST.into_response()),
            };
            let name = field.name().unwrap_or_default().to_owned();
            // A part without a name is skipped (`tornado.py:480-482`). OctoPrint keeps `name=""`
            // as a part named empty (`tornado.py:473`, `:506`); ours skips it too, as multer gives
            // `name=` and `name=""` alike as an empty name (Not covered).
            if name.is_empty() {
                while let Ok(Some(_)) = field.chunk().await {}
                continue;
            }
            let Some(filename) = field.file_name().map(str::to_owned) else {
                let text = field_text(field).await.map_err(|r| *r)?;
                parts.insert(name, Part::Data(text));
                continue;
            };
            let path = std::env::temp_dir().join(format!(
                "octoprint-file-upload-{}.tmp",
                crate::store::random_id()
            ));
            let mut file = tokio::fs::File::create(&path)
                .await
                .map_err(crate::web::router::failed)?;
            temporary.push(path.clone());
            let mut size = 0u64;
            loop {
                match field.chunk().await {
                    Ok(Some(chunk)) => {
                        size += chunk.len() as u64;
                        // What the hub's Files take at most, with their answer (`files::keep`).
                        if size > crate::files::MAX_BYTES {
                            return Err((StatusCode::BAD_REQUEST, "not kept: larger than 1 GB")
                                .into_response());
                        }
                        file.write_all(&chunk)
                            .await
                            .map_err(crate::web::router::failed)?;
                    }
                    Ok(None) => break,
                    Err(_) => return Err(StatusCode::BAD_REQUEST.into_response()),
                }
            }
            file.flush().await.map_err(crate::web::router::failed)?;
            parts.insert(name, Part::File { filename, path });
        }
    }
    .await;
    // Reserved names among the parts: 400, checked again once the form is read
    // (`tornado.py:683`, `:715-731`).
    let read = match read {
        Ok(()) if reserved(parts.keys()) => Err(StatusCode::BAD_REQUEST.into_response()),
        read => read,
    };
    // The fields as `request.values` has them; `file.name` and `file.path` from the part named
    // `file` (`files.py:539-545`, `:549`; `tornado.py:616-622`).
    let mut form: HashMap<String, String> = HashMap::new();
    let mut upload: Option<(String, std::path::PathBuf)> = None;
    for (name, part) in parts {
        match part {
            Part::Data(text) => {
                form.insert(name, text);
            }
            Part::File { filename, path } if name == "file" => upload = Some((filename, path)),
            Part::File { .. } => {}
        }
    }
    let kept = match (read, upload) {
        (Err(refused), _) => Err(refused),
        // No file: `abort(400, …)` (`:841-842`).
        (Ok(()), None) => Err(no_file()),
        (Ok(()), Some((filename, path))) => keep_upload(
            &store, &access, &target, &query, &form, &filename, &path, bgcode,
        )
        .await
        .map_err(|r| *r),
    };
    for path in &temporary {
        let _ = tokio::fs::remove_file(path).await;
    }
    let (id, name) = match kept {
        Ok(kept) => kept,
        Err(refused) => return refused,
    };
    // `select` and `print` (`:581-590`); a print the hub does not start now is reported as
    // OctoPrint reports a dropped one (`:592-600`): `effectivePrint` false (ours, O1).
    let select_request = value(&query, &form, "select").is_some_and(|v| is_true(v));
    let print_request = value(&query, &form, "print").is_some_and(|v| is_true(v));
    let mut to_print = false;
    if print_request {
        // The log lines are ours: OctoPrint drops a print it can not start (`:592-600`).
        match crate::files::put_on_machine(&access, &store, &id, &machine, None, None).await {
            Ok(crate::files::Put::Started { .. }) => to_print = true,
            Ok(crate::files::Put::Queued { place, .. }) => {
                println!("octoprint upload: {name} queued on {machine} at {place}");
            }
            Ok(crate::files::Put::Loaded { .. }) => {
                println!("octoprint upload: {name} loaded on {machine}");
            }
            Err(refused) => {
                println!(
                    "octoprint upload: {name} kept, not printed on {machine} ({})",
                    refused.status()
                );
            }
        }
    }
    // The hub cannot select a file without printing it: selected only when it prints (ours, O8).
    let to_select = select_request && to_print;
    // `files.py:738-752`, `:781-791`: 201, the file, `done` (local: true), and `Location`.
    let base = external(&headers);
    let (resource, download) = refs(&base, &machine, &name);
    let mut response = (
        StatusCode::CREATED,
        Json(json!({
            "files": {
                "local": {
                    "name": name,
                    "path": name,
                    "origin": "local",
                    "refs": { "resource": resource, "download": download },
                }
            },
            "done": true,
            "effectiveSelect": to_select,
            "effectivePrint": to_print,
        })),
    )
        .into_response();
    if let Ok(value) = HeaderValue::from_str(&resource) {
        response.headers_mut().insert(header::LOCATION, value);
    }
    no_caching(response, false)
}

/// The upload, once the whole form is read: the target (`files.py:550-551`), its name and folder
/// (`:604-622`), its type (`storage.py:952-956`), then kept in the space's Files as one more file
/// (ours, "b1"). Its id and its name as kept, or the answer to give.
#[allow(clippy::too_many_arguments)]
async fn keep_upload(
    store: &Store,
    access: &Access,
    target: &str,
    query: &HashMap<String, String>,
    form: &HashMap<String, String>,
    filename: &str,
    temporary: &std::path::Path,
    bgcode: bool,
) -> Result<(String, String), Box<Response>> {
    // `target not in [LOCAL, SDCARD]: abort(404)`; `sdcard` too (ours, O7: the hub has no SD card
    // of OctoPrint's).
    if target != "local" {
        return Err(Box::new(not_found()));
    }
    // `canonicalize`, then `path` and `filename` when given, then both sanitized; invalid is 400.
    // The folder is checked, then not kept (ours, "a1").
    let (canon_path, canon_filename) = canonicalize(filename);
    let canon_path = given(query, form, "path").cloned().unwrap_or(canon_path);
    let canon_filename = given(query, form, "filename")
        .cloned()
        .unwrap_or(canon_filename);
    let future_filename = match (sanitize_path(&canon_path), sanitize_name(&canon_filename)) {
        (Ok(()), Ok(name)) => name,
        _ => {
            return Err(Box::new(api_error(
                StatusCode::BAD_REQUEST,
                "Can not upload file, invalid file name",
            )));
        }
    };
    // `add_file`: an unknown type is `abort(415, "Could not upload file, invalid type")`
    // (`filemanager/storage.py:952-956`, `files.py:1375-1381`).
    if !(valid_file_type(&future_filename)
        || bgcode && future_filename.to_ascii_lowercase().ends_with(".bgcode"))
    {
        return Err(Box::new(api_error(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "Could not upload file, invalid type",
        )));
    }
    let file = tokio::fs::File::open(temporary)
        .await
        .map_err(|e| Box::new(crate::web::router::failed(e)))?;
    let body = Body::from_stream(chunks(file));
    let (id, name, _) =
        crate::files::keep(store, access.space, &future_filename, body, false).await?;
    // It overwrites a file of its name on a printer's stick, as OctoPrint's upload does
    // (`files.py:701`, `allow_overwrite=True`; owner, 2026-11-30).
    store
        .file_overwrites(access.space, &id)
        .await
        .map_err(|e| Box::new(crate::web::router::failed(e)))?;
    Ok((id, name))
}

/// A file read as a stream of chunks, for [`crate::files::keep`].
fn chunks(
    file: tokio::fs::File,
) -> impl futures_util::Stream<Item = Result<axum::body::Bytes, std::io::Error>> {
    futures_util::stream::unfold(file, |mut file| async move {
        use tokio::io::AsyncReadExt;
        let mut buf = vec![0u8; 64 * 1024];
        match file.read(&mut buf).await {
            Ok(0) => None,
            Ok(n) => {
                buf.truncate(n);
                Some((Ok(axum::body::Bytes::from(buf)), file))
            }
            Err(e) => Some((Err(e), file)),
        }
    })
}

/// `abort(400, description="No file to upload and no folder to create")` (`files.py:842`).
fn no_file() -> Response {
    api_error(
        StatusCode::BAD_REQUEST,
        "No file to upload and no folder to create",
    )
}

/// `_validate` (`files.py:1416-1423`): the name as each of its parts sanitizes to.
fn validate(filename: &str) -> bool {
    filename
        .split('/')
        .map(sanitize_name)
        .collect::<Result<Vec<_>, _>>()
        .is_ok_and(|parts| parts.join("/") == filename)
}

/// The space's file by that name: the newest, as Files keeps several by one name (ours, "b1").
async fn file_named(
    store: &Store,
    space: i64,
    name: &str,
) -> Result<Option<crate::store::StoredFile>, Box<Response>> {
    store
        .files(space)
        .await
        // Only what OctoPrint's storage could hold: one of the space's files (not a copy on its
        // way to a printer, `incoming`), of a type its core extension tree knows.
        .map(|files| {
            files
                .into_iter()
                .find(|f| !f.incoming && f.name == name && valid_file_type(&f.name))
        })
        .map_err(|e| Box::new(failed(e)))
}

/// `GET /api/files/<target>/<filename>` (`readGcodeFile`, `files.py:260-290`): the file's entry
/// with the keys OctoPrint always gives and those the hub knows (`size`, `date`).
async fn read(
    State(store): State<Store>,
    Extension(Client(client)): Extension<Client>,
    Path((machine, target, filename)): Path<(String, String, String)>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    // Reserved field names in the address: 400 before anything else, as the API's routes go
    // through `UploadStorageFallbackHandler` (`server/__init__.py:2269-2287`, `tornado.py:333-340`).
    if reserved(query.keys()) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let access = match who(&store, &client, api_key(&query, &HashMap::new(), &headers)).await {
        Ok(access) => access,
        Err(refused) => return *refused,
    };
    if let Err(refused) = machine_of(&store, &access, &machine).await {
        return *refused;
    }
    if target != "local" || !validate(&filename) {
        return not_found();
    }
    let file = match file_named(&store, access.space, &filename).await {
        Ok(Some(file)) => file,
        Ok(None) => return not_found(),
        Err(refused) => return *refused,
    };
    let (resource, download) = refs(&external(&headers), &machine, &file.name);
    // `_list_folder` (`filemanager/storage.py:1690-1701`) and `analyse_recursively`
    // (`files.py:392, 482-493`).
    let entry = Json(json!({
        "name": file.name,
        "display": file.name,
        "path": file.name,
        "type": "machinecode",
        "typePath": ["machinecode", "gcode"],
        "origin": "local",
        "refs": { "resource": resource, "download": download },
        "size": file.size,
        "date": file.uploaded_at,
    }))
    .into_response();
    no_caching(entry, true)
}

/// `GET /downloads/files/local/<filename>` (`server/__init__.py:2107-2121`): the file as an
/// attachment, with `LargeResponseHandler`'s headers (`server/util/tornado.py`,
/// `set_extra_headers`).
async fn download(
    State(store): State<Store>,
    Extension(Client(client)): Extension<Client>,
    Path((machine, filename)): Path<(String, String)>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    let access = match who(&store, &client, api_key(&query, &HashMap::new(), &headers)).await {
        Ok(access) => access,
        Err(refused) => return *refused,
    };
    if let Err(refused) = member(&access) {
        return *refused;
    }
    if let Err(refused) = machine_of(&store, &access, &machine).await {
        return *refused;
    }
    // `no_hidden_files_validator` and `only_known_types_validator`: 404
    // (`server/__init__.py:1988-2001`).
    let base = filename.rsplit('/').next().unwrap_or(&filename);
    if base.starts_with('.') || !valid_file_type(base) {
        return not_found();
    }
    let file = match file_named(&store, access.space, &filename).await {
        Ok(Some(file)) => file,
        Ok(None) => return not_found(),
        Err(refused) => return *refused,
    };
    let bytes = match tokio::fs::read(store.file_path(&file.id)).await {
        Ok(bytes) => bytes,
        Err(_) => return not_found(),
    };
    let escaped = urlquote(&file.name);
    let mut response = (StatusCode::OK, bytes).into_response();
    let h = response.headers_mut();
    // `get_mime_type`: machine code is `text/plain` (`filemanager/__init__.py:29-31`).
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/plain"));
    if let Ok(value) = HeaderValue::from_str(&format!(
        "attachment; filename=\"{escaped}\"; filename*=UTF-8''{escaped}"
    )) {
        h.insert(header::CONTENT_DISPOSITION, value);
    }
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("max-age=0, must-revalidate, private"),
    );
    h.insert(header::EXPIRES, HeaderValue::from_static("-1"));
    if let Ok(value) = HeaderValue::from_str(&file.size.to_string()) {
        h.insert("x-original-content-length", value);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `get_api_key`'s order: the request's `apikey`, then `X-Api-Key`, then `Bearer`.
    #[test]
    fn the_key_as_octoprint_reads_it() {
        let mut headers = HeaderMap::new();
        headers.insert("x-api-key", "mct_header".parse().unwrap());
        headers.insert(header::AUTHORIZATION, "Bearer mct_bearer".parse().unwrap());
        let mut query = HashMap::new();
        assert_eq!(
            api_key(&query, &HashMap::new(), &headers).as_deref(),
            Some("mct_header")
        );
        query.insert("apikey".to_owned(), "mct_query".to_owned());
        assert_eq!(
            api_key(&query, &HashMap::new(), &headers).as_deref(),
            Some("mct_query")
        );
        let mut only_bearer = HeaderMap::new();
        only_bearer.insert(header::AUTHORIZATION, "Bearer mct_bearer".parse().unwrap());
        assert_eq!(
            api_key(&HashMap::new(), &HashMap::new(), &only_bearer).as_deref(),
            Some("mct_bearer")
        );
        let mut basic = HeaderMap::new();
        basic.insert(header::AUTHORIZATION, "Basic abc".parse().unwrap());
        assert_eq!(api_key(&HashMap::new(), &HashMap::new(), &basic), None);
    }

    /// OctoPrint 1.11.8's own functions on the same examples (`scripts/octoprint-upload-cases.py`
    /// writes what they give): ours gives the same.
    #[test]
    fn octoprint_itself_on_the_same_examples() {
        use serde_json::Value;
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src/octoprint_upload_cases.json");
        let cases: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let ok = |v: &Value| (v[0] == "ok").then(|| v[1].clone());
        for case in cases["api_key"].as_array().unwrap() {
            let (input, want) = (&case[0], &case[1]);
            let values: HashMap<String, String> =
                serde_json::from_value(input["values"].clone()).unwrap();
            let mut headers = HeaderMap::new();
            for (k, v) in input["headers"].as_object().unwrap() {
                headers.insert(
                    axum::http::HeaderName::from_bytes(k.as_bytes()).unwrap(),
                    v.as_str().unwrap().parse().unwrap(),
                );
            }
            let ours = api_key(&values, &HashMap::new(), &headers);
            assert_eq!(
                ours.map(Value::from).unwrap_or(Value::Null),
                ok(want).unwrap(),
                "{input}"
            );
        }
        for case in cases["is_true"].as_array().unwrap() {
            assert_eq!(
                is_true(case[0].as_str().unwrap()),
                case[1].as_bool().unwrap(),
                "{case}"
            );
        }
        for case in cases["valid_file_type"].as_array().unwrap() {
            let want = ok(&case[1]).and_then(|v| v.as_bool());
            assert_eq!(
                Some(valid_file_type(case[0].as_str().unwrap())),
                want,
                "{case}"
            );
        }
        for case in cases["sanitize_name"].as_array().unwrap() {
            let ours = sanitize_name(case[0].as_str().unwrap())
                .ok()
                .map(Value::from);
            assert_eq!(ours, ok(&case[1]), "{case}");
        }
        for case in cases["sanitize_path"].as_array().unwrap() {
            let ours = sanitize_path(case[0].as_str().unwrap()).is_ok();
            assert_eq!(ours, ok(&case[1]) == Some(Value::from(true)), "{case}");
        }
        for case in cases["canonicalize"].as_array().unwrap() {
            let (folder, name) = canonicalize(case[0].as_str().unwrap());
            assert_eq!(
                Some(serde_json::json!([folder, name])),
                ok(&case[1]),
                "{case}"
            );
        }
    }

    /// `valid_boolean_trues`, any case.
    #[test]
    fn what_counts_as_true() {
        for t in ["true", "True", "YES", "y", "1"] {
            assert!(is_true(t), "{t}");
        }
        for f in ["false", "0", "no", "", "on"] {
            assert!(!is_true(f), "{f}");
        }
    }

    /// `sanitize_filename`'s own part, `sanitize_path`, `_validate` and `valid_file_type`.
    #[test]
    fn names_and_paths_as_octoprint_checks_them() {
        assert_eq!(
            sanitize_name("a;b|c&d?e$f*g<h>i.gcode"),
            Ok("abcdefghi.gcode".into())
        );
        assert_eq!(sanitize_name("..hidden.gcode"), Ok("hidden.gcode".into()));
        assert_eq!(sanitize_name("a/b.gcode"), Err(()));
        assert_eq!(sanitize_name("a\\b.gcode"), Err(()));
        assert!(sanitize_path("").is_ok());
        assert!(sanitize_path("/parts/today").is_ok());
        assert!(sanitize_path("./parts").is_ok());
        assert!(sanitize_path("parts/../other").is_ok());
        assert!(sanitize_path("../outside").is_err());
        // `path[1]` on a lone "." (`storage.py:1269`); an element that sanitizes to nothing
        // adds no folder, so `<>/..` leaves the storage.
        assert!(sanitize_path(".").is_err());
        assert!(sanitize_path("<>/..").is_err());
        assert!(sanitize_path("a//b").is_ok());
        // OctoPrint strips 0x01; pathvalidate the tab (`_base.py:22`).
        assert_eq!(sanitize_name("a\tb\x01c.gcode"), Ok("abc.gcode".into()));
        assert!(validate("cube.gcode"));
        assert!(!validate("cu;be.gcode"));
        for ok in ["a.gcode", "A.GCO", "b.g", "c.gc~"] {
            assert!(valid_file_type(ok), "{ok}");
        }
        for no in ["a.bgcode", "a.stl", "a", "a.txt"] {
            assert!(!valid_file_type(no), "{no}");
        }
        assert_eq!(
            canonicalize("parts/cube.gcode"),
            ("parts".into(), "cube.gcode".into())
        );
        assert_eq!(urlquote("my part #1.gcode"), "my%20part%20%231.gcode");
    }
}

#[cfg(test)]
mod flow {
    use crate::access::Role;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    async fn call(
        app: &axum::Router,
        request: Request<Body>,
    ) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
        let response = app.clone().oneshot(request).await.unwrap();
        let (status, headers) = (response.status(), response.headers().clone());
        let body = response.into_body().collect().await.unwrap().to_bytes();
        (status, headers, body.to_vec())
    }

    /// A multipart body as PrusaSlicer's OctoPrint host sends it: `print`, `path`, then `file`
    /// (PrusaSlicer `src/slic3r/Utils/OctoPrint.cpp:491-493`).
    fn slicer_upload(
        machine: &str,
        key: &str,
        print: &str,
        name: &str,
        content: &str,
    ) -> Request<Body> {
        let b = "----slicer";
        let body = format!(
            "--{b}\r\nContent-Disposition: form-data; name=\"print\"\r\n\r\n{print}\r\n\
             --{b}\r\nContent-Disposition: form-data; name=\"path\"\r\n\r\n\r\n\
             --{b}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\n\
             Content-Type: application/octet-stream\r\n\r\n{content}\r\n--{b}--\r\n"
        );
        Request::post(format!("/octoprint/{machine}/api/files/local"))
            .header("host", "hub.local:8460")
            .header("x-api-key", key)
            .header("content-type", format!("multipart/form-data; boundary={b}"))
            .body(Body::from(body))
            .unwrap()
    }

    /// PrusaSlicer's way, as OctoPrint 1.11.8 answers it: the version with the key; a key
    /// missing or unknown is 403; an upload is 201 with the file, `done`, and whether it prints;
    /// "upload and print" puts it on the printer (now, or in its queue: ours); a guest may not
    /// send; no file 400, a `.bgcode` 201 on a MINI, an SD card 404; the file read back and downloaded.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_slicer_sends_a_job_as_to_octoprint(pool: sqlx::PgPool) {
        let temporary_files = || -> std::collections::BTreeSet<std::ffi::OsString> {
            std::fs::read_dir(std::env::temp_dir())
                .unwrap()
                .flatten()
                .map(|e| e.file_name())
                .filter(|n| n.to_string_lossy().starts_with("octoprint-file-upload-"))
                .collect()
        };
        let temporary_before = temporary_files();
        let store = crate::store::Store::for_test(&pool).await;
        let app = crate::app(store.clone());
        let owner = store.create_user("olga", "Olga", "x", false).await.unwrap();
        let (_, space) = store
            .create_organisation("Fablab", "Werkplaats", owner)
            .await
            .unwrap();
        let member = store
            .create_token(space, owner, "PrusaSlicer", Role::Member)
            .await
            .unwrap();
        let guest = store
            .create_token(space, owner, "Viewer", Role::Guest)
            .await
            .unwrap();
        let printer = store
            .add_virtual(space, crate::profiles::find("prusa/mini").unwrap())
            .await
            .unwrap();
        store
            .set_induction_required(space, &printer, false)
            .await
            .unwrap();
        let version = |key: Option<&str>| {
            let mut r = Request::get(format!("/octoprint/{printer}/api/version"));
            if let Some(key) = key {
                r = r.header("x-api-key", key);
            }
            r.body(Body::empty()).unwrap()
        };

        // `/api/version` (`api/__init__.py:283-290`), and 403 without or with a wrong key.
        let (status, _, body) = call(&app, version(Some(&member))).await;
        assert_eq!(status, StatusCode::OK);
        let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["api"], "0.1");
        assert!(v["text"].as_str().unwrap().starts_with("OctoPrint "));
        assert_eq!(call(&app, version(None)).await.0, StatusCode::FORBIDDEN);
        assert_eq!(
            call(&app, version(Some("mct_nonsense"))).await.0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            call(
                &app,
                Request::get("/octoprint/nosuchprinter/api/version")
                    .header("x-api-key", &member)
                    .body(Body::empty())
                    .unwrap()
            )
            .await
            .0,
            StatusCode::NOT_FOUND
        );

        // Upload and print: 201, the file, `done`, and whether it printed now.
        let (status, headers, body) = call(
            &app,
            slicer_upload(&printer, &member, "true", "cube.gcode", "G28\nG1 X10\n"),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::CREATED,
            "{}",
            String::from_utf8_lossy(&body)
        );
        let answer: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let local = &answer["files"]["local"];
        assert_eq!(
            (local["name"].as_str(), local["origin"].as_str()),
            (Some("cube.gcode"), Some("local"))
        );
        assert_eq!(answer["done"], true);
        let resource =
            format!("http://hub.local:8460/octoprint/{printer}/api/files/local/cube.gcode");
        assert_eq!(local["refs"]["resource"], resource.as_str());
        assert_eq!(headers["location"], resource.as_str());
        // It is on the printer: started now (effectivePrint true), or waiting in its queue.
        let started = answer["effectivePrint"].as_bool().unwrap();
        let active = store.active_job(space, &printer).await.unwrap();
        let queued = store.queue_of(space, &printer).await.unwrap();
        if started {
            assert_eq!(active.map(|j| j.file_name), Some("cube.gcode".to_owned()));
        } else {
            assert!(
                queued.iter().any(|q| q.file_name == "cube.gcode"),
                "in its queue"
            );
        }

        // Upload only: in Files, nothing more on the printer.
        let before = store.queue_of(space, &printer).await.unwrap().len();
        let (status, _, body) = call(
            &app,
            slicer_upload(&printer, &member, "false", "box.gcode", "G28\n"),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        let answer: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(answer["effectivePrint"], false);
        assert_eq!(store.queue_of(space, &printer).await.unwrap().len(), before);
        assert!(
            store
                .files(space)
                .await
                .unwrap()
                .iter()
                .any(|f| f.name == "box.gcode")
        );

        // Refused as OctoPrint refuses: a guest (403), an SD card (404). A `.bgcode` is taken for a
        // Buddy printer (O13); a Marlin's refusal is `files::takes_bgcode`'s test.
        assert_eq!(
            call(
                &app,
                slicer_upload(&printer, &guest, "false", "c.gcode", "G28\n")
            )
            .await
            .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            call(
                &app,
                slicer_upload(&printer, &member, "false", "c.bgcode", "x")
            )
            .await
            .0,
            StatusCode::CREATED,
            "a MINI prints binary G-code itself (O13)"
        );
        let mut sd = slicer_upload(&printer, &member, "false", "c.gcode", "G28\n");
        *sd.uri_mut() = format!("/octoprint/{printer}/api/files/sdcard")
            .parse()
            .unwrap();
        assert_eq!(call(&app, sd).await.0, StatusCode::NOT_FOUND);
        // No file: 400 "No file to upload and no folder to create".
        let empty = Request::post(format!("/octoprint/{printer}/api/files/local"))
            .header("x-api-key", &member)
            .header("content-type", "multipart/form-data; boundary=x")
            .body(Body::from(
                "--x\r\nContent-Disposition: form-data; name=\"print\"\r\n\r\ntrue\r\n--x--\r\n",
            ))
            .unwrap();
        let (status, _, body) = call(&app, empty).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        // `make_api_error`: `{"error": <description>}` (`server/util/flask.py:1771`).
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
            serde_json::json!({ "error": "No file to upload and no folder to create" })
        );

        // Read back (`readGcodeFile`) and downloaded (`downloads/files/local`).
        let (status, _, body) = call(
            &app,
            Request::get(format!("/octoprint/{printer}/api/files/local/box.gcode"))
                .header("x-api-key", &member)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let entry: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            (
                entry["type"].as_str(),
                entry["origin"].as_str(),
                entry["size"].as_u64()
            ),
            (Some("machinecode"), Some("local"), Some(4))
        );
        let (status, headers, body) = call(
            &app,
            Request::get(format!(
                "/octoprint/{printer}/downloads/files/local/box.gcode"
            ))
            .header("x-api-key", &member)
            .body(Body::empty())
            .unwrap(),
        )
        .await;
        assert_eq!((status, body.as_slice()), (StatusCode::OK, &b"G28\n"[..]));
        assert_eq!(
            headers["content-disposition"],
            "attachment; filename=\"box.gcode\"; filename*=UTF-8''box.gcode"
        );
        assert_eq!(headers["content-type"], "text/plain");
        // A guest's key reads the entry, but may not download (ours: member, 2026-11-30).
        let as_guest = |path: String| {
            Request::get(path)
                .header("x-api-key", &guest)
                .body(Body::empty())
                .unwrap()
        };
        assert_eq!(
            call(
                &app,
                as_guest(format!("/octoprint/{printer}/api/files/local/box.gcode"))
            )
            .await
            .0,
            StatusCode::OK
        );
        assert_eq!(
            call(
                &app,
                as_guest(format!(
                    "/octoprint/{printer}/downloads/files/local/box.gcode"
                ))
            )
            .await
            .0,
            StatusCode::FORBIDDEN
        );

        // No key at all: 403 before anything is read (`server/__init__.py:258-261`).
        let no_key = Request::post(format!("/octoprint/{printer}/api/files/local"))
            .header("content-type", "text/plain")
            .body(Body::from("x"))
            .unwrap();
        assert_eq!(call(&app, no_key).await.0, StatusCode::FORBIDDEN);
        // A `path` outside the storage, and a `filename` that is given: as OctoPrint checks them
        // (`files.py:604-622`); an empty `filename` does not count.
        let fields = |extra: &str, name: &str| {
            let b = "x";
            Request::post(format!("/octoprint/{printer}/api/files/local"))
                .header("x-api-key", &member)
                .header("content-type", format!("multipart/form-data; boundary={b}"))
                .body(Body::from(format!(
                    "{extra}--{b}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\n\r\nG28\n\r\n--{b}--\r\n"
                )))
                .unwrap()
        };
        let field = |n: &str, v: &str| {
            format!("--x\r\nContent-Disposition: form-data; name=\"{n}\"\r\n\r\n{v}\r\n")
        };
        assert_eq!(
            call(&app, fields(&field("path", "../outside"), "d.gcode"))
                .await
                .0,
            StatusCode::BAD_REQUEST
        );
        let (status, _, body) = call(&app, fields(&field("filename", ""), "e.gcode")).await;
        assert_eq!(status, StatusCode::CREATED);
        let answer: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(answer["files"]["local"]["name"], "e.gcode");
        let (_, _, body) = call(&app, fields(&field("filename", "renamed.gcode"), "f.gcode")).await;
        let answer: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(answer["files"]["local"]["name"], "renamed.gcode");
        // The whole form counts, wherever a field stands (read before the handler runs,
        // `tornado.py:648-691`): `filename` and `path` after the file too. Of a part given twice
        // the last counts (`tornado.py:589-590`), a file part too.
        let raw = |query: &str, parts: &str| {
            Request::post(format!("/octoprint/{printer}/api/files/local{query}"))
                .header("x-api-key", &member)
                .header("content-type", "multipart/form-data; boundary=x")
                .body(Body::from(format!("{parts}--x--\r\n")))
                .unwrap()
        };
        let file = |name: &str| {
            format!(
                "--x\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\n\r\nG28\n\r\n"
            )
        };
        let name_of = |body: &[u8]| -> String {
            let answer: serde_json::Value = serde_json::from_slice(body).unwrap();
            answer["files"]["local"]["name"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        let (status, _, body) = call(
            &app,
            raw(
                "",
                &format!("{}{}", file("h.gcode"), field("filename", "late.gcode")),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(name_of(&body), "late.gcode");
        assert_eq!(
            call(
                &app,
                raw(
                    "",
                    &format!("{}{}", file("i.gcode"), field("path", "../outside"))
                )
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );
        let (_, _, body) = call(
            &app,
            raw(
                "",
                &format!(
                    "{}{}{}",
                    field("filename", "first.gcode"),
                    file("j.gcode"),
                    field("filename", "second.gcode")
                ),
            ),
        )
        .await;
        assert_eq!(name_of(&body), "second.gcode");
        let (status, _, body) = call(
            &app,
            raw("", &format!("{}{}", file("one.gcode"), file("two.gcode"))),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(name_of(&body), "two.gcode");
        let kept = store.files(space).await.unwrap();
        assert!(kept.iter().any(|f| f.name == "two.gcode"));
        assert!(!kept.iter().any(|f| f.name == "one.gcode"));
        // Reserved names: 400, in the address before the key is looked at, in the form once
        // read (`tornado.py:333-340`, `:683`, `:706-731`); a part without a name is skipped
        // (`tornado.py:480-482`).
        assert_eq!(
            call(&app, raw("?x.path=1", &file("n.gcode"))).await.0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            call(
                &app,
                Request::get(format!("/octoprint/{printer}/api/version?a.size=1"))
                    .body(Body::empty())
                    .unwrap()
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            call(
                &app,
                raw(
                    "",
                    &format!("{}{}", file("o.gcode"), field("file.path", "/etc/x"))
                )
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );
        for reserved in ["file.name", "x.content_type", "y.size"] {
            assert_eq!(
                call(
                    &app,
                    raw("", &format!("{}{}", file("r.gcode"), field(reserved, "1")))
                )
                .await
                .0,
                StatusCode::BAD_REQUEST
            );
        }
        // `read` checks them too. The download has no such check in ours: in OctoPrint's route
        // list it is `LargeResponseHandler`'s (`server/__init__.py:2107-2109`), which does not
        // call `_deny_reserved_fields` (read from the list; tornado's routing is not run).
        let get = |path: String| {
            Request::get(path)
                .header("x-api-key", &member)
                .body(Body::empty())
                .unwrap()
        };
        assert_eq!(
            call(
                &app,
                get(format!(
                    "/octoprint/{printer}/api/files/local/box.gcode?x.path=1"
                ))
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            call(
                &app,
                get(format!(
                    "/octoprint/{printer}/downloads/files/local/box.gcode?x.path=1"
                ))
            )
            .await
            .0,
            StatusCode::OK
        );
        let nameless =
            "--x\r\nContent-Disposition: form-data; filename=\"p.gcode\"\r\n\r\nG28\n\r\n";
        let (status, _, body) =
            call(&app, raw("", &format!("{}{}", file("q.gcode"), nameless))).await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(name_of(&body), "q.gcode");
        // A file under another name is no upload, nor is a field named `file` after the file
        // (`files.py:549`, `:841-842`; `tornado.py:589-590`).
        let other = "--x\r\nContent-Disposition: form-data; name=\"upload\"; filename=\"l.gcode\"\r\n\r\nG28\n\r\n";
        assert_eq!(call(&app, raw("", other)).await.0, StatusCode::BAD_REQUEST);
        assert_eq!(
            call(
                &app,
                raw("", &format!("{}{}", file("m.gcode"), field("file", "text")))
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );
        // Before the key: a reserved name in the address is 400 even with an unknown key, on the
        // upload and on `read` (`tornado.py:333-340`); not counted as a wrong key either.
        let unknown = |r: Request<Body>| {
            let (mut parts, body) = r.into_parts();
            parts
                .headers
                .insert("x-api-key", "mct_unknown".parse().unwrap());
            Request::from_parts(parts, body)
        };
        assert_eq!(
            call(&app, unknown(raw("?x.name=1", &file("s.gcode"))))
                .await
                .0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            call(
                &app,
                unknown(get(format!(
                    "/octoprint/{printer}/api/files/local/box.gcode?x.name=1"
                )))
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );
        // A reserved name in the form with an unknown key: 403, the key first (ours, O12; OctoPrint
        // answers 400, `tornado.py:683`). This one counts as a wrong key.
        assert_eq!(
            call(
                &app,
                unknown(raw(
                    "",
                    &format!("{}{}", file("t.gcode"), field("x.path", "1"))
                ))
            )
            .await
            .0,
            StatusCode::FORBIDDEN
        );
        // `filename=""` is a file part (`filename is not None`, `tornado.py:537`).
        let (status, _, body) = call(
            &app,
            raw(
                "",
                &format!(
                    "--x\r\nContent-Disposition: form-data; name=\"file\"; filename=\"\"\r\n\r\nG28\n\r\n{}",
                    field("filename", "empty.gcode")
                ),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(name_of(&body), "empty.gcode");
        // A part with `name=""` next to the file: the upload still works and that part keeps no
        // file. (OctoPrint keeps it as a part named empty, not `file`, so it keeps no file either;
        // this does not tell skipped from kept.)
        let empty_name = "--x\r\nContent-Disposition: form-data; name=\"\"; filename=\"u.gcode\"\r\n\r\nG28\n\r\n";
        let (status, _, body) =
            call(&app, raw("", &format!("{}{}", file("v.gcode"), empty_name))).await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(name_of(&body), "v.gcode");
        // None of the refused uploads, and no file for the part without a name, was kept.
        let kept = store.files(space).await.unwrap();
        for refused in [
            "i.gcode", "l.gcode", "m.gcode", "n.gcode", "o.gcode", "p.gcode", "r.gcode", "s.gcode",
            "t.gcode", "u.gcode",
        ] {
            assert!(
                !kept.iter().any(|f| f.name == refused),
                "{refused} was kept"
            );
        }
        // A form field larger than the limit: 413 (ours).
        let big = "a".repeat(super::FIELD_LIMIT + 1);
        assert_eq!(
            call(&app, fields(&field("path", &big), "g.gcode")).await.0,
            StatusCode::PAYLOAD_TOO_LARGE
        );
        // The key from the address and as Bearer (`get_api_key`); a guest may ask the version
        // (O9); a laser is no OctoPrint printer here (O11).
        let asked = |path: String, header: Option<(&str, String)>| {
            let mut r = Request::get(path);
            if let Some((name, value)) = header {
                r = r.header(name, value);
            }
            r.body(Body::empty()).unwrap()
        };
        assert_eq!(
            call(
                &app,
                asked(
                    format!("/octoprint/{printer}/api/version?apikey={member}"),
                    None
                )
            )
            .await
            .0,
            StatusCode::OK
        );
        assert_eq!(
            call(
                &app,
                asked(
                    format!("/octoprint/{printer}/api/version"),
                    Some(("authorization", format!("Bearer {member}")))
                )
            )
            .await
            .0,
            StatusCode::OK
        );
        assert_eq!(
            call(
                &app,
                asked(
                    format!("/octoprint/{printer}/api/version"),
                    Some(("x-api-key", guest.clone()))
                )
            )
            .await
            .0,
            StatusCode::OK
        );
        let laser = store
            .add_virtual(space, crate::profiles::find("ortur/lm2-pro-s2").unwrap())
            .await
            .unwrap();
        assert_eq!(
            call(
                &app,
                asked(
                    format!("/octoprint/{laser}/api/version"),
                    Some(("x-api-key", member.clone()))
                )
            )
            .await
            .0,
            StatusCode::NOT_FOUND
        );
        // An upload name with a folder that leaves the storage: 400 (`files.py:604-622`).
        assert_eq!(
            call(
                &app,
                slicer_upload(&printer, &member, "false", "../x.gcode", "G28\n")
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );
        // A printer with someone waiting in its queue: the print waits behind it (O1),
        // `effectivePrint` false, and `select` with it false too (O8).
        let waiting = store
            .files(space)
            .await
            .unwrap()
            .into_iter()
            .find(|f| f.name == "box.gcode")
            .unwrap();
        store
            .queue_add(space, &printer, &waiting, None)
            .await
            .unwrap();
        let before = store.queue_of(space, &printer).await.unwrap().len();
        let mut queued = slicer_upload(&printer, &member, "true", "late.gcode", "G28\n");
        *queued.uri_mut() = format!("/octoprint/{printer}/api/files/local?select=true")
            .parse()
            .unwrap();
        let (status, _, body) = call(&app, queued).await;
        assert_eq!(status, StatusCode::CREATED);
        let answer: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            (
                answer["effectivePrint"].as_bool(),
                answer["effectiveSelect"].as_bool()
            ),
            (Some(false), Some(false))
        );
        let after = store.queue_of(space, &printer).await.unwrap();
        assert_eq!(after.len(), before + 1);
        assert_eq!(
            after.last().map(|q| q.file_name.as_str()),
            Some("late.gcode")
        );
        // A print the hub refuses (the printer needs an introduction now): the file is kept,
        // `effectivePrint` false, nothing more in its queue.
        store
            .set_induction_required(space, &printer, true)
            .await
            .unwrap();
        let (status, _, body) = call(
            &app,
            slicer_upload(&printer, &member, "true", "refused.gcode", "G28\n"),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        let answer: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(answer["effectivePrint"], false);
        assert_eq!(
            store.queue_of(space, &printer).await.unwrap().len(),
            before + 1
        );
        assert!(
            store
                .files(space)
                .await
                .unwrap()
                .iter()
                .any(|f| f.name == "refused.gcode")
        );
        store
            .set_induction_required(space, &printer, false)
            .await
            .unwrap();

        // Unknown keys from one address: refused for a while after the sign-in's limit (ours);
        // two were tried above already (`mct_nonsense` and the reserved name in the form). The
        // reserved names in the address with an unknown key were not counted: else the limit
        // would come earlier than this loop expects.
        for _ in 2..crate::auth::PER_ADDRESS {
            assert_eq!(
                call(&app, version(Some("mct_wrong"))).await.0,
                StatusCode::FORBIDDEN
            );
        }
        assert_eq!(
            call(&app, version(Some("mct_wrong"))).await.0,
            StatusCode::TOO_MANY_REQUESTS
        );
        // No temporary file of the uploads above is left (`on_finish`, `tornado.py:692-704`).
        // This shows none is left, not that one was made; it reads the system's temporary folder,
        // so it assumes no other run of this test at the same time.
        assert!(temporary_files().is_subset(&temporary_before));
    }
}
