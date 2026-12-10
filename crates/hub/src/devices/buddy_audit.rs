//! HS15: the proof for `docs/audits/buddy.md` (the hub, in the place of Prusa Connect's server, against
//! Prusa-Firmware-Buddy 9.1.0, `reference/buddy-9.1.0/src/connect`, as built for the MINI).
//!
//! Buddy's C++ is not built or run here (it needs the whole firmware); what stands in for it:
//!
//! - `buddy_takes` is a port of Buddy 9.1.0's `Command::parse_json_command` (`command.cpp:124-474`)
//!   as the MINI is built (`WEBSOCKET` on, `ProjectOptions.cmake:849-852`; no tool mapping, MMU,
//!   chamber or side LEDs): the same events in the same order (the body is read as ordered pairs,
//!   not as a map), the same depth, key and type tests, the same table of command names and
//!   expected arguments, the same 60-token limit of `MAX_TOKENS`, the same 512-byte answer buffer
//!   (`connect.cpp:198`). With `WEBSOCKET` there is no `START_ENCRYPTED_DOWNLOAD` and no `port`,
//!   `key` or `iv` (`command.cpp:208-210`, `:419-422`, `:435-440`); a path longer than
//!   `max_hybrid_path_length` (103 + 167 bytes, `include/buddy/filename_defs.hpp:7`, `:33`, `:49`)
//!   is refused (`PATH_ARG`, `command.cpp:228-239`). Without tool mapping, enclosure, chamber and
//!   nozzle `SET_VALUE` arguments: the hub sends none of them (audit rows say "not used by the
//!   hub").
//! - The events below are written the way `render.cpp` `render_msg` writes them (key order,
//!   nesting, types, taken line by line); they are written by reading the serializer, not
//!   produced by it.
//!
//! Every test cites the reference line it stands for. A row of the audit is "identical" only
//! for what these tests show.

use crate::store::CommandState;
use axum::{
    Router,
    body::Body,
    http::{HeaderMap, Request, StatusCode},
};
use http_body_util::BodyExt;
use serde::de::{MapAccess, Visitor};
use serde_json::{Value, json};
use tower::ServiceExt;

// ---- the port of Buddy's command parser (command.cpp) ------------------------------------

/// The MINI is built with `WEBSOCKET` (`ProjectOptions.cmake:849-852`).
const WEBSOCKET: bool = true;
/// In `command.cpp`'s table only `#if !WEBSOCKET()` (`:208-210`).
const NOT_WITH_WEBSOCKET: &[&str] = &["START_ENCRYPTED_DOWNLOAD"];
/// `filename_defs::max_hybrid_path_length`: `max_sfn_path_length` 103 + `max_filename_length`
/// (`MAX_FILENAME_LENGTH` 167) (`include/buddy/filename_defs.hpp:7`, `:33`, `:49`).
const MAX_HYBRID_PATH_LENGTH: usize = 103 + 167;
/// `BORROW_BUF_SIZE` (`src/common/shared_buffer.hpp:85`): max(512, 271 + 168).
const BORROW_BUF_SIZE: usize = 512;

const ARG_JOB_ID: u32 = 1 << 0;
const ARG_PATH: u32 = 1 << 1;
const ARG_TOKEN: u32 = 1 << 2;
const ARG_KEY: u32 = 1 << 3;
const ARG_IV: u32 = 1 << 4;
const ARG_ORIG_SIZE: u32 = 1 << 5;
const ARG_DIALOG_ID: u32 = 1 << 6;
const ARG_RESPONSE: u32 = 1 << 7;
const ARG_SET_VALUE: u32 = 1 << 8;
const ARG_ID: u32 = 1 << 9;
const ARG_TEAM_ID: u32 = 1 << 10;
const ARG_HASH: u32 = 1 << 11;

/// command.cpp:170-209: the name, the type it becomes and the arguments it must have seen.
const TABLE: &[(&str, &str, u32)] = &[
    ("SEND_INFO", "SendInfo", 0),
    ("SEND_JOB_INFO", "SendJobInfo", ARG_JOB_ID),
    ("SEND_FILE_INFO", "SendFileInfo", ARG_PATH),
    ("SEND_TRANSFER_INFO", "SendTransferInfo", 0),
    ("PAUSE_PRINT", "PausePrint", 0),
    ("STOP_PRINT", "StopPrint", 0),
    ("RESUME_PRINT", "ResumePrint", 0),
    ("START_PRINT", "StartPrint", ARG_PATH),
    ("SET_PRINTER_READY", "SetPrinterReady", 0),
    ("CANCEL_PRINTER_READY", "CancelPrinterReady", 0),
    ("SET_IDLE", "SetPrinterIdle", 0),
    ("DELETE_FILE", "DeleteFile", ARG_PATH),
    ("DELETE_FOLDER", "DeleteFolder", ARG_PATH),
    ("CREATE_FOLDER", "CreateFolder", ARG_PATH),
    ("STOP_TRANSFER", "StopTransfer", 0),
    ("SET_TOKEN", "SetToken", ARG_TOKEN),
    ("RESET_PRINTER", "ResetPrinter", 0),
    ("RESET", "ResetPrinter", 0),
    ("SEND_STATE_INFO", "SendStateInfo", 0),
    (
        "DIALOG_ACTION",
        "DialogAction",
        ARG_DIALOG_ID | ARG_RESPONSE,
    ),
    ("SET_VALUE", "SetValue", ARG_SET_VALUE),
    ("CANCEL_OBJECT", "CancelObject", ARG_ID),
    ("UNCANCEL_OBJECT", "UncancelObject", ARG_ID),
    (
        "START_INLINE_DOWNLOAD",
        "StartInlineDownload",
        ARG_PATH | ARG_ORIG_SIZE | ARG_TEAM_ID | ARG_HASH,
    ),
    (
        "START_CONNECT_DOWNLOAD",
        "StartInlineDownload",
        ARG_PATH | ARG_ORIG_SIZE | ARG_TEAM_ID | ARG_HASH,
    ),
    (
        "START_ENCRYPTED_DOWNLOAD",
        "StartEncryptedDownload",
        ARG_PATH | ARG_KEY | ARG_IV | ARG_ORIG_SIZE,
    ),
];

/// general_response.cpp:11-60: the names `from_str` knows (Buddy 9.1.0), exactly as written there.
pub const RESPONSES: &[&str] = &[
    "Abort",
    "Abort_invalidate_test",
    "Adjust",
    "All",
    "Always",
    "Back",
    "Calibrate",
    "Cancel",
    "Help",
    "Change",
    "Continue",
    "Cooldown",
    "Details",
    "Disable",
    "Done",
    "Finish",
    "FS_disable",
    "Ignore",
    "Left",
    "Load",
    "MMU_disable",
    "Never",
    "Next",
    "No",
    "NotNow",
    "Ok",
    "Pause",
    "Print",
    "Purge_more",
    "Quit",
    "Reheat",
    "Replace",
    "Remap",
    "Remove",
    "Restart",
    "Resume",
    "Retry",
    "Right",
    "Skip",
    "Slowly",
    "SpoolJoin",
    "Stop",
    "Unload",
    "Yes",
    "Heatup",
    "Postpone5Days",
    "Docks4",
    "Docks8",
    "Other",
    "Empty",
];

/// What Buddy makes of a command (`CommandData`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Taken {
    /// The type: `SendFileInfo`, `StartPrint`, ... `UnknownCommand` and `BrokenCommand`.
    pub kind: String,
    /// `BrokenCommand`'s reason.
    pub broken: Option<String>,
    pub path: Option<String>,
    pub job_id: Option<u16>,
    pub dialog_id: Option<u32>,
    pub button: Option<String>,
    pub key: Option<[u8; 16]>,
    pub iv: Option<[u8; 16]>,
    pub orig_size: Option<u32>,
    pub port: Option<u16>,
    pub team_id: Option<u64>,
    /// `char hash[HASH_BUFF]`, 29 with its end (`command.hpp:73-74`).
    pub hash: Option<String>,
    /// `CancelObject::id` / `UncancelObject::id`, `uint16_t` (`command.hpp:132-137`).
    pub id: Option<u16>,
}

impl Taken {
    fn broken(reason: &str) -> Taken {
        Taken {
            kind: "BrokenCommand".into(),
            broken: Some(reason.into()),
            ..Taken::default()
        }
    }
}

/// The pairs of a JSON object in the order they stand in the text (jsmn gives events in that
/// order, and `command.cpp:163` only sees arguments after the command's name).
struct Ordered(Vec<(String, Value)>);

