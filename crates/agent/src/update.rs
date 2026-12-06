//! The agent updating itself (#57): the SDK's `UPGRADE` (`const.py:141`), as part 6b of
//! `docs/design/prusa-sdk-extension.md` reads it, with the server's own rules (`crates/update`):
//! only a build whose `SHA256SUMS` is signed with the release key over its tag and whose sum is
//! on that list; a `--version` trial; then the build before (kept as `<exe>.prev`, as the agent is
//! deployed) watches the new one until it reached the hub, and goes back if it does not.
//!
//! - `UPGRADE` without kwargs: PrusaLink's form (`command_handlers.py:589-608`): the newest
//!   release from its own release host; "No update available" when there is nothing newer
//!   (`:597-598`).
//! - `UPGRADE` with `path`: Connect's form (`internal/connector/xbuddy/verbs.go:265-280`): the
//!   build already on the device's storage, in a folder named by the release's tag, with
//!   `SHA256SUMS` and `SHA256SUMS.sig` beside it.
//!
//! A refusal raises `CommandFailed(...)`, which the SDK answers `FAILED` "Command error"
//! (`command.py:192-198`). A build that passes restarts the agent from within the handler, as
//! PrusaLink's `check_call([executable, '-m', 'prusalink', 'restart'])` (`:601`) does.

use maker_connect_gcode_metadata::py::repr_str;
use maker_connect_sdk::command::{Command, CommandHandler, Finish, HandlerError};
use maker_connect_sdk::consts;
use maker_connect_update as update;
use std::convert::Infallible;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

/// How long a new build has to reach the hub before the build before takes over again: the
/// server's own (`crates/hub/src/updates.rs`, `prepare_hub`'s `120`), as part 6b asks.
const GRACE_S: i64 = 120;

/// The flag the build before is started with to watch the new one ([`supervise_if_asked`]).
const SUPERVISE: &str = "--supervise-update";

/// One update at a time, whichever device the command came to.
static UNDER_WAY: AtomicBool = AtomicBool::new(false);

/// This build on trial, confirmed once it reached the hub ([`reached_hub`]).
static ON_TRIAL: OnceLock<Mutex<Option<update::Trial>>> = OnceLock::new();

/// The key releases are checked with: Maker Connect's, or in tests one of their own.
fn key() -> Vec<u8> {
    #[cfg(test)]
    {
        tests::KEY.with(|k| k.public.clone())
    }
    #[cfg(not(test))]
    {
        update::RELEASE_KEY.to_vec()
    }
}

/// Where the releases are listed: GitHub, or another place that answers the same way (the hub's
/// `MAKER_CONNECT_RELEASES`).
fn releases_url() -> String {
    std::env::var("MAKER_CONNECT_RELEASES").unwrap_or_else(|_| update::RELEASES.to_owned())
}

/// The name of this agent's build in a release: `maker-connect-agent-linux-armv6`
/// (`scripts/build-release.sh`).
fn own_file() -> Option<String> {
    let exe = if cfg!(windows) { ".exe" } else { "" };
    update::this_system().map(|system| format!("maker-connect-agent-{system}{exe}"))
}

/// Where the build before is kept: `<exe>.prev`, as the agent is deployed.
pub fn kept(exe: &Path) -> PathBuf {
    let mut name = exe.as_os_str().to_owned();
    name.push(".prev");
    PathBuf::from(name)
}

/// A release, checked and ready to be tried: its tag and the build's bytes.
pub struct Release {
    pub tag: String,
    pub build: Vec<u8>,
}

/// `CommandFailed(text)` as the SDK reports a handler's exception (`repr(err)`).
fn failed(text: &str) -> HandlerError {
    HandlerError::Failed(format!("CommandFailed({})", repr_str(text)))
}

/// The build named by `path` (absolute), in its release's folder: checked with `key`.
pub fn from_folder(path: &Path, key: &[u8]) -> Result<Release, String> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("the path names no file")?;
    if own_file().as_deref() != Some(name) {
        return Err(format!("{name} is not this system's build"));
    }
    let folder = path.parent().ok_or("the build is in no folder")?;
    let tag = folder
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("the folder has no name")?
        .to_owned();
    let read = |file: &str| std::fs::read(folder.join(file)).map_err(|e| format!("{file}: {e}"));
    let text =
        |file: &str| String::from_utf8(read(file)?).map_err(|_| format!("{file} is not text"));
    let (sums, signature) = (text("SHA256SUMS")?, text("SHA256SUMS.sig")?);
    let build = read(name)?;
    update::check(&build, name, &tag, &sums, &signature, key)?;
    Ok(Release { tag, build })
}

