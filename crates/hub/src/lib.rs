//! # Maker Connect hub
//!
//! The website and the API machines report to. One binary with one SQLite file and no
//! other services, so it runs on a Pi, a NAS, an old laptop or in Docker; everything
//! belongs to a space ([`store`]), so the same software could serve many makerspaces.
//!
//! - `GET /`: the machines of the space, live; `POST /pair`: add a machine with its code.
//! - `GET /api/machines`: the same list as JSON; `GET /api/machines/stream`: that list
//!   again on every change, as server-sent events, for the page.
//! - `/p/...`: the printer side of Prusa Connect, so a Buddy-firmware Prusa (a MINI)
//!   reports here itself, with no agent ([`prusa_connect`]).
//!
//! - `/login`, `/setup`, `/logout`: people sign in ([`auth`]); every other page and API
//!   needs a session, except the routes machines use with their own tokens.

// #15 (lane 3b): no code path holds the SQLite lock (`Store::lock`) while it awaits
// Postgres; clippy refuses a guard held across an `.await` (scripts/check.sh runs it with -D warnings).
#![deny(clippy::await_holding_lock)]

pub mod about;
pub mod access;
pub mod accounts;
pub mod apps;
pub mod auth;
pub mod backup;
pub mod bgcode;
#[cfg(feature = "cameras")]
pub mod cameras;
pub mod codes;
pub mod commands;
pub mod dates;
pub mod devices;
pub mod etag;
pub mod farm;
pub mod files;
pub mod gcode;
pub mod gcodeviewer;
pub mod grbl_alarms;
pub mod guides;
pub mod instance;
pub mod jobs_page;
pub mod laser_design;
pub mod link;
pub mod materials;
pub mod octoprint_upload;
pub mod pages;
pub mod profiles;
pub mod queue;
pub mod quota;
pub mod safety;
pub mod samples;
pub mod spaceapi;
pub mod stock;
pub mod store;
pub mod tracking;
pub mod trainings;
pub mod updates;
pub mod web;

pub use store::Store;

pub(crate) use devices::legacy_gcode::{
    action, jog_command, jog_move, probe_gcode, prusa_mk3_machine,
};
#[cfg(feature = "dev-virtual")]
pub use devices::virtual_machines;
pub use devices::{printer_files, prusa_connect, simplyprint};
pub(crate) use link::{agent_job, agent_of, peer_address};
pub use pages::{
    access_page, add_machine_page, files_page, label_page, machine_page, now_page,
    permissions_page, projects_page, space_page,
};
pub use web::router::app;
pub(crate) use web::router::{done, failed};
pub(crate) use web::shell::{PAGE, STYLE, escape, header};

/// The Space page's Cameras tab (empty without the feature, or for who may not manage them).
pub(crate) async fn cameras_space_tab(
    store: &Store,
    access: &access::Access,
    machines: &[store::Machine],
) -> String {
    #[cfg(feature = "cameras")]
    return cameras::page::space_tab(store, access, machines).await;
    #[cfg(not(feature = "cameras"))]
    {
        let _ = (store, access, machines);
        String::new()
    }
}

/// The cameras' style, for a machine page's Camera tab (empty without the feature).
pub(crate) fn cameras_style() -> &'static str {
    #[cfg(feature = "cameras")]
    return cameras::page::CAMERAS_STYLE;
    #[cfg(not(feature = "cameras"))]
    ""
}