impl<'de> serde::Deserialize<'de> for Ordered {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Ordered;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Ordered, A::Error> {
                let mut pairs = Vec::new();
                while let Some(pair) = map.next_entry::<String, Value>()? {
                    pairs.push(pair);
                }
                Ok(Ordered(pairs))
            }
        }
        d.deserialize_map(V)
    }
}

/// How many tokens jsmn counts: every object, array, key, string and primitive is one.
fn tokens(value: &Value) -> usize {
    match value {
        Value::Object(map) => 1 + map.values().map(|v| 1 + tokens(v)).sum::<usize>(),
        Value::Array(items) => 1 + items.iter().map(tokens).sum::<usize>(),
        _ => 1,
    }
}

/// `convert_num<uint..>`: the text of a number as a whole number that fits.
fn whole(value: &Value, max: u64) -> Option<u64> {
    value.as_u64().filter(|n| *n <= max)
}

/// `decode_hex` (command.cpp:67-79): exactly 2 * 16 hex digits.
fn hex16(text: &str) -> Option<[u8; 16]> {
    if text.len() != 32 {
        return None;
    }
    let mut out = [0u8; 16];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(text.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(out)
}

/// `Command::parse_json_command` for what the hub can send.
pub fn buddy_takes(body: &str) -> Taken {
    // connect.cpp:198: the answer's body is read into 512 bytes.
    if body.len() > 512 {
        return Taken::broken("body over 512 bytes");
    }
    // command.cpp:55, :134: 60 tokens; more is a jsmn error, "Error parsing JSON" (:466).
    let Ok(Ordered(top)) = serde_json::from_str::<Ordered>(body) else {
        return Taken::broken("Error parsing JSON");
    };
    if 1 + top.iter().map(|(_, v)| 1 + tokens(v)).sum::<usize>() > 60 {
        return Taken::broken("Error parsing JSON");
    }
    let mut data = Taken {
        kind: "UnknownCommand".into(),
        ..Taken::default()
    };
    let mut expected = 0u32;
    let mut seen = 0u32;
    let mut buffer_available = true;
    for (key, value) in &top {
        // command.cpp:163: depth 1, a string, key "command".
        if key == "command"
            && let Some(name) = value.as_str()
        {
            if let Some((_, kind, exp)) = TABLE
                .iter()
                .filter(|(n, _, _)| !(WEBSOCKET && NOT_WITH_WEBSOCKET.contains(n)))
                .find(|(n, _, _)| *n == name)
            {
                data = Taken {
                    kind: (*kind).into(),
                    ..Taken::default()
                };
                expected = *exp;
            }
            continue;
        }
        // command.cpp:290: depth 1, an object, key "kwargs"; its children are depth 2.
        if key != "kwargs" {
            continue;
        }
        let Some(kwargs) = value.as_object() else {
            continue;
        };
        // Order of the text again (an object read into a map is sorted or not; the pairs are
        // re-read from the body to keep the order).
        let ordered: Vec<(String, Value)> =
            serde_json::from_str::<Ordered>(&serde_json::to_string(value).unwrap_or_default())
                .map(|o| o.0)
                .unwrap_or_default();
        assert_eq!(ordered.len(), kwargs.len());
        for (name, v) in ordered {
            let is_string = v.is_string();
            let primitive = !(v.is_object() || v.is_array() || is_string);
            let kind = data.kind.clone();
            match name.as_str() {
                // :274
                "job_id" if primitive => {
                    if kind == "SendJobInfo"
                        && let Some(n) = whole(&v, u16::MAX as u64)
                    {
                        data.job_id = Some(n as u16);
                        seen |= ARG_JOB_ID;
                    }
                }
                // :276 and :228-239 (PATH_ARG): only the first path takes the buffer; one
                // longer than `max_hybrid_path_length` (counted as `min(size + 1, buff.size())
                // - 1`) breaks the command.
                "path" | "path_sfn" if is_string => {
                    let len = (v.as_str().unwrap_or("").len() + 1).min(BORROW_BUF_SIZE);
                    if matches!(
                        kind.as_str(),
                        "SendFileInfo"
                            | "StartPrint"
                            | "DeleteFile"
                            | "DeleteFolder"
                            | "CreateFolder"
                            | "StartEncryptedDownload"
                            | "StartInlineDownload"
                    ) && buffer_available
                        && len - 1 > MAX_HYBRID_PATH_LENGTH
                    {
                        data = Taken::broken("Path too long");
                    } else if matches!(
                        kind.as_str(),
                        "SendFileInfo"
                            | "StartPrint"
                            | "DeleteFile"
                            | "DeleteFolder"
                            | "CreateFolder"
                            | "StartEncryptedDownload"
                            | "StartInlineDownload"
                    ) && buffer_available
                    {
                        data.path = v.as_str().map(str::to_owned);
                        buffer_available = false;
                        seen |= ARG_PATH;
                    }
                }
                // :328
                "button" if is_string => {
                    if kind == "DialogAction" {
                        seen |= ARG_RESPONSE;
                        let name = v.as_str().unwrap_or("");
                        if RESPONSES.contains(&name) {
                            data.button = Some(name.to_owned());
                        } else {
                            data = Taken::broken("Invalid button");
                        }
                    }
                }
                // :388-:387
                "port" if primitive && !WEBSOCKET => {
                    if kind == "StartEncryptedDownload" {
                        data.port = whole(&v, u16::MAX as u64).map(|n| n as u16);
                    }
                }
                "orig_size" if primitive => {
                    if matches!(
                        kind.as_str(),
                        "StartEncryptedDownload" | "StartInlineDownload"
                    ) && let Some(n) = whole(&v, u32::MAX as u64)
                    {
                        data.orig_size = Some(n as u32);
                        seen |= ARG_ORIG_SIZE;
                    }
                }
                // :428-429 (INT_ARG, `uint64_t`)
                "team_id" if primitive => {
                    if kind == "StartInlineDownload"
                        && let Some(n) = whole(&v, u64::MAX)
                    {
                        data.team_id = Some(n);
                        seen |= ARG_TEAM_ID;
                    }
                }
                // :430-434: `copy_string_value` (:43-45), a `StringBuilder` over the 29 bytes:
                // what does not fit is cut, back to the start of a UTF-8 character
                // (`utils/string_builder.cpp:86-99`, `finalize_append` :45-57).
                "hash" if is_string => {
                    if kind == "StartInlineDownload" {
                        let text = v.as_str().unwrap_or("");
                        let b = text.as_bytes();
                        let mut keep = b.len();
                        if keep >= 29 {
                            keep = 28;
                            while keep > 0 && b[keep] & 0xC0 == 0x80 {
                                keep -= 1;
                            }
                        }
                        data.hash = Some(text[..keep].to_owned());
                        seen |= ARG_HASH;
                    }
                }
                // :401-:399 (HEX_ARG)
                "key" if is_string && !WEBSOCKET => {
                    if kind == "StartEncryptedDownload"
                        && let Some(k) = hex16(v.as_str().unwrap_or(""))
                    {
                        data.key = Some(k);
                        seen |= ARG_KEY;
                    }
                }
                "iv" if is_string && !WEBSOCKET => {
                    if kind == "StartEncryptedDownload"
                        && let Some(k) = hex16(v.as_str().unwrap_or(""))
                    {
                        data.iv = Some(k);
                        seen |= ARG_IV;
                    }
                }
                // :405
                "dialog_id" if primitive => {
                    if kind == "DialogAction"
                        && let Some(n) = whole(&v, u32::MAX as u64)
                    {
                        data.dialog_id = Some(n as u32);
                        seen |= ARG_DIALOG_ID;
                    }
                }
                // :443-445 (INT_ARG, `uint16_t`, for CancelObject and UncancelObject)
                "id" if primitive => {
                    if matches!(kind.as_str(), "CancelObject" | "UncancelObject")
                        && let Some(n) = whole(&v, u16::MAX as u64)
                    {
                        data.id = Some(n as u16);
                        seen |= ARG_ID;
                    }
                }
                _ => {}
            }
        }
    }
    // :425
    if expected & !seen != 0 {
        return Taken::broken("Missing or broken parameters");
    }
    data
}

// ---- the harness: a MINI on Prusa Connect, as the existing flow tests set one up -----------

struct Mini {
    app: Router,
    store: crate::Store,
    token: String,
    id: String,
    space: i64,
}

impl Mini {
    async fn new(pool: &sqlx::PgPool) -> Mini {
        let store = crate::Store::for_test(pool).await;
        let app = crate::auth::signed_in_app(store.clone()).await;
        let (space, id, token) = store
            .add_test_machine("prusa/mini", Some("prusa-connect"))
            .await;
        crate::auth::tester_may_operate(&store, &id).await;
        Mini {
            app,
            store,
            token,
            id,
            space,
        }
    }

    async fn call(&self, request: Request<Body>) -> (StatusCode, HeaderMap, Vec<u8>) {
        let response = self.app.clone().oneshot(request).await.unwrap();
        let (status, headers) = (response.status(), response.headers().clone());
        let body = response.into_body().collect().await.unwrap().to_bytes();
        (status, headers, body.to_vec())
    }

    /// A telemetry report as `render.cpp` writes the short one (state only, as `state` is the
    /// last field it always writes, render.cpp:307), and the answer.
    async fn report(&self, body: &str) -> (StatusCode, HeaderMap, Vec<u8>) {
        self.call(
            Request::post("/p/telemetry")
                .header("Token", &self.token)
                .header("Fingerprint", "abc")
                .body(Body::from(body.to_owned()))
                .unwrap(),
        )
        .await
    }

    async fn event(&self, body: Value) -> StatusCode {
        self.call(
            Request::post("/p/events")
                .header("Token", &self.token)
                .header("Fingerprint", "abc")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .0
    }

    async fn form(&self, path: String, form: &str) -> StatusCode {
        self.call(
            Request::post(path)
                .header("content-type", "application/x-www-form-urlencoded")
                .header("x-requested-with", "fetch")
                .body(Body::from(form.to_owned()))
                .unwrap(),
        )
        .await
        .0
    }

    /// The next command in the answer to a telemetry report, as `connect.cpp` reads it:
    /// status 200, a `Command-Id` of decimal digits that fits 32 bits, a content type
    /// (`resp_parser.cpp:42-50`), a body Buddy can hold (512 bytes). Returns the id, the
    /// content type and the body.
    async fn gets(&self, state: &str) -> (u32, String, String) {
        let (status, headers, body) = self.report(&format!(r#"{{"state":"{state}"}}"#)).await;
        assert_eq!(status, StatusCode::OK, "a command was expected");
        let id: u32 = headers["command-id"].to_str().unwrap().parse().unwrap();
        let content_type = headers["content-type"].to_str().unwrap().to_owned();
        assert!(body.len() <= 512, "connect.cpp:203");
        (id, content_type, String::from_utf8(body).unwrap())
    }

    /// A JSON command, read as Buddy reads it.
    async fn takes(&self, state: &str) -> (u32, Taken, Value) {
        let (id, content_type, body) = self.gets(state).await;
        assert_eq!(content_type, "application/json");
        (id, buddy_takes(&body), serde_json::from_str(&body).unwrap())
    }

    /// The next command past the hub's look at the stick (owner, 2026-11-24, B5): a
    /// SEND_FILE_INFO is answered as Buddy answers it (FILE_INFO, render.cpp:667-699; an empty
    /// folder for the stick's root).
    async fn takes_past_the_look(&self, state: &str) -> (u32, Taken, Value) {
        loop {
            let (id, command, raw) = self.takes(state).await;
            if raw["command"] != "SEND_FILE_INFO" {
                return (id, command, raw);
            }
            let path = raw["kwargs"]["path"].as_str().unwrap_or("").to_owned();
            let data = if path == "/usb" {
                json!({"path": path, "type": "FOLDER", "read_only": false, "children": []})
            } else {
                json!({"path": path, "type": "PRINT_FILE", "read_only": false, "size": 1})
            };
            assert_eq!(
                self.event(
                    json!({"event": "FILE_INFO", "command_id": id, "state": state, "data": data})
                )
                .await,
                StatusCode::NO_CONTENT
            );
        }
    }

    /// Buddy's FINISHED for it (planner.cpp:709), so that the next one may go.
    async fn finished(&self, id: u32) {
        assert_eq!(
            self.event(json!({"state": "IDLE", "command_id": id, "event": "FINISHED"}))
                .await,
            StatusCode::NO_CONTENT
        );
    }

    async fn command_state(&self, id: u32) -> CommandState {
        let m = self
            .store
            .machine(self.space, &self.id)
            .await
            .unwrap()
            .unwrap();
        m.commands.iter().find(|c| c.id == id).unwrap().state
    }
}

fn taken(kind: &str) -> Taken {
    Taken {
        kind: kind.into(),
        ..Taken::default()
    }
}

// ---- tests ------------------------------------------------------------------------------

/// The port agrees with `command.cpp` on its own cases: what it refuses and why.
#[test]
fn the_port_refuses_what_command_cpp_refuses() {
    // Buddy 9.1.0 on the MINI (WEBSOCKET): no START_ENCRYPTED_DOWNLOAD (:208-210), and a path
    // over `max_hybrid_path_length` (270 bytes) breaks the command (:228-239), which the end
    // check then names "Missing or broken parameters" (:461-462).
    assert_eq!(
        buddy_takes(r#"{"command":"START_ENCRYPTED_DOWNLOAD","kwargs":{"path":"/usb/a.gcode"}}"#)
            .kind,
        "UnknownCommand"
    );
    let path = |n: usize| {
        format!(
            r#"{{"command":"START_PRINT","kwargs":{{"path":"/usb/{}"}}}}"#,
            "a".repeat(n - 5)
        )
    };
    assert_eq!(buddy_takes(&path(270)).path.map(|p| p.len()), Some(270));
    assert_eq!(
        buddy_takes(&path(271)).broken.as_deref(),
        Some("Missing or broken parameters")
    );
    // :152 unknown name; :429 broken JSON; :425 missing argument; :274 a string is not a primitive.
    assert_eq!(
        buddy_takes(r#"{"command":"NOPE"}"#),
        taken("UnknownCommand")
    );
    assert_eq!(
        buddy_takes("{").broken.as_deref(),
        Some("Error parsing JSON")
    );
    assert_eq!(
        buddy_takes(r#"{"command":"START_PRINT"}"#)
            .broken
            .as_deref(),
        Some("Missing or broken parameters")
    );
    assert_eq!(
        buddy_takes(r#"{"command":"SEND_JOB_INFO","kwargs":{"job_id":"5"}}"#)
            .broken
            .as_deref(),
        Some("Missing or broken parameters")
    );
    // :163 comes first: arguments before the command's name are not seen.
    assert_eq!(
        buddy_takes(r#"{"kwargs":{"path":"/usb/a.gcode"},"command":"START_PRINT"}"#)
            .broken
            .as_deref(),
        Some("Missing or broken parameters")
    );
    // :353 a name not in general_response.cpp (the case counts: from_str compares exactly).
    assert_eq!(
        buddy_takes(r#"{"command":"DIALOG_ACTION","kwargs":{"dialog_id":1,"button":"ABORT"}}"#)
            .broken
            .as_deref(),
        Some("Invalid button")
    );
    // :289 job_id is a uint16_t.
    assert_eq!(
        buddy_takes(r#"{"command":"SEND_JOB_INFO","kwargs":{"job_id":70000}}"#)
            .broken
            .as_deref(),
        Some("Missing or broken parameters")
    );
    // :50 sixty tokens.
    let long = json!({"command": "SEND_INFO", "kwargs": (0..30).map(|i| (format!("k{i}"), json!(i))).collect::<serde_json::Map<_, _>>()});
    assert_eq!(
        buddy_takes(&long.to_string()).broken.as_deref(),
        Some("Error parsing JSON")
    );
    // a good one
    let ok = buddy_takes(r#"{"command":"START_PRINT","kwargs":{"path":"/usb/A.GCO"}}"#);
    assert_eq!(
        (ok.kind.as_str(), ok.path.as_deref()),
        ("StartPrint", Some("/usb/A.GCO"))
    );
}

/// Every command the hub sends as JSON, taken from what the hub really answers a printer's
/// telemetry with (its own routes and store drive it), is read by Buddy as the command it is
/// meant to be, with its arguments: `SEND_FILE_INFO` (command.cpp:172), `START_PRINT` (:177),
/// `DELETE_FILE` (:181), `DELETE_FOLDER` (:182), `CREATE_FOLDER` (:183), `PAUSE_PRINT` (:174),
/// `RESUME_PRINT` (:176), `STOP_PRINT` (:175), `SEND_JOB_INFO` (:171), `DIALOG_ACTION` (:196),
/// `START_ENCRYPTED_DOWNLOAD` (:209).
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn buddy_takes_every_command_the_hub_sends(pool: sqlx::PgPool) {
    let mini = Mini::new(&pool).await;
    mini.report(r#"{"state":"IDLE"}"#).await;
    let get = |p: String| Request::get(p).body(Body::empty()).unwrap();
    let id = &mini.id;

    // SEND_FILE_INFO: looking at the stick.
    mini.call(get(format!("/api/machines/{id}/usb?path=/usb")))
        .await;
    let (cid, command, _) = mini.takes("IDLE").await;
    assert_eq!(
        (
            command.kind.as_str(),
            command.path.as_deref(),
            command.broken
        ),
        ("SendFileInfo", Some("/usb"), None)
    );
    // Buddy answers FILE_INFO for the folder (render.cpp:667-699 and :1217-1276).
    assert_eq!(
        mini.event(json!({"data": {"children": [
            {"name": "BENCHY~1.BGC", "display_name": "Benchy.bgcode", "size": 812345, "m_timestamp": 0, "read_only": false, "type": "PRINT_FILE"},
            {"name": "BOX~1.BGC", "display_name": "Box.bgcode", "size": 10, "m_timestamp": 0, "read_only": false, "type": "PRINT_FILE"},
            {"name": "PARTS", "display_name": "parts", "size": 0, "m_timestamp": 0, "read_only": false, "type": "FOLDER"}
        ], "file_count": 3, "read_only": false, "display_name": "usb", "type": "FOLDER", "path": "/usb"},
            "state": "IDLE", "command_id": cid, "event": "FILE_INFO"}))
            .await,
        StatusCode::NO_CONTENT
    );

    // The read-ahead of its printable file (a SEND_FILE_INFO too) goes first; every command
    // in turn is read and answered until the one asked for turns up.
    let sfn = "path=/usb/BENCHY~1.BGC";
    // START_PRINT
    assert_eq!(
        mini.form(format!("/machines/{id}/usb/print"), sfn).await,
        StatusCode::NO_CONTENT
    );
    let mut seen: Vec<Taken> = Vec::new();
    for _ in 0..4 {
        let (cid, command, _) = mini.takes("IDLE").await;
        let done = command.kind == "StartPrint";
        seen.push(command);
        mini.finished(cid).await;
        if done {
            break;
        }
    }
    let start = seen.iter().find(|c| c.kind == "StartPrint").unwrap();
    assert_eq!(start.path.as_deref(), Some("/usb/BENCHY~1.BGC"));
    assert!(seen.iter().all(|c| c.broken.is_none()), "{seen:?}");

    // DELETE_FILE, DELETE_FOLDER, CREATE_FOLDER
    for (route, form, kind, path) in [
        (
            "delete",
            "path=/usb/BOX~1.BGC",
            "DeleteFile",
            "/usb/BOX~1.BGC",
        ),
        (
            "delete",
            "path=/usb/PARTS&folder=1",
            "DeleteFolder",
            "/usb/PARTS",
        ),
        (
            "folder",
            "path=/usb&name=New%20box",
            "CreateFolder",
            "/usb/New box",
        ),
    ] {
        assert_eq!(
            mini.form(format!("/machines/{id}/usb/{route}"), form).await,
            StatusCode::NO_CONTENT,
            "{kind}"
        );
        let (cid, command, _) = mini.takes("IDLE").await;
        assert_eq!(
            (
                command.kind.as_str(),
                command.path.as_deref(),
                command.broken
            ),
            (kind, Some(path), None)
        );
        mini.finished(cid).await;
    }

    // PAUSE_PRINT, RESUME_PRINT, STOP_PRINT
    for (action, kind) in [
        ("pause", "PausePrint"),
        ("resume", "ResumePrint"),
        ("stop", "StopPrint"),
    ] {
        let link = mini.store.link_of(mini.space, id).await.unwrap();
        crate::devices::printer_files::job_control(
            &mut mini.store.lock().unwrap(),
            link.as_deref(),
            id,
            action,
        );
        let (cid, command, _) = mini.takes("IDLE").await;
        assert_eq!(command, taken(kind));
        mini.finished(cid).await;
    }

    // SEND_JOB_INFO: a print the hub does not know, as telemetry says it (render.cpp:167).
    let printing = r#"{"job_id":29,"time_printing":5,"progress":1,"state":"PRINTING"}"#;
    let mut job_info = None;
    for _ in 0..4 {
        let (status, headers, body) = mini.report(printing).await;
        assert_eq!(status, StatusCode::OK);
        let command = buddy_takes(&String::from_utf8(body).unwrap());
        let cid: u32 = headers["command-id"].to_str().unwrap().parse().unwrap();
        mini.finished(cid).await;
        if command.kind == "SendJobInfo" {
            job_info = Some(command);
            break;
        }
    }
    let command = job_info.expect("SEND_JOB_INFO");
    assert_eq!((command.job_id, command.broken), (Some(29), None));

    // DIALOG_ACTION: Buddy's STATE_CHANGED as render.cpp:800-886 writes it, with its buttons
    // by their names (general_response.cpp), answered from the website.
    assert_eq!(
        mini.event(json!({"data": {"code": "13501", "title": "Filament runout", "text": "Load filament.", "buttons": ["Continue", "Stop"]},
            "dialog_id": 7, "state": "ATTENTION", "event": "STATE_CHANGED"}))
            .await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        mini.form(format!("/machines/{id}/answer"), "button=1")
            .await,
        StatusCode::NO_CONTENT
    );
    let (cid, command, _) = mini.takes("ATTENTION").await;
    assert_eq!(
        (
            command.kind.as_str(),
            command.dialog_id,
            command.button.as_deref(),
            command.broken
        ),
        ("DialogAction", Some(7), Some("Stop"), None)
    );
    mini.finished(cid).await;

    // START_CONNECT_DOWNLOAD: a file of the space sent to the stick.
    let gcode = b"G1 X1\n".repeat(100);
    let (status, _, body) = mini
        .call(
            Request::post("/api/files?name=Part.gcode")
                .body(Body::from(gcode.clone()))
                .unwrap(),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let file = serde_json::from_slice::<Value>(&body).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        mini.form(format!("/files/{file}/print"), &format!("machine={id}"))
            .await,
        StatusCode::NO_CONTENT
    );
    let (_, command, raw) = mini.takes_past_the_look("IDLE").await;
    // Buddy 9.1.0 takes it as START_INLINE_DOWNLOAD (command.cpp:200-207) with every argument
    // ARGS_INLINE_DOWN names (:103).
    assert_eq!(raw["command"], "START_CONNECT_DOWNLOAD");
    assert_eq!(
        (
            command.kind.as_str(),
            command.path.as_deref(),
            command.orig_size,
            command.team_id,
            command.hash.as_deref(),
            command.broken.as_deref()
        ),
        (
            "StartInlineDownload",
            Some("/usb/Part.gcode"),
            Some(gcode.len() as u32),
            Some(mini.space as u64),
            Some(file.as_str()),
            None
        ),
        "{raw}"
    );
}

/// The hub's `/p/ws` sends no ping and ends no link for silence: Buddy pings after 15 s of
/// sending nothing (connect.cpp:49-50, :828-829) and answers a server's ping (:386-404)
/// (owner, 2026-11-24, #212).
#[test]
fn the_hub_sends_no_ping_of_its_own() {
    let link = include_str!("prusa_connect.rs");
    let link = &link[link.find("async fn link(").unwrap()..];
    let link = &link[..link.find("\n}\n").unwrap()];
    assert!(!link.contains("Message::Ping"), "no ping of the hub's");
    // Its one timer only tells the page the printer went quiet; it never ends the link.
    for (at, _) in link.match_indices("sleep_until(") {
        let arm = &link[at..];
        let arm = &arm[..arm.find("\n            }").unwrap()];
        assert!(!arm.contains("break"), "a timer that ends the link: {arm}");
    }
}

/// `SET_PRINTER_READY` is sent by `farm.rs` as the literal `{"command": "SET_PRINTER_READY"}`
/// (a route that needs a whole job to reach); the literal in the source is the body, and
/// Buddy reads it (command.cpp:178).
#[test]
fn buddy_takes_set_printer_ready() {
    let farm = include_str!("../farm.rs");
    assert!(farm.contains(r#"&json!({"command": "SET_PRINTER_READY"}),"#));
    assert_eq!(
        buddy_takes(&json!({"command": "SET_PRINTER_READY"}).to_string()),
        taken("SetPrinterReady")
    );
}

/// Every name Buddy 9.1.0 lists for a dialog's answer (general_response.cpp:11-60), as its
/// STATE_CHANGED lists them (render.cpp:857-870: `to_str`), goes back unchanged in a
/// `DIALOG_ACTION` and is taken by Buddy (command.cpp:353-360).
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn every_dialog_answer_of_8_0_2_goes_back_unchanged(pool: sqlx::PgPool) {
    let mini = Mini::new(&pool).await;
    mini.report(r#"{"state":"IDLE"}"#).await;
    // render.cpp:857: MAX_RESPONSES per dialog; the names are sent in as many dialogs as needed.
    for (n, name) in RESPONSES.iter().enumerate() {
        assert_eq!(
            mini.event(
                json!({"data": {"title": "t", "text": "x", "buttons": [name]},
                "dialog_id": 100 + n, "state": "ATTENTION", "event": "STATE_CHANGED"})
            )
            .await,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            mini.form(format!("/machines/{}/answer", mini.id), "button=0")
                .await,
            StatusCode::NO_CONTENT
        );
        let (cid, command, _) = mini.takes("ATTENTION").await;
        assert_eq!(
            (command.button.as_deref(), command.dialog_id, command.broken),
            (Some(*name), Some(100 + n as u32), None),
            "{name}"
        );
        mini.finished(cid).await;
    }
}

/// A STATE_CHANGED that names no `dialog_id` (render.cpp:876 writes it only when the state has
/// a dialog): Buddy refuses a DIALOG_ACTION without one (command.cpp:102, :461), so the hub
/// offers no buttons and refuses a press, sending nothing.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_dialog_answer_without_a_dialog_is_refused_by_the_hub(pool: sqlx::PgPool) {
    let mini = Mini::new(&pool).await;
    mini.report(r#"{"state":"IDLE"}"#).await;
    mini.event(
        json!({"data": {"title": "t", "text": "x", "buttons": ["Continue"]},
        "state": "ATTENTION", "event": "STATE_CHANGED"}),
    )
    .await;
    let buttons = mini
        .store
        .machine(mini.space, &mini.id)
        .await
        .unwrap()
        .unwrap()
        .buttons;
    assert!(buttons.is_empty(), "no dialog named: no buttons offered");
    let (status, _, body) = mini
        .call(
            Request::post(format!("/machines/{}/answer", mini.id))
                .header("content-type", "application/x-www-form-urlencoded")
                .header("x-requested-with", "fetch")
                .body(Body::from("button=0"))
                .unwrap(),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        String::from_utf8_lossy(&body),
        "the printer named no dialog"
    );
    assert_eq!(
        mini.report(r#"{"state":"ATTENTION"}"#).await.0,
        StatusCode::NO_CONTENT,
        "nothing was queued"
    );
}

/// `CANCELABLE_CHANGED` as Buddy 9.1.0 writes it with `HAS_CANCEL_OBJECT` (the MINI among its
/// printers, `ProjectOptions.cmake:616-626`): `data.objects`, each `{"canceled": <bool>, "id":
/// <int>}` in that order (`render.cpp:778-798`), then the event's close (`:874-885`: state,
/// [command_id,] event). The hub keeps the list; Cancel and Un-cancel from the website send
/// `CANCEL_OBJECT` / `UNCANCEL_OBJECT` with `kwargs.id`, byte for byte as below, which Buddy's
/// parser takes as `CancelObject` / `UncancelObject` with that `id` (`command.cpp:198-199`,
/// `:443-445`); Buddy's answer, `CANCELABLE_CHANGED` with the command's id
/// (`planner.cpp:841-853`), finishes it. An object the printer did not list is refused by the
/// hub (ours), nothing sent.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn the_objects_buddy_sends_are_cancelled_as_command_cpp_reads(pool: sqlx::PgPool) {
    let mini = Mini::new(&pool).await;
    mini.report(r#"{"state":"PRINTING"}"#).await;
    // As the planner sends it when the fingerprint changes (no command): no `command_id`.
    let (status, _, _) = mini
        .call(
            Request::post("/p/events")
                .header("Token", &mini.token)
                .header("Fingerprint", "abc")
                .body(Body::from(
                    r#"{"data":{"objects":[{"canceled":false,"id":0},{"canceled":true,"id":1}]},"state":"PRINTING","event":"CANCELABLE_CHANGED"}"#,
                ))
                .unwrap(),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let objects = |m: crate::store::Machine| m.objects;
    let machine = || async {
        mini.store
            .machine(mini.space, &mini.id)
            .await
            .unwrap()
            .unwrap()
    };
    use crate::store::PrintObject;
    assert_eq!(
        objects(machine().await),
        vec![
            PrintObject {
                id: 0,
                canceled: false
            },
            PrintObject {
                id: 1,
                canceled: true
            }
        ]
    );

    for (route, object, body, kind, after) in [
        (
            "cancel-object",
            0u16,
            r#"{"command":"CANCEL_OBJECT","kwargs":{"id":0}}"#,
            "CancelObject",
            [true, true],
        ),
        (
            "uncancel-object",
            1,
            r#"{"command":"UNCANCEL_OBJECT","kwargs":{"id":1}}"#,
            "UncancelObject",
            [true, false],
        ),
    ] {
        assert_eq!(
            mini.form(
                format!("/machines/{}/{route}", mini.id),
                &format!("object={object}")
            )
            .await,
            StatusCode::NO_CONTENT,
            "{route}"
        );
        let (cid, _, sent) = mini.gets("PRINTING").await;
        assert_eq!(sent, body, "the bytes sent");
        let command = buddy_takes(&sent);
        assert_eq!(
            (command.kind.as_str(), command.id, command.broken),
            (kind, Some(object), None)
        );
        // Buddy's answer: the objects again, with the command's id.
        assert_eq!(
            mini.event(json!({"data": {"objects": [
                {"canceled": after[0], "id": 0}, {"canceled": after[1], "id": 1}
            ]}, "state": "PRINTING", "command_id": cid, "event": "CANCELABLE_CHANGED"}))
                .await,
            StatusCode::NO_CONTENT
        );
        assert_eq!(mini.command_state(cid).await, CommandState::Finished);
        assert_eq!(
            objects(machine().await)
                .iter()
                .map(|o| o.canceled)
                .collect::<Vec<_>>(),
            after.to_vec()
        );
    }

    // An object the printer did not list: refused, nothing queued.
    let (status, _, body) = mini
        .call(
            Request::post(format!("/machines/{}/cancel-object", mini.id))
                .header("content-type", "application/x-www-form-urlencoded")
                .header("x-requested-with", "fetch")
                .body(Body::from("object=2"))
                .unwrap(),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        String::from_utf8_lossy(&body),
        "the printer listed no such object"
    );
    assert_eq!(
        mini.report(r#"{"state":"PRINTING"}"#).await.0,
        StatusCode::NO_CONTENT,
        "nothing was queued"
    );
}

/// Cancelling or un-cancelling an object needs the machine's job control (`job.control`), as
/// Pause and Stop: without it the route refuses and nothing goes to the printer.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn cancelling_an_object_needs_job_control(pool: sqlx::PgPool) {
    let store = crate::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    // No grant: a new machine needs permission, owners included (only `device.view`).
    let (_, id, token) = store
        .add_test_machine("prusa/mini", Some("prusa-connect"))
        .await;
    let call = |request: Request<Body>| async {
        let response = app.clone().oneshot(request).await.unwrap();
        response.status()
    };
    let report = || {
        Request::post("/p/telemetry")
            .header("Token", &token)
            .header("Fingerprint", "abc")
            .body(Body::from(r#"{"state":"PRINTING"}"#))
            .unwrap()
    };
    call(report()).await;
    call(
        Request::post("/p/events")
            .header("Token", &token)
            .header("Fingerprint", "abc")
            .body(Body::from(
                r#"{"data":{"objects":[{"canceled":false,"id":0}]},"state":"PRINTING","event":"CANCELABLE_CHANGED"}"#,
            ))
            .unwrap(),
    )
    .await;
    for route in ["cancel-object", "uncancel-object"] {
        assert_eq!(
            call(
                Request::post(format!("/machines/{id}/{route}"))
                    .header("content-type", "application/x-www-form-urlencoded")
                    .header("x-requested-with", "fetch")
                    .body(Body::from("object=0"))
                    .unwrap(),
            )
            .await,
            StatusCode::FORBIDDEN,
            "{route}"
        );
    }
    assert_eq!(
        call(report()).await,
        StatusCode::NO_CONTENT,
        "nothing was queued"
    );
}

/// The events Buddy 9.1.0 sends (the same 14 as 6.3.0), as `render.cpp` writes each, and what the hub does with a
/// command's state: planner.cpp:268-295 names the 14 types.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn the_events_buddy_sends_settle_commands(pool: sqlx::PgPool) {
    let mini = Mini::new(&pool).await;
    mini.report(r#"{"state":"IDLE"}"#).await;
    // What each event settles for a command with its id at the top (render.cpp:880).
    let cases: &[(&str, CommandState, Value)] = &[
        // :324 Accepted: no job_id, no data (has_extra false).
        ("ACCEPTED", CommandState::Accepted, json!({})),
        // :880 Finished/Failed/Rejected: job_id (has_job), reason (:379), machine_reason (:383).
        ("FINISHED", CommandState::Finished, json!({"job_id": 29})),
        ("FAILED", CommandState::Rejected, json!({"job_id": 29})),
        (
            "REJECTED",
            CommandState::Rejected,
            json!({"reason": "File already exists", "machine_reason": "FILE_EXISTS"}),
        ),
        // :391-638 Info
        (
            "INFO",
            CommandState::Finished,
            // As 9.1.0 writes it for a MINI (no MMU, ANFC, heatbreak or chamber parameters):
            // the head with its `features` (:475-479) and its material (:518-601; PLA's preset,
            // `filament_presets.cpp:44-48`, preheat 170, `filament.hpp:91`), `tool_count` (:612).
            json!({"data": {"firmware": "8.0.2+1", "printer_type": "2.1.0", "sn": "CZPX1234X017XC12345", "appendix": false,
                "fingerprint": "f", "transfer_paused": false,
                "storages": [{"mountpoint": "/usb", "type": "USB", "read_only": false, "free_space": 1000, "is_sfn": true}],
                "network_info": {"lan_mac": "AA:BB:CC:DD:EE:FF", "lan_ipv4": "192.168.1.5", "hostname": "mini"},
                "tools": {"0": {"type": "FFF_PRINT_HEAD",
                    "features": {"nozzle_diameter": 0.40, "nozzle_hardened": false, "nozzle_high_flow": false},
                    "material_package_instance": {"class": "FFF", "package": {"class": "FFF",
                        "material": {"class": "FFF", "abbreviation": "PLA", "tags": [],
                            "properties": {"min_print_temperature": 215, "max_print_temperature": 215,
                                "preheat_temperature": 170, "min_bed_temperature": 60,
                                "max_bed_temperature": 60}}}}}},
                "tool_count": 1}}),
        ),
        // :614-641 JobInfo
        (
            "JOB_INFO",
            CommandState::Finished,
            json!({"job_id": 29, "data": {"state": "PRINTING", "size": 812345, "m_timestamp": 1, "display_name": "Benchy.bgcode", "start_cmd_id": 3, "path": "/usb/BENCHY~1.BGC"}}),
        ),
        // :642-674 FileInfo
        (
            "FILE_INFO",
            CommandState::Finished,
            json!({"data": {"size": 5, "m_timestamp": 1, "read_only": false, "display_name": "a.gcode", "type": "PRINT_FILE", "path": "/usb/A.GCO"}}),
        ),
        // :675-713 TransferInfo
        (
            "TRANSFER_INFO",
            CommandState::Finished,
            json!({"data": {"size": 100, "transferred": 0, "progress": 0.0, "time_remaining": 0, "time_transferring": 0, "path": "/usb/A.GCO", "start_cmd_id": 3, "type": "FROM_CONNECT"}}),
        ),
        // :720-744 FileChanged
        (
            "FILE_CHANGED",
            CommandState::Finished,
            json!({"data": {"free_space": 1, "new_path": "/usb/NEW", "file": {"type": "FOLDER", "name": "NEW"}}}),
        ),
        // :745-768 CancelableChanged
        (
            "CANCELABLE_CHANGED",
            CommandState::Finished,
            json!({"data": {"objects": [{"canceled": false, "id": 0}]}}),
        ),
        // :769-841 StateChanged
        (
            "STATE_CHANGED",
            CommandState::Finished,
            json!({"data": {"title": "t", "text": "x"}}),
        ),
    ];
    for (name, settled, extra) in cases {
        // a command to settle
        let link = mini.store.link_of(mini.space, &mini.id).await.unwrap();
        let id = mini
            .store
            .lock()
            .unwrap()
            .queue_connect_command(
                link.as_deref(),
                &mini.id,
                "x",
                &json!({"command": "SEND_INFO"}),
                false,
            )
            .unwrap();
        let (status, headers, _) = mini.report(r#"{"state":"IDLE"}"#).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(headers["command-id"].to_str().unwrap(), id.to_string());
        // The event as render.cpp:874-885 closes it: [dialog_id,] state, command_id, event.
        let mut event = extra.as_object().unwrap().clone();
        event.insert("state".into(), json!("IDLE"));
        event.insert("command_id".into(), json!(id));
        event.insert("event".into(), json!(name));
        assert_eq!(
            mini.event(Value::Object(event)).await,
            StatusCode::NO_CONTENT,
            "{name}"
        );
        assert_eq!(mini.command_state(id).await, *settled, "{name}");
        // free the line for the next
        mini.finished(id).await;
    }
}

/// TRANSFER_STOPPED, TRANSFER_ABORTED and TRANSFER_FINISHED carry no `command_id` at the top
/// (planner.cpp:497-503 builds them with a transfer id and `start_cmd_id`, render.cpp:739-744
/// puts it in `data`, :883 `transfer_id`): the hub settles the download command by
/// `data.start_cmd_id`, and takes the others (no transfer of its own) without a change.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn transfer_events_name_their_command_in_data(pool: sqlx::PgPool) {
    let mini = Mini::new(&pool).await;
    mini.report(r#"{"state":"IDLE"}"#).await;
    let gcode = b"G1 X1\n".repeat(100);
    let (_, _, body) = mini
        .call(
            Request::post("/api/files?name=Part.gcode")
                .body(Body::from(gcode))
                .unwrap(),
        )
        .await;
    let file = serde_json::from_slice::<Value>(&body).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    // A transfer of the hub's own (file sent, no print): the download command goes.
    assert_eq!(
        mini.form(
            format!("/machines/{}/usb/send", mini.id),
            &format!("file={file}")
        )
        .await,
        StatusCode::OK
    );
    let (cid, command, _) = mini.takes_past_the_look("IDLE").await;
    assert_eq!(
        (
            command.kind.as_str(),
            command.team_id,
            command.hash.as_deref()
        ),
        (
            "StartInlineDownload",
            Some(mini.space as u64),
            Some(file.as_str())
        )
    );
    // planner.cpp:825 answers it with TRANSFER_INFO (render.cpp:700).
    assert_eq!(
        mini.event(json!({"data": {"size": 600, "transferred": 0, "progress": 0.0, "time_remaining": 0, "time_transferring": 0, "path": "/usb/PART~1.GCO", "start_cmd_id": cid, "type": "FROM_CONNECT"},
            "state": "BUSY", "command_id": cid, "transfer_id": 5, "event": "TRANSFER_INFO"}))
            .await,
        StatusCode::NO_CONTENT
    );
    // Finished: render.cpp:739-744, :880-883.
    assert_eq!(
        mini.event(json!({"data": {"start_cmd_id": cid}, "state": "IDLE", "transfer_id": 5, "event": "TRANSFER_FINISHED"}))
            .await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(mini.command_state(cid).await, CommandState::Finished);
    let transfer_state: String = sqlx::query_scalar("SELECT state FROM printer_transfers")
        .fetch_one(mini.store.pg().admin_in_tests())
        .await
        .unwrap();
    assert_eq!(transfer_state, "finished");
}

/// The answer to a telemetry report, as `connect.cpp` (`send_command`, :724-790) and
/// `resp_parser.cpp` read it: 204 for nothing, 200 with a `Command-Id` and `application/json`
/// or `text/x.gcode` for a command; an unknown printer gets 401 (the printer's "Auth" error,
/// :777-778).
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn the_answer_to_a_report_is_what_buddy_reads(pool: sqlx::PgPool) {
    let mini = Mini::new(&pool).await;
    let (status, headers, body) = mini.report(r#"{"state":"IDLE"}"#).await;
    assert_eq!(status, StatusCode::NO_CONTENT); // :721
    assert!(body.is_empty() && headers.get("command-id").is_none());
    // G-code: one command for the background (planner.cpp:703 Gcode), text/x.gcode (resp_parser :56).
    let link = mini.store.link_of(mini.space, &mini.id).await.unwrap();
    let id = mini
        .store
        .lock()
        .unwrap()
        .queue_command(link.as_deref(), &mini.id, "Home", "G28")
        .unwrap();
    let (cid, content_type, body) = mini.gets("IDLE").await;
    assert_eq!(
        (cid, content_type.as_str(), body.as_str()),
        (id, "text/x.gcode", "G28")
    );
    // :103-109: a G-code body over the 512-byte buffer is refused by the printer ("GCode too large").
    // One command at a time (planner.cpp:695-697, REJECTED "Processing other command").
    assert_eq!(
        mini.report(r#"{"state":"IDLE"}"#).await.0,
        StatusCode::NO_CONTENT
    );
    mini.finished(cid).await;
    // an unknown token
    let (status, _, _) = mini
        .call(
            Request::post("/p/telemetry")
                .header("Token", "nope")
                .body(Body::from(r#"{"state":"IDLE"}"#))
                .unwrap(),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

/// Registration as `registrator.cpp` does it: the body as :61-69 writes it (`sn`,
/// `fingerprint`, `printer_type`, `firmware`, in that order), `200` with a `Code` of at most
/// 25 characters (:131, registrator.hpp:14); the poll (registrator.cpp:78-101) with `Code`, `202` until the
/// owner adds it, then `200` with a `Token` of at most 20 characters (printer.hpp:203).
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn registration_is_what_registrator_cpp_does(pool: sqlx::PgPool) {
    let store = crate::store::Store::for_test(&pool).await;
    let app = crate::auth::signed_in_app(store.clone()).await;
    let send = |request: Request<Body>| {
        let app = app.clone();
        async move {
            let r = app.oneshot(request).await.unwrap();
            (r.status(), r.headers().clone())
        }
    };
    let (status, headers) = send(
        Request::post("/p/register")
            .header("content-type", "application/json")
            .header("User-Agent-Printer", "Buddy_MINI")
            .header("User-Agent-Version", "8.0.2+0.LOCAL")
            .body(Body::from(
                r#"{"sn":"CZPX1234X017XC12345","fingerprint":"0123456789abcdef","printer_type":"2.1.0","firmware":"8.0.2+0.LOCAL"}"#,
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let code = headers["code"].to_str().unwrap().to_owned();
    assert!(!code.is_empty() && code.len() <= 25);
    let ask = || {
        Request::get("/p/register")
            .header("Code", &code)
            .header("User-Agent-Printer", "Buddy_MINI")
            .header("User-Agent-Version", "8.0.2+0.LOCAL")
            .body(Body::empty())
            .unwrap()
    };
    assert_eq!(send(ask()).await.0, StatusCode::ACCEPTED);
    let space = store.default_space().await.unwrap().0;
    assert!(store.pair(space, &code).await.unwrap().is_some());
    let (status, headers) = send(ask()).await;
    assert_eq!(status, StatusCode::OK);
    let token = headers["token"].to_str().unwrap().to_owned();
    assert!(!token.is_empty() && token.len() <= 20);
    // The answer may be lost: the code gets its token again until the printer's first report
    // with it (registrator.cpp:224), then it is spent.
    let (status, again) = send(ask()).await;
    assert_eq!(
        (status, again["token"].to_str().unwrap()),
        (StatusCode::OK, token.as_str())
    );
    let report = send(
        Request::post("/p/telemetry")
            .header("Token", &token)
            .header("Fingerprint", "0123456789abcdef")
            .body(Body::from(r#"{"state":"IDLE"}"#))
            .unwrap(),
    )
    .await;
    assert_eq!(report.0, StatusCode::NO_CONTENT);
    assert_eq!(send(ask()).await.0, StatusCode::NOT_FOUND);
}

/// D4: `printer_type` is Buddy's string "%hhu.%hhu.%hhu" (render.cpp:394, registrator.cpp:62);
/// a registration that names the type as numbers is not a profile.
#[test]
fn printer_type_is_read_as_buddys_string_only() {
    let info = json!({"printer_type": "2.1.0", "firmware": "6.3.0", "sn": "X"});
    assert_eq!(
        super::prusa_connect::to_details(&info)
            .printer_type
            .as_deref(),
        Some("2.1.0")
    );
    let numbers = json!({"type": 2, "version": 1, "subversion": 0, "firmware": "6.3.0", "sn": "X"});
    assert_eq!(
        super::prusa_connect::to_details(&numbers).printer_type,
        None
    );
    let nested = json!({"printer_type": {"type": 2, "version": 1, "subversion": 0}});
    assert_eq!(super::prusa_connect::to_details(&nested).printer_type, None);
}

/// D3: Buddy 9.1.0 never sends MEDIUM_INSERTED or MEDIUM_EJECTED (the 14 events of
/// planner.cpp:268-295); a stick change comes as FILE_CHANGED with `rescan` (render.cpp:763),
/// which makes the hub read the stick again. The two events do nothing.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_stick_change_comes_as_file_changed_with_rescan(pool: sqlx::PgPool) {
    let mini = Mini::new(&pool).await;
    mini.report(r#"{"state":"IDLE"}"#).await;
    let look = || async {
        mini.call(
            Request::get(format!("/api/machines/{}/usb?path=/usb", mini.id))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    };
    look().await;
    let (cid, command, _) = mini.takes("IDLE").await;
    assert_eq!(command.kind, "SendFileInfo");
    mini.event(json!({"data": {"children": [], "file_count": 0, "read_only": false, "display_name": "usb",
        "type": "FOLDER", "path": "/usb"}, "state": "IDLE", "command_id": cid, "event": "FILE_INFO"}))
        .await;
    // Listed: asking again sends nothing.
    look().await;
    assert_eq!(
        mini.report(r#"{"state":"IDLE"}"#).await.0,
        StatusCode::NO_CONTENT
    );
    for name in ["MEDIUM_INSERTED", "MEDIUM_EJECTED"] {
        mini.event(json!({"state": "IDLE", "event": name})).await;
        look().await;
        assert_eq!(
            mini.report(r#"{"state":"IDLE"}"#).await.0,
            StatusCode::NO_CONTENT,
            "{name}"
        );
    }
    // The stick changed: FILE_CHANGED with rescan (render.cpp:763), the listing is read again.
    mini.event(json!({"data": {"new_path": "/usb", "rescan": true}, "state": "IDLE", "event": "FILE_CHANGED"}))
        .await;
    look().await;
    let (_, command, _) = mini.takes("IDLE").await;
    assert_eq!(command.kind, "SendFileInfo");
}

/// D10: a download waits for the user (Replace) only when REJECTED says `machine_reason`
/// `FILE_EXISTS` (planner.cpp:831, render.cpp:382), not by the words of `reason`.
#[test]
fn a_name_taken_is_decided_by_machine_reason() {
    use super::printer_files::file_exists;
    // planner.cpp:831: "File already exists", FILE_EXISTS.
    assert!(file_exists(
        &json!({"event": "REJECTED", "command_id": 3, "reason": "File already exists",
        "machine_reason": "FILE_EXISTS", "state": "IDLE"})
    ));
    // The same words without the machine reason, and the other machine reasons (planner.cpp:302-317).
    assert!(!file_exists(
        &json!({"event": "REJECTED", "reason": "File already exists"})
    ));
    assert!(!file_exists(
        &json!({"event": "REJECTED", "reason": "File not found"})
    ));
    for other in [
        "TRANSFER_IN_PROGRESS",
        "STORAGE_FAILURE",
        "NOT_READY",
        "NETWORK_FAILURE",
    ] {
        assert!(!file_exists(
            &json!({"event": "REJECTED", "reason": "File exists", "machine_reason": other})
        ));
    }
}

/// The states `to_str(DeviceState)` writes (state/printer_state.cpp:442-466), as the telemetry's
/// last field (render.cpp:307): each is read, and none is refused. How the hub shows them
/// (`PRINTING` and `BUSY` as busy, the rest as the hub's own states) is the hub's UI.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn every_state_buddy_sends_is_read(pool: sqlx::PgPool) {
    use maker_connect_protocol::MachineState;
    let mini = Mini::new(&pool).await;
    for (name, shown) in [
        ("IDLE", MachineState::Idle),
        ("PRINTING", MachineState::Busy),
        ("PAUSED", MachineState::Paused),
        ("FINISHED", MachineState::Idle),
        ("STOPPED", MachineState::Idle),
        ("READY", MachineState::Idle),
        ("ERROR", MachineState::Error),
        ("BUSY", MachineState::Busy),
        ("ATTENTION", MachineState::Attention),
        ("UNKNOWN", MachineState::Idle),
    ] {
        let (status, _, _) = mini.report(&format!(r#"{{"state":"{name}"}}"#)).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{name}");
        let m = mini
            .store
            .machine(mini.space, &mini.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(m.telemetry.unwrap().state, shown, "{name}");
    }
}

/// STATE_CHANGED (render.cpp:800-886) and JOB_INFO (:639-666), as written there: what the
/// screen says (`code`, `title`, `text`, `buttons`, the top-level `dialog_id`), and which file
/// a print is (`job_id` at the top, `display_name` in `data`).
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn state_changed_and_job_info_reach_the_hub(pool: sqlx::PgPool) {
    let mini = Mini::new(&pool).await;
    mini.report(r#"{"state":"IDLE"}"#).await;
    mini.event(json!({"data": {"code": "13501", "title": "Filament runout", "text": "Load filament.", "buttons": ["Continue", "Stop"]},
        "dialog_id": 7, "state": "ATTENTION", "event": "STATE_CHANGED"}))
        .await;
    {
        let m = mini
            .store
            .machine(mini.space, &mini.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            m.asking,
            Some((
                "Filament runout".to_owned(),
                "Load filament. (#13501, prusa.io/13501)".to_owned()
            ))
        );
        assert_eq!(m.buttons, ["Continue", "Stop"]);
    }
    // Back to a state without a dialog: render.cpp writes no `data` then (only the state).
    mini.event(json!({"state": "PRINTING", "event": "STATE_CHANGED"}))
        .await;
    {
        let m = mini
            .store
            .machine(mini.space, &mini.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!((m.asking, m.buttons.len()), (None, 0));
    }
    // JOB_INFO: job_id at the top (:327), the file in data (:475).
    mini.event(json!({"job_id": 29, "data": {"state": "PRINTING", "size": 812345, "m_timestamp": 1, "display_name": "Benchy 0.2mm PLA.bgcode", "start_cmd_id": 3, "path": "/usb/BENCHY~1.BGC"},
        "state": "PRINTING", "command_id": 4, "event": "JOB_INFO"}))
        .await;
    let known = mini
        .store
        .lock()
        .unwrap()
        .printing_file
        .get(&mini.token)
        .cloned();
    assert_eq!(
        known,
        Some((Some(29), "Benchy 0.2mm PLA.bgcode".to_owned()))
    );
}

/// FILE_INFO of a folder (render.cpp:667-699, :1217-1276) fills the hub's listing of the stick;
/// FILE_CHANGED (:745-775) with `old_path` takes a file out of it.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn the_listing_follows_file_info_and_file_changed(pool: sqlx::PgPool) {
    let mini = Mini::new(&pool).await;
    mini.report(r#"{"state":"IDLE"}"#).await;
    let look = || async {
        let (_, _, body) = mini
            .call(
                Request::get(format!("/api/machines/{}/usb?path=/usb", mini.id))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
        serde_json::from_slice::<Value>(&body).unwrap()
    };
    look().await;
    let (cid, command, _) = mini.takes("IDLE").await;
    assert_eq!(command.kind, "SendFileInfo");
    mini.event(json!({"data": {"children": [
            {"name": "BENCHY~1.BGC", "display_name": "Benchy 0.2mm PLA.bgcode", "size": 812345, "m_timestamp": 1730000000, "read_only": false, "type": "PRINT_FILE"},
            {"name": "BOX~1.BGC", "display_name": "Box.bgcode", "size": 10, "m_timestamp": 0, "read_only": true, "type": "PRINT_FILE"}
        ], "file_count": 2, "read_only": false, "display_name": "usb", "type": "FOLDER", "path": "/usb"},
        "state": "IDLE", "command_id": cid, "event": "FILE_INFO"}))
        .await;
    let listed = look().await;
    let children = listed["data"]["children"].as_array().unwrap();
    assert_eq!(children.len(), 2);
    assert_eq!(children[0]["display_name"], "Benchy 0.2mm PLA.bgcode");
    assert_eq!(
        children[1]["read_only"], true,
        "still arriving: read_only (:1098)"
    );
    // A file deleted (old_path, :577).
    mini.event(json!({"data": {"free_space": 5, "old_path": "/usb/BENCHY~1.BGC", "file": {"type": "PRINT_FILE", "name": "BENCHY~1.BGC"}},
        "state": "IDLE", "event": "FILE_CHANGED"}))
        .await;
    let names: Vec<String> = look().await["data"]["children"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(names, ["BOX~1.BGC"]);
}

/// D8: Buddy has no time limit for a command (none in src/connect; while one runs it rejects the next, planner.cpp:695-697); the hub does not give one up either: it
/// stays pending while Buddy carries it out (its `command_id` in telemetry, render.cpp:298), is
/// settled by its FINISHED, and fails only when the printer itself was gone (not seen for longer
/// than ONLINE_SECONDS, K18 (b)): "the printer was gone" (ours).
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_command_stays_pending_until_buddy_answers_it(pool: sqlx::PgPool) {
    let mini = Mini::new(&pool).await;
    mini.report(r#"{"state":"IDLE"}"#).await;
    let link = mini.store.link_of(mini.space, &mini.id).await.unwrap();
    let queue = || {
        mini.store
            .lock()
            .unwrap()
            .queue_connect_command(
                link.as_deref(),
                &mini.id,
                "x",
                &json!({"command": "SEND_INFO"}),
                false,
            )
            .unwrap()
    };
    let (first, second) = (queue(), queue());
    let (status, headers, _) = mini.report(r#"{"state":"IDLE"}"#).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["command-id"].to_str().unwrap(), first.to_string());
    // An hour on, still going: the next one waits, the first is not given up.
    mini.store
        .lock()
        .unwrap()
        .set_commands_at(&mini.id, crate::store::now() - 3600);
    assert_eq!(
        mini.report(&format!(r#"{{"command_id":{first},"state":"IDLE"}}"#))
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(mini.command_state(first).await, CommandState::Accepted);
    assert_eq!(mini.command_state(second).await, CommandState::Queued);
    // Buddy's answer settles it, and the next one goes.
    mini.finished(first).await;
    assert_eq!(mini.command_state(first).await, CommandState::Finished);
    let (status, headers, _) = mini.report(r#"{"state":"IDLE"}"#).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["command-id"].to_str().unwrap(), second.to_string());
    // The printer was gone (not seen for longer than ONLINE_SECONDS): what it had not answered
    // fails, named as ours; a later report goes on.
    let third = queue();
    mini.store
        .set_last_seen(
            &mini.id,
            crate::store::now() - crate::store::ONLINE_SECONDS - 1,
        )
        .await;
    let (status, headers, _) = mini.report(r#"{"state":"IDLE"}"#).await;
    assert_eq!(mini.command_state(second).await, CommandState::Rejected);
    let reason = {
        let m = mini
            .store
            .machine(mini.space, &mini.id)
            .await
            .unwrap()
            .unwrap();
        m.commands
            .iter()
            .find(|c| c.id == second)
            .unwrap()
            .reason
            .clone()
    };
    assert_eq!(reason.as_deref(), Some("the printer was gone"));
    assert_eq!(
        (status, headers["command-id"].to_str().unwrap()),
        (StatusCode::OK, third.to_string().as_str())
    );
}

/// What the hub names only for a device on the agent never goes to a Buddy printer (#200): every
/// button of the website that queues a command, pressed for a MINI, gives only commands of
/// Buddy's own table (`TABLE`, command.cpp), read by Buddy as that command, and none of the
/// agent's arguments. The agent's names: the laser's `JOG`, `SET_ORIGIN`, `HOME`, `UNLOCK`,
/// `GO_TO_ORIGIN` (extension part 4), the Marlin's `SET_VALUE` (part 9) and its download's
/// `printing`, `team_id`, `hash` (the Connect SDK's `START_CONNECT_DOWNLOAD`), the label
/// printers' `STOP_TRANSFER`.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn agent_names_never_go_to_a_buddy(pool: sqlx::PgPool) {
    let mini = Mini::new(&pool).await;
    mini.report(r#"{"state":"IDLE"}"#).await;
    let buttons = [
        "action=home",
        "action=unlock",
        "action=set-origin",
        "action=go-origin",
        "action=jog:1:0",
        "action=set-speed&speed=120",
        "action=set-flow&flow=95",
        "action=set-nozzle&nozzle=200",
        "action=set-bed&bed=60",
        "action=cooldown",
        "action=fan-off",
        "action=motors-off",
    ];
    let mut sent = 0;
    for form in buttons {
        mini.form(format!("/machines/{}/command", mini.id), form)
            .await;
        // Every command the press queued, one at a time as Buddy takes them.
        loop {
            let (status, headers, body) = mini.report(r#"{"state":"IDLE"}"#).await;
            if status != StatusCode::OK {
                break;
            }
            let id: u32 = headers["command-id"].to_str().unwrap().parse().unwrap();
            let body = String::from_utf8(body).unwrap();
            if headers["content-type"] == "application/json" {
                let json: Value = serde_json::from_str(&body).unwrap();
                let name = json["command"].as_str().unwrap_or("");
                assert!(
                    TABLE.iter().any(|(n, _, _)| *n == name),
                    "{form}: {name} is not in Buddy's table"
                );
                // In Buddy's table too, but the hub sends them only to the agent.
                assert!(
                    !["SET_VALUE", "STOP_TRANSFER"].contains(&name),
                    "{form}: {name} is the agent's"
                );
                let taken = buddy_takes(&body);
                assert_eq!(taken.broken, None, "{form}: {body}");
                for arg in ["printing", "team_id", "hash"] {
                    assert!(json["kwargs"].get(arg).is_none(), "{form}: {arg}");
                }
            }
            sent += 1;
            mini.finished(id).await;
        }
    }
    // The presses did reach the MINI (as G-code or JSON): the test saw real commands.
    assert!(sent > 0);
}