fn fetch(url: &str) -> Result<Vec<u8>, String> {
    let response = ureq::get(url)
        .set("user-agent", "maker-connect-agent")
        .call()
        .map_err(|e| format!("could not fetch {url}: {e}"))?;
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(
        &mut std::io::Read::take(response.into_reader(), 256 << 20),
        &mut bytes,
    )
    .map_err(|e| format!("could not fetch {url}: {e}"))?;
    Ok(bytes)
}

/// The host's list of releases at `url` (GitHub's answer, as the hub reads it,
/// `crates/hub/src/updates.rs`): its `agent-v…` releases that are not drafts, newest first.
fn agent_releases(url: &str) -> Result<Vec<serde_json::Value>, String> {
    let releases: serde_json::Value = serde_json::from_slice(&fetch(url)?)
        .map_err(|e| format!("the list of releases does not read: {e}"))?;
    Ok(releases
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| {
            r["draft"] != true
                && r["tag_name"]
                    .as_str()
                    .is_some_and(|t| t.starts_with("agent-v"))
        })
        .cloned()
        .collect())
}

/// The tags of the host's agent releases newer than `current`, newest first: what the page
/// offers, as PrusaLink's page asks its own source (Prusa-Link `prusa/link/web/main.py:669-701`).
pub fn newer_on_host(url: &str, current: &str) -> Result<Vec<String>, String> {
    Ok(agent_releases(url)?
        .iter()
        .filter_map(|r| r["tag_name"].as_str())
        .filter(|t| update::newer(t, current))
        .map(str::to_owned)
        .collect())
}

/// Whether a release `tag` is the hub's own: hub and agent are built with one version
/// (`scripts/build-release.sh`: `hub-v…` and `agent-v…`), and the hub says its own in
/// `SET_SERVER_INFO`'s `release` (`v0.3.0 · build 1a2b3c4`, part 6a). Ours, UI only.
pub fn fits_hub(tag: &str, hub_release: &str) -> bool {
    let hub = hub_release.split(" · ").next().unwrap_or_default();
    update::Version::parse(tag).is_some_and(|t| Some(t) == update::Version::parse(hub))
}

/// The newest agent release on the host at `url`, when newer than `current`: its build for this
/// system, checked.
pub fn from_host(url: &str, current: &str, key: &[u8]) -> Result<Release, String> {
    let releases = agent_releases(url)?;
    let release = releases.first().ok_or("No update available")?;
    if !release["tag_name"]
        .as_str()
        .is_some_and(|t| update::newer(t, current))
    {
        return Err("No update available".into());
    }
    take(release, key)
}

/// The agent release `tag` on the host at `url`: its build for this system, checked.
pub fn tag_from_host(url: &str, tag: &str, key: &[u8]) -> Result<Release, String> {
    let releases = agent_releases(url)?;
    let release = releases
        .iter()
        .find(|r| r["tag_name"] == tag)
        .ok_or_else(|| format!("{tag} is not on the release host"))?;
    take(release, key)
}

/// A release from the host's list: its signed list, then its build for this system, checked.
fn take(release: &serde_json::Value, key: &[u8]) -> Result<Release, String> {
    let tag = release["tag_name"].as_str().unwrap_or_default().to_owned();
    let asset = |name: &str| {
        release["assets"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|a| a["name"] == name)
            .and_then(|a| a["browser_download_url"].as_str())
            .map(fetch)
            .unwrap_or_else(|| Err(format!("{tag} has no {name}")))
    };
    let text =
        |name: &str| String::from_utf8(asset(name)?).map_err(|_| format!("{name} is not text"));
    let (sums, signature) = (text("SHA256SUMS")?, text("SHA256SUMS.sig")?);
    // Before fetching the build: a list that is not signed is not worth the download.
    update::verify(&tag, &sums, &signature, key)?;
    let name = own_file().ok_or("no release is built for this system")?;
    let build = asset(&name)?;
    update::check(&build, &name, &tag, &sums, &signature, key)?;
    Ok(Release { tag, build })
}

/// Tries `release` (`--version`) and puts it at `exe`, the running build kept as `<exe>.prev`.
pub fn put_in_place(exe: &Path, release: &Release, current: &str) -> Result<(), String> {
    let to = release.tag.strip_prefix("agent-").unwrap_or(&release.tag);
    update::install_keeping(
        exe,
        &kept(exe),
        &release.build,
        &["--version".into()],
        current,
        to,
        GRACE_S,
        serde_json::Value::Null,
    )
}

/// The `UPGRADE` handler for a device, `abs` its `get_abs_os_path` for `path`.
pub fn setup(
    command: &Command,
    abs: impl Fn(&str) -> Result<String, HandlerError> + Send + Sync + 'static,
) {
    let handler: CommandHandler = Arc::new(move |cmd| upgrade(cmd, &abs));
    command.set_handler(consts::Command::Upgrade, handler);
}

fn upgrade(
    cmd: &Command,
    abs: &dyn Fn(&str) -> Result<String, HandlerError>,
) -> Result<Finish, HandlerError> {
    let path = match cmd.kwargs().as_ref().and_then(|k| k.get("path")) {
        None => None,
        Some(serde_json::Value::String(p)) => Some(abs(p)?),
        Some(_) => return Err(failed("path is not a string")),
    };
    let Err(why) = apply(|| match path {
        Some(path) => from_folder(Path::new(&path), &key()),
        None => from_host(&releases_url(), crate::VERSION, &key()),
    });
    Err(failed(&why))
}

/// Whether an update is under way (the page says so).
pub fn under_way() -> bool {
    UNDER_WAY.load(Ordering::SeqCst)
}

/// The agent releases newer than this build on the release host, newest first (the page's
/// check, on demand).
pub fn newer_releases() -> Result<Vec<String>, String> {
    newer_on_host(&releases_url(), crate::VERSION)
}

/// The page's Update (#59): the release `tag` from the release host, as `UPGRADE` without kwargs
/// takes the newest. On an error it returns, and the error is the last update's result
/// ([`update::last`]).
pub fn from_page(tag: &str) {
    let _ = apply(|| tag_from_host(&releases_url(), tag, &key()));
}

/// One update at a time, whichever device or the page asks: `get` the release, put it in place
/// and hand over to it; on an error nothing changes and the error is noted beside the program.
fn apply(get: impl FnOnce() -> Result<Release, String>) -> Result<Infallible, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    if UNDER_WAY.swap(true, Ordering::SeqCst) {
        return Err("An update is already under way".into());
    }
    let result = get()
        .and_then(|release| put_in_place(&exe, &release, crate::VERSION).map(|()| release.tag));
    match result {
        Ok(tag) => {
            log::info!("{tag} is in place: the build before watches it");
            hand_over(&exe)
        }
        Err(why) => {
            UNDER_WAY.store(false, Ordering::SeqCst);
            update::note_failure(&exe, crate::VERSION, "", &why);
            Err(why)
        }
    }
}

/// Set in a Marlin's own process (`child.rs`): it does not hand over itself; it tells the main
/// process, which hands over for the whole agent.
pub static IN_CHILD: AtomicBool = AtomicBool::new(false);

/// This process becomes the build before (`<exe>.prev`), watching the new one: nothing of this
/// one (its port, its devices) stays open.
pub fn hand_over(exe: &Path) -> ! {
    if IN_CHILD.load(Ordering::SeqCst) {
        println!("{}", serde_json::json!({ "hand_over": true }));
        // the main process restarts the agent; this process ends when its stdin closes
        loop {
            std::thread::park();
        }
    }
    let mut args: Vec<OsString> = vec![SUPERVISE.into(), exe.into()];
    args.extend(std::env::args_os().skip(1));
    update::restart(&kept(exe), &args)
}

/// Started as `<exe>.prev --supervise-update <exe> <args…>` ([`hand_over`]): runs the new build
/// at `<exe>` on trial ([`update::supervise`]), then starts it for good or goes back. Otherwise
/// returns.
pub fn supervise_if_asked() {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(SUPERVISE.as_ref()) {
        return;
    }
    let Some(exe) = args.next().map(PathBuf::from) else {
        return;
    };
    let again: Vec<OsString> = args.collect();
    match update::supervise(&exe, &again) {
        Ok(update::Supervised::Confirmed) => println!("the new build works: starting it for good"),
        Ok(update::Supervised::Failed(t, why)) => {
            println!("{} did not work ({why}): back to {}", t.to, t.from);
            if let Err(error) = update::roll_back(&exe, &t, &why) {
                println!("could not go back: {error}");
            }
        }
        Err(error) => println!("could not try the new build: {error}"),
    }
    update::restart(&exe, &again)
}

/// At the start: this build on trial (confirmed once it reached the hub), or one to go back from
/// (it fell over, or was not confirmed in time, while nothing watched it: a power loss).
pub fn at_start() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    match update::on_start(&exe) {
        update::Start::Plain => {}
        update::Start::OnTrial(t) => {
            println!(
                "updated from {} to {}: on trial until it reaches the hub",
                t.from, t.to
            );
            *ON_TRIAL.get_or_init(Default::default).lock().unwrap() = Some(t);
        }
        update::Start::RollBack(t, why) => {
            println!("the update to {} goes back to {}: {why}", t.to, t.from);
            match update::roll_back(&exe, &t, &why) {
                Ok(()) => update::restart(&exe, &std::env::args_os().skip(1).collect::<Vec<_>>()),
                Err(error) => println!("could not go back: {error}"),
            }
        }
    }
}

/// A device reached the hub: a build on trial works.
pub fn reached_hub() {
    let Some(trial) = ON_TRIAL.get().and_then(|t| t.lock().unwrap().take()) else {
        return;
    };
    if let Ok(exe) = std::env::current_exe() {
        update::confirm(&exe, &trial);
        println!("{} works: the update is done", trial.to);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use ring::signature::KeyPair;

    pub(crate) struct TestKey {
        pair: ring::signature::Ed25519KeyPair,
        pub public: Vec<u8>,
    }

    thread_local! {
        pub(crate) static KEY: TestKey = {
            let rng = ring::rand::SystemRandom::new();
            let pkcs8 = ring::signature::Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
            let pair = ring::signature::Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
            let public = pair.public_key().as_ref().to_vec();
            TestKey { pair, public }
        };
    }

    fn dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("mc-agent-update-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A release folder `<tag>/` in `at`: the build, its signed list; returns the build's path.
    fn release(at: &Path, tag: &str, build: &[u8], signed_by: &TestKey) -> PathBuf {
        let folder = at.join(tag);
        std::fs::create_dir_all(&folder).unwrap();
        let name = own_file().unwrap();
        let sums = format!("{}  {name}\n", update::sha256_hex(build));
        let signature = base64::encode(
            signed_by
                .pair
                .sign(update::signed_text(tag, &sums).as_bytes()),
        );
        std::fs::write(folder.join("SHA256SUMS"), &sums).unwrap();
        std::fs::write(folder.join("SHA256SUMS.sig"), signature).unwrap();
        std::fs::write(folder.join(&name), build).unwrap();
        folder.join(name)
    }

    #[cfg(unix)]
    const OLD: &[u8] = b"#!/bin/sh\necho old\n";
    /// Passes its `--version` trial, then confirms itself (removes its trial file, as
    /// `update::confirm` does) and runs.
    const GOOD: &[u8] =
        b"#!/bin/sh\n[ \"$1\" = --version ] && exit 0\nrm -f \"$0.update.json\"\nsleep 30\n";
    /// Passes its `--version` trial, then falls over.
    #[cfg(unix)]
    const FALLS: &[u8] = b"#!/bin/sh\n[ \"$1\" = --version ] && exit 0\nexit 7\n";

    #[cfg(unix)]
    #[test]
    fn a_signed_release_in_a_folder_is_tried_and_kept() {
        let at = dir("good");
        let exe = at.join("maker-connect-agent");
        std::fs::write(&exe, OLD).unwrap();
        let build = KEY.with(|k| release(&at, "agent-v9.0.0", GOOD, k));
        let release = from_folder(&build, &key()).unwrap();
        assert_eq!(release.tag, "agent-v9.0.0");
        put_in_place(&exe, &release, "v0.2.0").unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), GOOD);
        assert_eq!(
            std::fs::read(kept(&exe)).unwrap(),
            OLD,
            "the build before as .prev"
        );
        assert_eq!(
            update::supervise(&exe, &[]),
            Ok(update::Supervised::Confirmed)
        );
        assert_eq!(std::fs::read(&exe).unwrap(), GOOD, "it stays");
        std::fs::remove_dir_all(at).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_release_signed_with_another_key_is_refused() {
        let at = dir("forged");
        let exe = at.join("maker-connect-agent");
        std::fs::write(&exe, OLD).unwrap();
        let other = {
            let rng = ring::rand::SystemRandom::new();
            let pkcs8 = ring::signature::Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
            let pair = ring::signature::Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
            let public = pair.public_key().as_ref().to_vec();
            TestKey { pair, public }
        };
        let build = release(&at, "agent-v9.0.0", GOOD, &other);
        let error = from_folder(&build, &key()).err().unwrap();
        assert!(error.contains("not signed"), "{error}");
        // Renamed to another tag: its signature is over the old one.
        let build = KEY.with(|k| release(&at, "agent-v8.0.0", GOOD, k));
        let moved = at.join("agent-v10.0.0");
        std::fs::rename(build.parent().unwrap(), &moved).unwrap();
        assert!(from_folder(&moved.join(build.file_name().unwrap()), &key()).is_err());
        assert_eq!(std::fs::read(&exe).unwrap(), OLD, "nothing changed");
        assert!(!kept(&exe).exists());
        std::fs::remove_dir_all(at).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_build_that_falls_over_goes_back_to_prev() {
        let at = dir("back");
        let exe = at.join("maker-connect-agent");
        std::fs::write(&exe, OLD).unwrap();
        let build = KEY.with(|k| release(&at, "agent-v9.0.0", FALLS, k));
        put_in_place(&exe, &from_folder(&build, &key()).unwrap(), "v0.2.0").unwrap();
        let Ok(update::Supervised::Failed(trial, why)) = update::supervise(&exe, &[]) else {
            panic!("it falls over")
        };
        assert_eq!(trial.kept.as_deref(), Some(kept(&exe).as_path()));
        update::roll_back(&exe, &trial, &why).unwrap();
        assert_eq!(
            std::fs::read(&exe).unwrap(),
            OLD,
            "the build before is back"
        );
        let outcome = update::last(&exe).unwrap();
        assert!(!outcome.ok && outcome.to == "v9.0.0", "{outcome:?}");
        std::fs::remove_dir_all(at).unwrap();
    }

    /// #59: only the hub's own version fits, whatever its build stamp.
    #[test]
    fn a_release_fits_the_hub_of_its_version() {
        assert!(fits_hub("agent-v0.3.0", "v0.3.0 · build 1a2b3c4"));
        assert!(fits_hub("agent-v0.3.0-beta.2", "v0.3.0-beta.2 · build x"));
        assert!(!fits_hub("agent-v0.3.0", "v0.3.0-beta.2 · build x"));
        assert!(!fits_hub("agent-v0.4.0", "v0.3.0 · build 1a2b3c4"));
        assert!(!fits_hub("agent-v0.3.0", ""));
    }

    /// The release host, served locally as GitHub answers: the newest agent release, refused when
    /// not newer, its build fetched and checked.
    #[test]
    fn the_newest_release_comes_from_the_host() {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.server_addr().to_ip().unwrap());
        let at = dir("host");
        let build = KEY.with(|k| release(&at, "agent-v9.0.0", GOOD, k));
        let folder = build.parent().unwrap().to_owned();
        let name = own_file().unwrap();
        let list = serde_json::json!([
            {"tag_name": "hub-v9.9.0", "draft": false, "assets": []},
            {"tag_name": "agent-v9.0.0", "draft": false, "assets": [
                {"name": "SHA256SUMS", "browser_download_url": format!("{base}/SHA256SUMS")},
                {"name": "SHA256SUMS.sig", "browser_download_url": format!("{base}/SHA256SUMS.sig")},
                {"name": name, "browser_download_url": format!("{base}/{name}")},
            ]},
        ])
        .to_string();
        std::thread::spawn(move || {
            for request in server.incoming_requests() {
                let file = request.url().trim_start_matches('/').to_owned();
                let body = if file == "releases" {
                    list.clone().into_bytes()
                } else {
                    std::fs::read(folder.join(&file)).unwrap_or_default()
                };
                let _ = request.respond(tiny_http::Response::from_data(body));
            }
        });
        let url = format!("{base}/releases");
        assert_eq!(newer_on_host(&url, "v0.2.0").unwrap(), ["agent-v9.0.0"]);
        assert!(newer_on_host(&url, "v9.0.0").unwrap().is_empty());
        assert_eq!(
            tag_from_host(&url, "agent-v9.0.0", &key()).unwrap().build,
            GOOD
        );
        assert!(tag_from_host(&url, "agent-v8.0.0", &key()).is_err());
        let release = from_host(&url, "v0.2.0", &key()).unwrap();
        assert_eq!(
            (release.tag.as_str(), release.build.as_slice()),
            ("agent-v9.0.0", GOOD)
        );
        assert_eq!(
            from_host(&url, "v9.0.0", &key()).err().as_deref(),
            Some("No update available")
        );
        std::fs::remove_dir_all(at).unwrap();
    }
}
