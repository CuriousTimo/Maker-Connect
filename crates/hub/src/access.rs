//! Who may do what, in which space: roles, rights per machine, invites, API tokens and the
//! audit log. The model of the wiki's *Design: Multi-Tenant Hub*:
//!
//! - A **membership** puts a user in a space with a role: *owner* (everything, and owners),
//!   *admin* (machines, members, tokens), *member* (files, materials, machines as far as
//!   their rights go), *guest* (looks only).
//! - A machine is open to members (they may run jobs and operate it), or needs an
//!   **induction**: then a member may use it only as far as a grant says (*use*: jobs and
//!   labels; *operate*: also move, heat, send G-code), until the grant's end if it has one.
//!   Owners and admins manage every machine; guests only look.
//! - **API tokens** belong to a space and act with a role (at most their maker's); Moonraker
//!   and the OctoPrint plugin, which send no headers, put theirs in the address
//!   (`http://host:8460/t/<token>/…`), other clients send `Authorization: Bearer`.
//! - Every route says what it needs ([`RULES`]); the guard applies it after the route is
//!   matched ([`permit`]), so a route without a rule is refused, never let through. What
//!   changed something goes into the space's **audit log**, with who did it.
//!
//! The space is the boundary: a request carries one [`Access`], and handlers take the space
//! from it, nowhere else.

use crate::Store;
use crate::store::{Legacy, now};

pub mod actions;
use actions::Gate;
mod grants;
pub mod times;
use axum::{
    extract::{FromRequestParts, MatchedPath, RawPathParams, Request, State},
    http::{Method, StatusCode, request::Parts},
    middleware::Next,
    response::{IntoResponse, Response},
};
pub use grants::Grants;
use serde::Serialize;

/// A role in a space, from least to most.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Guest,
    Member,
    /// The space's daily staff under an admin (decisions/20261119-host-role-and-area-rights.md): a space
    /// role only, named per space (`spaces.host_label`).
    Host,
    Admin,
    Owner,
}

impl Role {
    pub fn parse(text: &str) -> Option<Role> {
        Some(match text {
            "guest" => Role::Guest,
            "member" => Role::Member,
            "host" => Role::Host,
            "admin" => Role::Admin,
            "owner" => Role::Owner,
            _ => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Role::Guest => "guest",
            Role::Member => "member",
            Role::Host => "host",
            Role::Admin => "admin",
            Role::Owner => "owner",
        }
    }

    pub const ALL: [Role; 5] = [
        Role::Owner,
        Role::Admin,
        Role::Host,
        Role::Member,
        Role::Guest,
    ];
}

/// What someone may do with one machine, from least to most.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// See it.
    View,
    /// Run jobs on it, print labels, say what is loaded.
    Use,
    /// Also move it, heat it, send it G-code.
    Operate,
    /// Also its settings, its access, removing it.
    Manage,
}

impl Level {
    pub fn parse(text: &str) -> Option<Level> {
        Some(match text {
            "view" => Level::View,
            "use" => Level::Use,
            "operate" => Level::Operate,
            "manage" => Level::Manage,
            _ => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Level::View => "view",
            Level::Use => "use",
            Level::Operate => "operate",
            Level::Manage => "manage",
        }
    }
}

/// Who a request acts for, in which space.
#[derive(Debug, Clone, Serialize)]
pub struct Access {
    /// The person (for a token: who made it).
    pub user_id: i64,
    /// As the audit log says it: their name, or the token's.
    pub actor: String,
    pub space: i64,
    pub role: Role,
    #[serde(skip)]
    pub token_id: Option<i64>,
    #[serde(skip)]
    pub session_id: Option<i64>,
    pub instance_admin: bool,
}

impl<S: Send + Sync> FromRequestParts<S> for Access {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        parts
            .extensions
            .get::<Access>()
            .cloned()
            .ok_or_else(|| (StatusCode::FORBIDDEN, "not in a space").into_response())
    }
}

/// What a route needs (docs/design/authz.md, "The decision on a request"): an action or a gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    /// What lets a caller through a route that needs no action.
    Gate(Gate),
    /// An area action, held by the caller's role ([`actions::role_areas`]). On a `/machines/{id}/`
    /// route the machine must be of the space too.
    Area(actions::Actions),
    /// Device actions on the machine in the path (`{id}`), which must be in the space.
    Device(actions::Actions),
    /// No action exists for the route yet: today's role, kept as a gate named by the reason.
    Role(Role, &'static str),
    /// No action exists for the route yet: today's level, kept as a gate named by the reason.
    Machine(Level, &'static str),
}

/// Every route, by method and path as the router has it, with what it needs and, for what
/// changes something, how the audit log says it (`None`: not logged). A route missing here
/// is refused. GET and HEAD not listed need the `space.member` gate.
pub const RULES: &[(&str, &str, Need, Option<&str>)] = &[
    // Signing in, and machines that bring their own tokens.
    ("*", "/login", Need::Gate(Gate::Public), None),
    ("*", "/setup", Need::Gate(Gate::Public), None),
    ("*", "/logo.svg", Need::Gate(Gate::Public), None),
    ("*", "/logo-large.svg", Need::Gate(Gate::Public), None),
    ("*", "/logo-large-dark.svg", Need::Gate(Gate::Public), None),
    ("*", "/p/register", Need::Gate(Gate::Public), None),
    // PrusaLink's check and its link (crate::prusa_connect); the link goes to Machines → Add,
    // which asks its own rule.
    ("GET", "/info", Need::Gate(Gate::Public), None),
    (
        "GET",
        "/add-printer/connect/{printer_type}/{code}",
        Need::Gate(Gate::Public),
        None,
    ),
    ("*", "/p/telemetry", Need::Gate(Gate::Public), None),
    ("*", "/p/events", Need::Gate(Gate::Public), None),
    ("*", "/p/ws", Need::Gate(Gate::Public), None),
    // A slicer's OctoPrint host (crate::octoprint_upload): a space API token as OctoPrint reads a
    // key, checked by the routes; uploading needs the member role.
    // Only a redirect to the printer's page, which asks for a sign-in itself.
    (
        "GET",
        "/octoprint/{machine}",
        Need::Gate(Gate::Public),
        None,
    ),
    (
        "GET",
        "/octoprint/{machine}/",
        Need::Gate(Gate::Public),
        None,
    ),
    (
        "GET",
        "/octoprint/{machine}/api/version",
        Need::Gate(Gate::Public),
        None,
    ),
    (
        "POST",
        "/octoprint/{machine}/api/files/{target}",
        Need::Gate(Gate::Public),
        None,
    ),
    (
        "GET",
        "/octoprint/{machine}/api/files/{target}/{*filename}",
        Need::Gate(Gate::Public),
        None,
    ),
    (
        "GET",
        "/octoprint/{machine}/downloads/files/local/{*filename}",
        Need::Gate(Gate::Public),
        None,
    ),
    // A door controller's build (part 7): its own token, checked by the handler.
    (
        "GET",
        "/p/door-controller/firmware",
        Need::Gate(Gate::Public),
        None,
    ),
    // An agent's USB camera: registered with the printer's token (checked by the route), then its
    // stills with the camera's own token and fingerprint (crate::cameras::agent).
    ("*", "/p/camera", Need::Gate(Gate::Public), None),
    ("*", "/c/snapshot", Need::Gate(Gate::Public), None),
    // The agent fetches a file to print with its Token (the route checks it is placed there).
    (
        "GET",
        "/p/teams/{team}/files/{hash}/raw",
        Need::Gate(Gate::Public),
        None,
    ),
    ("*", "/simplyprint/{token}", Need::Gate(Gate::Public), None),
    (
        "*",
        "/simplyprint/{token}/jobs/{job}/file",
        Need::Gate(Gate::Public),
        None,
    ),
    (
        "*",
        "/simplyprint/{token}/{*rest}",
        Need::Gate(Gate::Public),
        None,
    ),
    ("*", "/invite/{token}", Need::Gate(Gate::Public), None),
    ("GET", "/api/apps/v1/info", Need::Gate(Gate::Public), None),
    // Programs with an API token (crate::apps).
    (
        "POST",
        "/api/apps/v1/files",
        Need::Area(actions::FILES_MANAGE),
        Some("sent a file from a program"),
    ),
    // HS13: the LaserFoundry fork the hub serves; the handlers also ask that the person may use a laser.
    ("GET", "/prepare", Need::Gate(Gate::SpaceMember), None),
    // #6: the label editor; printing asks `/files/{id}/print`'s own permission.
    ("GET", "/prepare/label", Need::Gate(Gate::SpaceMember), None),
    // #6 step 5: the space's saved label designs, kept as files are (labels have no area action
    // of their own, OQ-14).
    (
        "GET",
        "/api/v1/label-designs",
        Need::Area(actions::FILES_VIEW),
        None,
    ),
    (
        "POST",
        "/api/v1/label-designs",
        Need::Area(actions::FILES_MANAGE),
        Some("saved a label design"),
    ),
    (
        "GET",
        "/api/v1/label-designs/{id}",
        Need::Area(actions::FILES_VIEW),
        None,
    ),
    (
        "PUT",
        "/api/v1/label-designs/{id}",
        Need::Area(actions::FILES_MANAGE),
        Some("saved a label design"),
    ),
    (
        "DELETE",
        "/api/v1/label-designs/{id}",
        Need::Area(actions::FILES_MANAGE),
        Some("removed a label design"),
    ),
    // #308: the label editor's fonts.
    (
        "GET",
        "/prepare/fonts/{file}",
        Need::Gate(Gate::SpaceMember),
        None,
    ),
    (
        "GET",
        "/laser-design",
        Need::Area(actions::FILES_MANAGE),
        None,
    ),
    (
        "GET",
        "/laser-design/",
        Need::Area(actions::FILES_MANAGE),
        None,
    ),
    (
        "GET",
        "/laser-design/{*file}",
        Need::Area(actions::FILES_MANAGE),
        None,
    ),
    (
        "GET",
        "/api/laser-design/lasers",
        Need::Area(actions::FILES_MANAGE),
        None,
    ),
    // Jobs (crate::jobs_page, #71): every member views every machine of the space (`grants_for`).
    ("GET", "/jobs", Need::Gate(Gate::SpaceMember), None),
    ("GET", "/api/v1/jobs", Need::Gate(Gate::SpaceMember), None),
    // The event stream (authz.md: gate `space.member`, or a token in its own space); each event
    // filtered by device_access (crate::web::events).
    ("GET", "/api/v1/events", Need::Gate(Gate::SpaceMember), None),
    // Guides (crate::guides): everyone in the space reads what is published; staff write.
    (
        "GET",
        "/guides/{id}/edit",
        Need::Area(actions::SPACE_MANAGE),
        None,
    ),
    (
        "POST",
        "/api/guides",
        Need::Area(actions::SPACE_MANAGE),
        Some("started a guide"),
    ),
    (
        "POST",
        "/api/guides/{id}",
        Need::Area(actions::SPACE_MANAGE),
        Some("edited a guide"),
    ),
    (
        "POST",
        "/api/guides/{id}/publish",
        Need::Area(actions::SPACE_MANAGE),
        Some("published a guide"),
    ),
    (
        "POST",
        "/api/guides/{id}/remove",
        Need::Area(actions::SPACE_MANAGE),
        Some("removed a guide"),
    ),
    (
        "POST",
        "/api/guides/photos",
        Need::Area(actions::SPACE_MANAGE),
        Some("added a photo to a guide"),
    ),
    // Materials (crate::materials, #275): reading the catalogue `stock.view`, its import `stock.manage`
    // (design materials.md Q5; authz.md: guest has `stock.view`, admin every area action).
    // ponytail: the roles' defaults, not yet the space's own lowest role per action (authz.md).
    (
        "GET",
        "/api/v1/materials/catalogue",
        Need::Area(actions::STOCK_VIEW),
        None,
    ),
    (
        "GET",
        "/api/v1/materials/catalogue/brands",
        Need::Area(actions::STOCK_VIEW),
        None,
    ),
    (
        "GET",
        "/api/v1/materials/types",
        Need::Area(actions::STOCK_VIEW),
        None,
    ),
    (
        "POST",
        "/api/v1/materials/catalogue/download",
        Need::Area(actions::STOCK_MANAGE),
        Some("started the catalogue import"),
    ),
    (
        "GET",
        "/api/v1/materials/materials",
        Need::Area(actions::STOCK_VIEW),
        None,
    ),
    (
        "GET",
        "/api/v1/materials/materials/{uuid}",
        Need::Area(actions::STOCK_VIEW),
        None,
    ),
    (
        "GET",
        "/api/v1/materials/list-filters",
        Need::Area(actions::STOCK_VIEW),
        None,
    ),
    // A person's own custom materials, favourites and filters: Connect Local's `operate_resource`
    // (behaviour §3, cases 147, 148, 156), ours `stock.use` (authz.md: member and up).
    (
        "POST",
        "/api/v1/materials/custom-materials",
        Need::Area(actions::STOCK_USE),
        Some("made a custom material"),
    ),
    (
        "PATCH",
        "/api/v1/materials/custom-materials/{uuid}",
        Need::Area(actions::STOCK_USE),
        Some("changed a custom material"),
    ),
    (
        "DELETE",
        "/api/v1/materials/custom-materials/{uuid}",
        Need::Area(actions::STOCK_USE),
        Some("removed a custom material"),
    ),
    (
        "PUT",
        "/api/v1/materials/favourites/{uuid}",
        Need::Area(actions::STOCK_USE),
        None,
    ),
    (
        "DELETE",
        "/api/v1/materials/favourites/{uuid}",
        Need::Area(actions::STOCK_USE),
        None,
    ),
    (
        "PUT",
        "/api/v1/materials/list-filters",
        Need::Area(actions::STOCK_USE),
        None,
    ),
    // The label printers' tapes and rolls (ours): read like the catalogue.
    (
        "GET",
        "/api/v1/materials/label-media",
        Need::Area(actions::STOCK_VIEW),
        None,
    ),
    // Label stock (ours): read like the spools, changed like them.
    (
        "GET",
        "/api/v1/materials/label-rolls",
        Need::Area(actions::STOCK_VIEW),
        None,
    ),
    (
        "POST",
        "/api/v1/materials/label-rolls",
        Need::Area(actions::STOCK_USE),
        Some("added label rolls"),
    ),
    (
        "DELETE",
        "/api/v1/materials/label-rolls/{id}",
        Need::Area(actions::STOCK_USE),
        Some("deleted a label roll"),
    ),
    (
        "PUT",
        "/api/v1/materials/label-favourites",
        Need::Area(actions::STOCK_USE),
        None,
    ),
    (
        "DELETE",
        "/api/v1/materials/label-favourites",
        Need::Area(actions::STOCK_USE),
        None,
    ),
    // Locations and spools (step 3): Connect Local's viewer reads them and is refused every write
    // (cases 304a–e); ours guest reads, member and up write, as step 2.
    (
        "GET",
        "/api/v1/materials/locations",
        Need::Area(actions::STOCK_VIEW),
        None,
    ),
    (
        "POST",
        "/api/v1/materials/locations",
        Need::Area(actions::STOCK_USE),
        Some("added a location"),
    ),
    (
        "PATCH",
        "/api/v1/materials/locations/{id}",
        Need::Area(actions::STOCK_USE),
        Some("renamed a location"),
    ),
    (
        "DELETE",
        "/api/v1/materials/locations/{id}",
        Need::Area(actions::STOCK_USE),
        Some("removed a location"),
    ),
    (
        "GET",
        "/api/v1/materials/spools",
        Need::Area(actions::STOCK_VIEW),
        None,
    ),
    (
        "GET",
        "/api/v1/materials/materials/{uuid}/spools",
        Need::Area(actions::STOCK_VIEW),
        None,
    ),
    (
        "POST",
        "/api/v1/materials/spools",
        Need::Area(actions::STOCK_USE),
        Some("added spools"),
    ),
    (
        "PATCH",
        "/api/v1/materials/spools/{id}",
        Need::Area(actions::STOCK_USE),
        Some("changed a spool"),
    ),
    (
        "DELETE",
        "/api/v1/materials/spools/{id}",
        Need::Area(actions::STOCK_USE),
        Some("removed a spool"),
    ),
    (
        "POST",
        "/api/v1/materials/spools/delete",
        Need::Area(actions::STOCK_USE),
        Some("removed spools"),
    ),
    (
        "POST",
        "/api/v1/materials/spools/{id}/merge",
        Need::Area(actions::STOCK_USE),
        Some("merged a spool"),
    ),
    // Spoolman's API over Materials (#126, crate::materials::spoolman): read like the spools; `use`
    // changes a spool like a spool's change.
    (
        "GET",
        "/spoolman/api/v1/",
        Need::Area(actions::STOCK_VIEW),
        None,
    ),
    (
        "GET",
        "/spoolman/api/v1/health",
        Need::Area(actions::STOCK_VIEW),
        None,
    ),
    (
        "GET",
        "/spoolman/api/v1/vendor",
        Need::Area(actions::STOCK_VIEW),
        None,
    ),
    (
        "GET",
        "/spoolman/api/v1/vendor/{id}",
        Need::Area(actions::STOCK_VIEW),
        None,
    ),
    (
        "GET",
        "/spoolman/api/v1/filament",
        Need::Area(actions::STOCK_VIEW),
        None,
    ),
    (
        "GET",
        "/spoolman/api/v1/filament/{id}",
        Need::Area(actions::STOCK_VIEW),
        None,
    ),
    (
        "GET",
        "/spoolman/api/v1/spool",
        Need::Area(actions::STOCK_VIEW),
        None,
    ),
    (
        "GET",
        "/spoolman/api/v1/spool/{id}",
        Need::Area(actions::STOCK_VIEW),
        None,
    ),
    (
        "GET",
        "/spoolman/api/v1/setting",
        Need::Area(actions::STOCK_VIEW),
        None,
    ),
    (
        "GET",
        "/spoolman/api/v1/setting/{key}",
        Need::Area(actions::STOCK_VIEW),
        None,
    ),
    (
        "PUT",
        "/spoolman/api/v1/spool/{id}/use",
        Need::Area(actions::STOCK_USE),
        Some("used filament of a spool"),
    ),
    // Printer tools (#284): read like the spools; a change like a spool's.
    (
        "GET",
        "/api/v1/materials/printers/tools",
        Need::Area(actions::STOCK_VIEW),
        None,
    ),
    (
        "GET",
        "/api/v1/materials/printers/{device}/tools",
        Need::Area(actions::STOCK_VIEW),
        None,
    ),
    (
        "PUT",
        "/api/v1/materials/printers/{device}/tools/{tool}",
        Need::Area(actions::STOCK_USE),
        Some("put a material on a tool"),
    ),
    (
        "DELETE",
        "/api/v1/materials/printers/{device}/tools/{tool}",
        Need::Area(actions::STOCK_USE),
        Some("took a material off a tool"),
    ),
    // Dry box slots (ours): read like the locations, set like them.
    (
        "GET",
        "/api/v1/materials/dryboxes",
        Need::Area(actions::STOCK_VIEW),
        None,
    ),
    (
        "PUT",
        "/api/v1/materials/locations/{id}/drybox",
        Need::Area(actions::STOCK_USE),
        Some("made a location a dry box"),
    ),
    (
        "PUT",
        "/api/v1/materials/spools/{id}/slot",
        Need::Area(actions::STOCK_USE),
        Some("put a spool in a slot"),
    ),
    // Laser materials (ours, crate::materials::laser, item 8): read like the spools, changed like them.
    (
        "GET",
        "/api/v1/materials/laser-sheets",
        Need::Area(actions::STOCK_VIEW),
        None,
    ),
    (
        "POST",
        "/api/v1/materials/laser-sheets",
        Need::Area(actions::STOCK_USE),
        Some("added a laser sheet"),
    ),
    (
        "DELETE",
        "/api/v1/materials/laser-sheets/{id}",
        Need::Area(actions::STOCK_USE),
        Some("removed a laser sheet"),
    ),
    (
        "POST",
        "/api/v1/materials/laser-sheets/{id}/settings",
        Need::Area(actions::STOCK_USE),
        Some("added a laser setting"),
    ),
    (
        "DELETE",
        "/api/v1/materials/laser-settings/{id}",
        Need::Area(actions::STOCK_USE),
        Some("removed a laser setting"),
    ),
    // A spool weighed on a scale (ours, #134): the scales read like the spools, a weighing changes
    // a spool like them.
    (
        "GET",
        "/api/v1/materials/scales",
        Need::Area(actions::STOCK_VIEW),
        None,
    ),
    (
        "POST",
        "/api/v1/materials/spools/{id}/weigh",
        Need::Area(actions::STOCK_USE),
        Some("weighed a spool"),
    ),
    // One's own.
    ("POST", "/logout", Need::Gate(Gate::Session), None),
    ("GET", "/api/me", Need::Gate(Gate::Session), None),
    ("GET", "/welcome", Need::Gate(Gate::Session), None),
    ("POST", "/spaces/switch", Need::Gate(Gate::Session), None),
    ("POST", "/spaces", Need::Gate(Gate::Session), None),
    ("POST", "/account/password", Need::Gate(Gate::Session), None),
    (
        "POST",
        "/instance/open-spaces",
        Need::Gate(Gate::InstanceAdmin),
        None,
    ),
    // Instance (crate::instance).
    ("GET", "/instance", Need::Gate(Gate::InstanceAdmin), None),
    // Usage statistics, yes or no (crate::tracking, #318).
    (
        "POST",
        "/instance/tracking",
        Need::Gate(Gate::InstanceAdmin),
        None,
    ),
    (
        "GET",
        "/api/v1/instance/agents",
        Need::Gate(Gate::InstanceAdmin),
        None,
    ),
    (
        "POST",
        "/instance/devices/{id}/space",
        Need::Gate(Gate::InstanceAdmin),
        None,
    ),
    (
        "POST",
        "/instance/agents/{id}/space",
        Need::Gate(Gate::InstanceAdmin),
        None,
    ),
    (
        "POST",
        "/instance/devices/{id}/forget",
        Need::Gate(Gate::InstanceAdmin),
        None,
    ),
    // A door controller's firmware (crate::access_page::update), audited in its space.
    (
        "POST",
        "/instance/devices/{id}/update",
        Need::Gate(Gate::InstanceAdmin),
        None,
    ),
    // An agent's update to the hub's own release (crate::instance, part 6b), audited in its space.
    (
        "POST",
        "/api/v1/instance/agents/{id}/update",
        Need::Gate(Gate::InstanceAdmin),
        None,
    ),
    // Updating the hub (crate::updates).
    ("GET", "/api/update", Need::Gate(Gate::InstanceAdmin), None),
    (
        "POST",
        "/about/update",
        Need::Gate(Gate::InstanceAdmin),
        None,
    ),
    // The space.
    (
        "POST",
        "/space/name",
        Need::Area(actions::SPACE_MANAGE),
        Some("renamed the space"),
    ),
    (
        "POST",
        "/organisation/name",
        Need::Area(actions::ORGANISATION_MANAGE),
        Some("renamed the organisation"),
    ),
    (
        "POST",
        "/space/invites",
        Need::Area(actions::SPACE_MEMBERS_MANAGE),
        Some("made an invite link"),
    ),
    (
        "POST",
        "/space/invites/{id}/revoke",
        Need::Area(actions::SPACE_MEMBERS_MANAGE),
        Some("revoked an invite link"),
    ),
    (
        "POST",
        "/space/members/{user}/role",
        Need::Area(actions::SPACE_MEMBERS_MANAGE),
        Some("changed a member's role"),
    ),
    (
        "POST",
        "/space/members/{user}/remove",
        Need::Area(actions::SPACE_MEMBERS_MANAGE),
        Some("removed a member"),
    ),
    (
        "POST",
        "/space/tokens",
        Need::Area(actions::TOKENS_MANAGE),
        Some("made an API token"),
    ),
    (
        "POST",
        "/space/tokens/{id}/revoke",
        Need::Area(actions::TOKENS_MANAGE),
        Some("revoked an API token"),
    ),
    // A door controller's lock (part 7): a Space admin, until who may open which door is built.
    (
        "POST",
        "/space/devices/open",
        Need::Role(Role::Admin, "door module, OQ-10"),
        Some("opened a lock"),
    ),
    // A measurement's cell, typed in on its report (#296).
    (
        "POST",
        "/measurements/{id}/cell",
        Need::Role(Role::Member, "a measurement's cell: no action yet"),
        Some("named the cell of a measurement"),
    ),
    (
        "POST",
        "/space/devices/name",
        Need::Area(actions::DEVICES_MANAGE),
        Some("renamed a lock"),
    ),
    (
        "POST",
        "/space/displays/shows",
        Need::Area(actions::DEVICES_MANAGE),
        Some("chose what an e-paper tag shows"),
    ),
    (
        "POST",
        "/space/devices/in-use",
        Need::Area(actions::DEVICES_MANAGE),
        Some("set a lock in use or not"),
    ),
    (
        "POST",
        "/space/devices/switch",
        Need::Area(actions::DEVICES_MANAGE),
        Some("set whether a lock has a door switch"),
    ),
    (
        "GET",
        "/api/space/audit",
        Need::Area(actions::AUDIT_VIEW),
        None,
    ),
    // Machines.
    (
        "GET",
        "/machines/add",
        Need::Area(actions::DEVICES_MANAGE),
        None,
    ),
    (
        "GET",
        "/downloads/{name}",
        Need::Role(Role::Admin, "profile downloads: no action yet"),
        None,
    ),
    (
        "POST",
        "/pair",
        Need::Area(actions::DEVICES_MANAGE),
        Some("added a machine"),
    ),
    // With `dev-virtual` only (#162); the rule stays in every build, as `every_change_has_a_rule`
    // reads the routes from the source, whatever the features.
    (
        "POST",
        "/virtual",
        Need::Area(actions::DEVICES_MANAGE),
        Some("added a virtual machine"),
    ),
    (
        "POST",
        "/klipper",
        Need::Area(actions::DEVICES_MANAGE),
        Some("added a Klipper printer"),
    ),
    (
        "POST",
        "/machines/{id}/profile",
        Need::Device(actions::DEVICE_MANAGE),
        Some("chose the profile of"),
    ),
    (
        "POST",
        "/machines/{id}/name",
        Need::Device(actions::DEVICE_MANAGE),
        Some("renamed"),
    ),
    (
        "POST",
        "/machines/{id}/labels",
        Need::Device(actions::DEVICE_MANAGE),
        Some("labelled"),
    ),
    // An instance admin's, and only theirs (design decisions/20261119-device-move.md); the handler
    // writes the audit log of both spaces.
    (
        "POST",
        "/machines/{id}/move",
        Need::Gate(Gate::InstanceAdmin),
        None,
    ),
    (
        "POST",
        "/machines/{id}/remove",
        Need::Device(actions::DEVICE_MANAGE),
        Some("removed"),
    ),
    (
        "POST",
        "/machines/{id}/out-of-use",
        Need::Device(actions::DEVICE_MANAGE),
        Some("changed whether in use"),
    ),
    (
        "POST",
        "/machines/{id}/access",
        Need::Device(actions::DEVICE_MANAGE),
        Some("changed who may use"),
    ),
    // The handlers write the audit log: on which group or machine, for whom.
    (
        "POST",
        "/permissions/people/{user}",
        Need::Area(actions::GRANTS_MANAGE),
        None,
    ),
    (
        "POST",
        "/permissions/groups/{group}/people/{user}",
        Need::Area(actions::GRANTS_MANAGE),
        None,
    ),
    (
        "POST",
        "/permissions/people/{user}/permission",
        Need::Area(actions::GRANTS_MANAGE),
        None,
    ),
    (
        "POST",
        "/permissions/groups",
        Need::Area(actions::DEVICES_MANAGE),
        None,
    ),
    (
        "POST",
        "/permissions/groups/{group}/remove",
        Need::Area(actions::DEVICES_MANAGE),
        None,
    ),
    (
        "POST",
        "/permissions/groups/{group}/approval",
        Need::Area(actions::DEVICES_MANAGE),
        None,
    ),
    (
        "POST",
        "/permissions/groups/{group}/hours",
        Need::Area(actions::DEVICES_MANAGE),
        None,
    ),
    // Training sessions (crate::trainings, item 7): a host plans; a member signs up; the trainer
    // (checked by the handler) or a host ticks who passed.
    (
        "POST",
        "/trainings",
        Need::Area(actions::GRANTS_MANAGE),
        Some("planned a training"),
    ),
    (
        "POST",
        "/trainings/{session}/remove",
        Need::Area(actions::GRANTS_MANAGE),
        Some("removed a training"),
    ),
    (
        "POST",
        "/trainings/{session}/join",
        Need::Area(actions::SPACE_MEMBERS_VIEW),
        Some("signed up for a training"),
    ),
    (
        "POST",
        "/trainings/{session}/leave",
        Need::Area(actions::SPACE_MEMBERS_VIEW),
        Some("signed off from a training"),
    ),
    (
        "POST",
        "/trainings/{session}/passed/{user}",
        Need::Area(actions::SPACE_MEMBERS_VIEW),
        Some("ticked passed in a training"),
    ),
    (
        "POST",
        "/permissions/groups/{group}/machines",
        Need::Area(actions::DEVICES_MANAGE),
        None,
    ),
    (
        "POST",
        "/permissions/groups/{group}/machines/{machine}/remove",
        Need::Area(actions::DEVICES_MANAGE),
        None,
    ),
    (
        "POST",
        "/permissions/groups/{group}/locks",
        Need::Role(Role::Admin, "door module, OQ-10"),
        None,
    ),
    (
        "POST",
        "/permissions/groups/{group}/locks/{machine}/{lock}/remove",
        Need::Role(Role::Admin, "door module, OQ-10"),
        None,
    ),
    (
        "POST",
        "/permissions/locks",
        Need::Role(Role::Admin, "door module, OQ-10"),
        None,
    ),
    (
        "POST",
        "/permissions/groups/{group}/grants",
        Need::Area(actions::GRANTS_MANAGE),
        None,
    ),
    (
        "POST",
        "/permissions/groups/{group}/grants/{user}/remove",
        Need::Area(actions::GRANTS_MANAGE),
        None,
    ),
    (
        "POST",
        "/machines/{id}/grants",
        Need::Device(actions::DEVICE_MANAGE),
        Some("gave permission on"),
    ),
    (
        "POST",
        "/machines/{id}/grants/{user}/remove",
        Need::Device(actions::DEVICE_MANAGE),
        Some("took permission away on"),
    ),
    (
        "POST",
        "/machines/{id}/laser",
        Need::Device(actions::DEVICE_MANAGE),
        Some("set the laser module of"),
    ),
    (
        "POST",
        "/machines/{id}/bed",
        Need::Device(actions::DEVICE_MANAGE),
        Some("set the bed size of"),
    ),
    (
        "POST",
        "/machines/{id}/command",
        // Moving and heating; typed G-code also needs `device.gcode` (crate::commands::command).
        Need::Device(actions::DEVICE_MOVE | actions::DEVICE_HEAT),
        Some("sent a command to"),
    ),
    // A ZOYI meter's waveforms (part 16, step 6): read from its agent while this is open.
    (
        "GET",
        "/machines/{id}/waveform",
        Need::Device(actions::DEVICE_VIEW),
        None,
    ),
    // A ZOYI meter's DMM log (part 16, step 4): started and stopped as its settings are set.
    (
        "POST",
        "/machines/{id}/meter-log/start",
        Need::Device(actions::DEVICE_MOVE | actions::DEVICE_HEAT),
        Some("started a DMM log on"),
    ),
    (
        "POST",
        "/machines/{id}/meter-log/stop",
        Need::Device(actions::DEVICE_MOVE | actions::DEVICE_HEAT),
        Some("stopped the DMM log on"),
    ),
    // A Marlin printer's settings backup (#150): `M503` and what it answered. Who may is our UI's
    // choice: an admin's tool, so `device.manage`.
    (
        "POST",
        "/machines/{id}/settings-backup",
        Need::Device(actions::DEVICE_MANAGE),
        Some("backed up the settings of"),
    ),
    (
        "GET",
        "/machines/{id}/settings-backups/{backup}",
        Need::Device(actions::DEVICE_MANAGE),
        None,
    ),
    (
        "POST",
        "/machines/{id}/settings-backups/{backup}/remove",
        Need::Device(actions::DEVICE_MANAGE),
        Some("removed a settings backup of"),
    ),
    (
        "POST",
        "/machines/{id}/job",
        Need::Device(actions::JOB_CONTROL),
        Some("paused, resumed or stopped the job on"),
    ),
    // HS7b: Start burn fires the laser: its grant by name (#314); operate, PPE and a session are checked
    // in the handler (memory maker-connect-laser-never-unattended).
    (
        "POST",
        "/machines/{id}/start-burn",
        Need::Device(actions::MC_LASER_START),
        Some("started the burn on"),
    ),
    (
        "POST",
        "/machines/{id}/taken",
        Need::Device(actions::JOB_CONTROL),
        Some("took the print off"),
    ),
    (
        "POST",
        "/machines/{id}/not-ready",
        Need::Device(actions::JOB_CONTROL),
        Some("said it is not ready after all:"),
    ),
    // A button of the question on its screen.
    (
        "POST",
        "/machines/{id}/answer",
        Need::Device(actions::JOB_CONTROL),
        Some("answered the question on the screen of"),
    ),
    // One of the print's objects on a Prusa on Connect (#213).
    (
        "POST",
        "/machines/{id}/cancel-object",
        Need::Device(actions::JOB_CONTROL),
        Some("cancelled an object of the print on"),
    ),
    (
        "POST",
        "/machines/{id}/uncancel-object",
        Need::Device(actions::JOB_CONTROL),
        Some("un-cancelled an object of the print on"),
    ),
    (
        "POST",
        "/machines/{id}/media",
        Need::Device(actions::JOB_CONTROL),
        Some("said what is loaded in"),
    ),
    // A printer's storage on its Connect: a Prusa's USB stick, a Marlin agent's storage
    // (crate::printer_files).
    (
        "GET",
        "/api/machines/{id}/usb",
        Need::Device(actions::DEVICE_VIEW),
        None,
    ),
    (
        "GET",
        "/machines/{id}/usb/preview",
        Need::Device(actions::DEVICE_VIEW),
        None,
    ),
    (
        "POST",
        "/machines/{id}/usb/print",
        Need::Device(actions::JOB_START),
        Some("printed from the storage of"),
    ),
    (
        "POST",
        "/machines/{id}/usb/delete",
        Need::Device(actions::JOB_CONTROL),
        Some("deleted from the storage of"),
    ),
    (
        "POST",
        "/machines/{id}/usb/folder",
        Need::Device(actions::JOB_CONTROL),
        Some("made a folder on the storage of"),
    ),
    (
        "POST",
        "/machines/{id}/usb/send",
        Need::Device(actions::JOB_START),
        Some("sent a file to the storage of"),
    ),
    (
        "POST",
        "/machines/{id}/usb/upload",
        Need::Device(actions::JOB_START),
        Some("sent a file from their computer to the storage of"),
    ),
    (
        "POST",
        "/machines/{id}/usb/replace",
        Need::Device(actions::JOB_START),
        Some("replaced a file on the storage of"),
    ),
    // The farm (crate::farm): projects and parts are work; confirming a plate is using the
    // machine; a machine joins the queue by who manages it; a count corrected by an admin.
    (
        "POST",
        "/api/projects",
        Need::Area(actions::FARM_USE),
        Some("made a project"),
    ),
    (
        "POST",
        "/api/projects/{id}",
        Need::Area(actions::FARM_USE),
        Some("changed a project"),
    ),
    (
        "POST",
        "/api/projects/{id}/remove",
        Need::Area(actions::FARM_USE),
        Some("removed a project"),
    ),
    (
        "POST",
        "/api/projects/{id}/parts",
        Need::Area(actions::FARM_USE),
        Some("added a part"),
    ),
    (
        "POST",
        "/api/parts/{id}",
        Need::Area(actions::FARM_USE),
        Some("changed a part"),
    ),
    (
        "POST",
        "/api/parts/{id}/remove",
        Need::Area(actions::FARM_USE),
        Some("removed a part"),
    ),
    (
        "POST",
        "/api/parts/{id}/files",
        Need::Area(actions::FARM_USE),
        Some("gave a part a file"),
    ),
    (
        "POST",
        "/api/parts/{id}/files/{file}/remove",
        Need::Area(actions::FARM_USE),
        Some("took a file from a part"),
    ),
    (
        "POST",
        "/api/parts/{id}/count",
        Need::Area(actions::FARM_MANAGE),
        Some("corrected a part's count"),
    ),
    (
        "POST",
        "/machines/{id}/farm",
        Need::Device(actions::DEVICE_MANAGE),
        Some("changed whether the queue sends work to"),
    ),
    // Asking the staff for permission on a machine one may only look at, and answering.
    (
        "POST",
        "/machines/{id}/ask",
        Need::Machine(Level::View, "access requests: no action yet"),
        Some("asked for permission on"),
    ),
    (
        "POST",
        "/permissions/requests/{id}/{answer}",
        Need::Area(actions::GRANTS_MANAGE),
        None,
    ),
    // SpaceAPI (crate::spaceapi, #335): the document public; its settings staff; open/closed host.
    (
        "GET",
        "/spaces/{uid}/spaceapi.json",
        Need::Gate(Gate::Public),
        None,
    ),
    (
        "POST",
        "/space/spaceapi",
        Need::Area(actions::SPACE_MANAGE),
        Some("changed the space's SpaceAPI"),
    ),
    (
        "POST",
        "/space/open",
        Need::Area(actions::GRANTS_MANAGE),
        Some("opened or closed the space"),
    ),
    (
        "POST",
        "/space/host-label",
        Need::Area(actions::SPACE_MANAGE),
        Some("named the host role"),
    ),
    (
        "POST",
        "/space/safety",
        Need::Area(actions::SPACE_MANAGE),
        Some("switched the PPE checks of the space"),
    ),
    // Times (crate::access::times): the space's opening hours and closed days, a group's times.
    (
        "POST",
        "/space/time-zone",
        Need::Area(actions::SPACE_MANAGE),
        Some("set the time zone of the space"),
    ),
    (
        "POST",
        "/space/hours",
        Need::Area(actions::SPACE_MANAGE),
        Some("added opening hours"),
    ),
    (
        "POST",
        "/space/hours/{id}/remove",
        Need::Area(actions::SPACE_MANAGE),
        Some("took opening hours away"),
    ),
    (
        "POST",
        "/space/closed",
        Need::Area(actions::SPACE_MANAGE),
        Some("added closed days"),
    ),
    (
        "POST",
        "/space/closed/{id}/remove",
        Need::Area(actions::SPACE_MANAGE),
        Some("took closed days away"),
    ),
    (
        "POST",
        "/permissions/groups/{group}/times",
        Need::Area(actions::SPACE_MANAGE),
        Some("added a time to a group"),
    ),
    (
        "POST",
        "/permissions/groups/{group}/times/{id}/remove",
        Need::Area(actions::SPACE_MANAGE),
        Some("took a time of a group away"),
    ),
    // A machine's queue (crate::queue): reordering, taking out, `queue.manage` (authz.md; #313, a
    // guest no more). The handler lets a member change their own prints, and staff anything.
    (
        "POST",
        "/machines/{id}/queue/order",
        Need::Area(actions::QUEUE_MANAGE),
        None,
    ),
    (
        "POST",
        "/machines/{id}/queue/{item}/remove",
        Need::Area(actions::QUEUE_MANAGE),
        Some("took a file out of the queue of"),
    ),
    // Jobs need approval (docs/notes/hub-extras.md, item 5): the handler lets a host, admin or
    // owner only.
    (
        "POST",
        "/machines/{id}/queue/{item}/approve",
        Need::Area(actions::QUEUE_MANAGE),
        Some("approved a print in the queue of"),
    ),
    (
        "POST",
        "/machines/{id}/queue/{item}/refuse",
        Need::Area(actions::QUEUE_MANAGE),
        Some("refused a print in the queue of"),
    ),
    // Safety: "I have and wear …" (crate::safety), and what a machine needs.
    (
        "POST",
        "/machines/{id}/ppe",
        Need::Machine(Level::Use, "PPE confirmation: no action yet"),
        Some("confirmed having and wearing the PPE for"),
    ),
    (
        "POST",
        "/machines/{id}/safety",
        Need::Device(actions::DEVICE_MANAGE),
        Some("changed the PPE of"),
    ),
    (
        "POST",
        "/machines/{id}/sheet",
        Need::Device(actions::JOB_CONTROL),
        Some("swapped the build plate of"),
    ),
    (
        "POST",
        "/machines/{id}/upkeep",
        Need::Device(actions::DEVICE_MANAGE),
        Some("set the service interval of"),
    ),
    (
        "POST",
        "/machines/{id}/serviced",
        Need::Device(actions::DEVICE_MANAGE),
        Some("did the maintenance of"),
    ),
    (
        "POST",
        "/machines/{id}/ready",
        Need::Device(actions::JOB_CONTROL),
        Some("set ready"),
    ),
    (
        "POST",
        "/machines/{id}/bad",
        Need::Device(actions::JOB_CONTROL),
        Some("marked a bad print on"),
    ),
    // Files: the machine is in the form; the handler checks its right.
    (
        "POST",
        "/api/files",
        Need::Area(actions::FILES_MANAGE),
        Some("uploaded a file"),
    ),
    (
        "POST",
        "/api/files/examples",
        Need::Area(actions::FILES_MANAGE),
        Some("added the example files"),
    ),
    (
        "POST",
        "/files/{id}/remove",
        Need::Area(actions::FILES_MANAGE),
        Some("removed a file"),
    ),
    (
        "POST",
        "/api/files/remove",
        Need::Area(actions::FILES_MANAGE),
        Some("removed files"),
    ),
    (
        "POST",
        "/files/{id}/print",
        Need::Area(actions::FILES_MANAGE),
        Some("started a job with"),
    ),
    (
        "POST",
        "/files/{id}/frame",
        Need::Area(actions::FILES_MANAGE),
        Some("framed"),
    ),
    ("GET", "/api/codes", Need::Area(actions::FILES_VIEW), None),
    // Cameras (crate::cameras, owner 2026-11-16): watching is checked per camera by its
    // handler (`Legacy::may_view_camera`); adding, changing and removing take an admin.
    ("GET", "/cameras", Need::Gate(Gate::SpaceMember), None),
    ("GET", "/cameras/{id}", Need::Gate(Gate::SpaceMember), None),
    (
        "GET",
        "/cameras/{id}/live",
        Need::Gate(Gate::SpaceMember),
        None,
    ),
    (
        "GET",
        "/cameras/{id}/ws",
        Need::Gate(Gate::SpaceMember),
        None,
    ),
    (
        "GET",
        "/cameras/{id}/status",
        Need::Gate(Gate::SpaceMember),
        None,
    ),
    (
        "GET",
        "/cameras/{id}/snapshot",
        Need::Gate(Gate::SpaceMember),
        None,
    ),
    (
        "POST",
        "/cameras",
        Need::Area(actions::CAMERAS_MANAGE),
        Some("added a camera"),
    ),
    (
        "POST",
        "/cameras/{id}",
        Need::Area(actions::CAMERAS_MANAGE),
        Some("changed a camera"),
    ),
    (
        "POST",
        "/cameras/{id}/remove",
        Need::Area(actions::CAMERAS_MANAGE),
        Some("removed a camera"),
    ),
    // Who sees a room camera: device.view grants (OQ-17 (b)), in Space by a person's session.
    (
        "POST",
        "/cameras/{id}/viewers",
        Need::Area(actions::CAMERAS_MANAGE),
        Some("set who sees a camera"),
    ),
];

/// What a request with this method on this route needs; `None`: no rule, refused.
pub fn need(method: &Method, route: &str) -> Option<(Need, Option<&'static str>)> {
    let found = RULES
        .iter()
        .find(|(m, path, ..)| *path == route && (*m == "*" || *m == method.as_str()));
    match found {
        Some((_, _, need, label)) => Some((*need, *label)),
        None if matches!(*method, Method::GET | Method::HEAD) => {
            Some((Need::Gate(Gate::SpaceMember), None))
        }
        None => None,
    }
}

/// After the route is matched: what it needs, against who asks; then, for what changed
/// something, a line in the audit log.
pub async fn permit(State(store): State<Store>, request: Request, next: Next) -> Response {
    let (mut parts, body) = request.into_parts();
    let params = RawPathParams::from_request_parts(&mut parts, &())
        .await
        .ok();
    let route = parts
        .extensions
        .get::<MatchedPath>()
        .map_or("", |m| m.as_str())
        .to_owned();
    let request = Request::from_parts(parts, body);
    let method = request.method().clone();
    let Some((need, label)) = need(&method, &route) else {
        return (StatusCode::FORBIDDEN, "nobody may do that here").into_response();
    };
    let param = |name: &str| {
        params.as_ref().and_then(|p| {
            p.iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| v.to_owned())
        })
    };
    let access = request.extensions().get::<Access>().cloned();
    let signed = request
        .extensions()
        .get::<crate::accounts::Signed>()
        .is_some();
    // The device actions a route needs on the machine in its path (an area action on a machine's route
    // also needs to see that machine).
    let on_machine = match need {
        Need::Device(wanted) => Some(wanted),
        Need::Machine(level, _) => Some(actions::level_wanted(level)),
        Need::Area(_) if route.starts_with("/machines/{id}/") => Some(actions::DEVICE_VIEW),
        _ => None,
    };
    let allowed = match need {
        Need::Gate(Gate::Public) => Ok(()),
        Need::Gate(Gate::Session) if signed || access.is_some() => Ok(()),
        Need::Gate(Gate::Session) => Err((StatusCode::UNAUTHORIZED, "sign in first")),
        Need::Gate(Gate::SpaceMember) => role_at_least(&access, Role::Guest),
        Need::Role(role, _) => role_at_least(&access, role),
        Need::Area(action) => role_at_least(&access, actions::lowest_role(action)),
        Need::Device(_) | Need::Machine(..) => Ok(()),
        Need::Gate(Gate::InstanceAdmin) => match &access {
            Some(a) if a.instance_admin && a.token_id.is_none() => Ok(()),
            _ if request
                .extensions()
                .get::<crate::accounts::Signed>()
                .is_some_and(|s| s.instance_admin) =>
            {
                Ok(())
            }
            _ => Err((StatusCode::FORBIDDEN, "only who runs the server may")),
        },
    };
    let allowed = match (allowed, on_machine) {
        (Ok(()), Some(wanted)) => match (&access, param("id")) {
            (Some(a), Some(machine)) => match store
                .grants_for(a, Level::View)
                .await
                .map_err(crate::store::BoxError::from)
                .map(|grants| store.lock().unwrap().holds(a, &machine, wanted, &grants))
            {
                Ok(Some(true)) => Ok(()),
                Ok(Some(false)) => Err((StatusCode::FORBIDDEN, action_refusal(wanted))),
                Ok(None) => Err((StatusCode::NOT_FOUND, "no such machine")),
                Err(error) => return crate::failed(error),
            },
            (None, _) => Err((StatusCode::FORBIDDEN, "not in a space")),
            (_, None) => Err((StatusCode::FORBIDDEN, "nobody may do that here")),
        },
        (allowed, _) => allowed,
    };
    if let Err((status, why)) = allowed {
        if status == StatusCode::FORBIDDEN && route.starts_with("/api/v1/materials/") {
            return materials_denied(&method, request.uri().path());
        }
        return (status, why).into_response();
    }
    let response = next.run(request).await;
    if let (Some(label), Some(access)) = (label, &access)
        && (response.status().is_success() || response.status().is_redirection())
    {
        let target = ["id", "user", "external_id", "name", "key"]
            .iter()
            .find_map(|k| param(k))
            .unwrap_or_default();
        let _ = store.audit(access, label, &target, "").await;
    }
    response
}

/// A refusal on a Materials route in Connect Local's form (owner 2026-12-05, "403 in de JSON-vorm
/// van Connect Local"): every 403 observed there is this body (cases 080, 086, 089, 090, 147, 148,
/// 156, 187, 188, 304b, 304d, 304e), `view_resource` for a read (089), `operate_resource` for the
/// rest. `instance` is the path asked, as there; ours has its own mount.
fn materials_denied(method: &axum::http::Method, path: &str) -> Response {
    let action = if method == axum::http::Method::GET {
        "view_resource"
    } else {
        "operate_resource"
    };
    (
        StatusCode::FORBIDDEN,
        [(axum::http::header::CONTENT_TYPE, "application/problem+json")],
        serde_json::json!({
            "code": "core.auth/ACCESS_DENIED",
            "detail": "the subject holds no grant reaching this action",
            "instance": path,
            "params": {"action": action, "object": "sink:materials"},
            "retryable": false,
            "status": 403,
            "title": "The caller may not perform that action on that object",
            "type": "https://beta.prusa3d.com/connect-local/docs/error-codes/#core-auth-access-denied",
        })
        .to_string(),
    )
        .into_response()
}

fn role_at_least(access: &Option<Access>, role: Role) -> Result<(), (StatusCode, &'static str)> {
    match access {
        Some(a) if a.role >= role => Ok(()),
        Some(_) => Err((StatusCode::FORBIDDEN, role_refusal(role))),
        None => Err((StatusCode::FORBIDDEN, "not in a space")),
    }
}

/// The refusal for device actions not held: as for the lowest preset holding them.
pub(crate) fn action_refusal(wanted: actions::Actions) -> &'static str {
    if wanted & actions::DAMAGING != 0 {
        return "this takes its own permission on this machine, given by name: see Space → Members, Permissions…";
    }
    level_refusal(if wanted & actions::DEVICE_MANAGE != 0 {
        Level::Manage
    } else if wanted & !actions::USE != 0 {
        Level::Operate
    } else if wanted & !actions::VIEW != 0 {
        Level::Use
    } else {
        Level::View
    })
}

fn role_refusal(role: Role) -> &'static str {
    match role {
        Role::Guest => "not in this space",
        Role::Member => "guests look only: ask an admin to make you a member",
        Role::Host => "only the space's staff may",
        Role::Admin => "only an admin or owner of the space may",
        Role::Owner => "only an owner of the space may",
    }
}

fn level_refusal(level: Level) -> &'static str {
    match level {
        Level::View => "not in this space",
        Level::Use => "you may not use this machine: it needs permission (Space → Members)",
        Level::Operate => {
            "moving, heating and G-code take 'operate' permission on this machine ('use' is jobs only): see Space → Members"
        }
        Level::Manage => "only an admin or owner of the space may change this machine",
    }
}

/// For a handler whose machine is in the form or the body (printing a file, framing it,
/// loading a spool): whether this access has `level` on it; the refusal otherwise.
pub fn check_machine(
    store: &Legacy,
    access: &Access,
    machine: &str,
    level: Level,
    grants: &Grants,
) -> Result<(), Box<Response>> {
    match store.may(access, machine, level, grants) {
        Some(true) => Ok(()),
        Some(false) => Err(Box::new(
            (StatusCode::FORBIDDEN, level_refusal(level)).into_response(),
        )),
        None => Err(Box::new(
            (StatusCode::NOT_FOUND, "no such machine").into_response(),
        )),
    }
}

/// A space someone is in.
#[derive(Debug, Clone, Serialize)]
pub struct SpaceOf {
    pub id: i64,
    /// Its id under the hood (a UUID), the same wherever it goes.
    pub uid: String,
    pub name: String,
    /// The organisation it is part of, by name.
    pub organisation: String,
    pub role: Role,
}

/// A member of a space, for its page.
#[derive(Debug, Clone, Serialize)]
pub struct Member {
    pub user_id: i64,
    pub name: String,
    pub display_name: String,
    /// The role that counts in this space: the higher of the two below.
    pub role: Role,
    /// Their role in the organisation (in all its spaces), if they are in it.
    pub org_role: Option<Role>,
    /// Their role in this space only, if they have one.
    pub space_role: Option<Role>,
    pub since: i64,
}

/// An invite link (its token is shown once, when made).
#[derive(Debug, Clone, Serialize)]
pub struct Invite {
    pub id: i64,
    pub space: i64,
    pub space_name: String,
    pub role: Role,
    pub by: String,
    pub created_at: i64,
    pub expires_at: i64,
    pub used_by: Option<String>,
    pub revoked: bool,
    /// Into the whole organisation (all its spaces), or the one space.
    pub whole_organisation: bool,
}

impl Invite {
    pub fn open(&self) -> bool {
        !self.revoked && self.used_by.is_none() && self.expires_at > now()
    }
}

/// An induction: a member's right on a machine that needs one.
#[derive(Debug, Clone, Serialize)]
pub struct Grant {
    pub user_id: i64,
    pub display_name: String,
    pub level: Level,
    pub by: Option<String>,
    pub granted_at: i64,
    pub expires_at: Option<i64>,
    /// Free text, as an induction given (`action_grants.note`).
    pub note: Option<String>,
    /// Its device actions, the damaging ones given by name among them (#314).
    pub actions: actions::Actions,
}

/// Someone asking the staff for permission (or a training) on a machine.
#[derive(Debug, Clone, Serialize)]
pub struct AskedFor {
    pub id: i64,
    pub user_id: i64,
    pub who: String,
    pub machine_id: String,
    pub machine: String,
    pub training: bool,
    /// What they ask for: use or operate.
    pub level: Level,
    pub asked_at: i64,
}

/// A group of machines, and who has permission on all of them.
#[derive(Debug, Clone, Serialize)]
pub struct Group {
    pub id: i64,
    pub name: String,
    /// (id, name) of its machines.
    pub machines: Vec<(String, String)>,
    /// Its single locks (wiki Design: Devices and Rights): (door controller id, lock from 0, the
    /// lock's name).
    pub locks: Vec<(String, u32, String)>,
    pub grants: Vec<Grant>,
    /// Jobs put on its printers by someone below Host wait for approval (item 5).
    pub jobs_need_approval: bool,
    /// Hours per week per member on its machines (crate::quota, item 6); None: no limit.
    pub hours_per_week: Option<f64>,
}

/// An API token of a space (the secret itself is shown once, when made).
#[derive(Debug, Clone, Serialize)]
pub struct Token {
    pub id: i64,
    pub name: String,
    pub role: Role,
    pub by: String,
    pub created_at: i64,
    pub last_used: Option<i64>,
}

/// A line of the audit log.
#[derive(Debug, Clone, Serialize)]
pub struct AuditLine {
    pub at: i64,
    pub actor: String,
    pub action: String,
    pub target: String,
    pub detail: String,
}

/// Invite links last a week, unless used or revoked first.
pub const INVITE_SECONDS: i64 = 7 * 24 * 3600;
/// Prefix of API tokens, so one is recognised when pasted somewhere it should not be.
pub const TOKEN_PREFIX: &str = "mct_";

impl Legacy {
    /// Whether `access` may do `need` with a machine of its space; `None` when the machine is
    /// not in it. Managing it (settings, permissions, removing) is for owners and admins;
    /// using it (jobs, moving, heating) is by permission for everyone, whatever their role:
    /// being owner does not mean having had the laser course. `grants`: the person's
    /// `device_access` ([`Store::grants_of`], read before the lock).
    pub fn may(
        &self,
        access: &Access,
        machine: &str,
        need: Level,
        grants: &Grants,
    ) -> Option<bool> {
        self.holds(access, machine, actions::level_wanted(need), grants)
    }

    /// Whether `access` holds every one of the device actions `wanted` on a machine of its space; `None`
    /// when the machine is not in it.
    pub fn holds(
        &self,
        access: &Access,
        machine: &str,
        wanted: actions::Actions,
        grants: &Grants,
    ) -> Option<bool> {
        let held = Self::actions_of(access, machine, grants)?;
        Some(held & wanted == wanted)
    }

    /// What `access` may do with a machine of its space as a user of it: view, use, operate
    /// (managing is [`Legacy::may`]'s); `None` when the machine is not in it.
    pub fn machine_level(&self, access: &Access, machine: &str, grants: &Grants) -> Option<Level> {
        let held = Self::actions_of(access, machine, grants)?;
        let has = |level| held & actions::level_actions(level) == actions::level_actions(level);
        Some(if has(Level::Operate) {
            Level::Operate
        } else if has(Level::Use) {
            Level::Use
        } else {
            Level::View
        })
    }

    /// The device actions `access` holds on a machine of its space: the person's `device_access`
    /// row, no more than its role reaches (a token acts with a role, at most its maker's).
    fn actions_of(access: &Access, machine: &str, grants: &Grants) -> Option<actions::Actions> {
        grants.machine(machine)?;
        Some(grants.actions(machine) & actions::role_device_cap(access.role))
    }
}

/// For the tests that read every route: all of the hub's source files, in every folder.
#[cfg(test)]
pub(crate) fn route_sources() -> Vec<String> {
    fn read(dir: &std::path::Path, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                read(&path, out);
            } else if path.extension().is_some_and(|x| x == "rs") {
                out.push(std::fs::read_to_string(path).unwrap());
            }
        }
    }
    let mut out = Vec::new();
    read(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut out,
    );
    out.sort();
    assert!(out.len() > 20, "the hub's sources");
    out
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod materials_denied_tests {
    #[tokio::test]
    async fn a_refusal_is_connect_locals() {
        let r = super::materials_denied(&axum::http::Method::POST, "/api/v1/materials/spools");
        assert_eq!(r.status(), 403);
        let body = axum::body::to_bytes(r.into_body(), 4096).await.unwrap();
        let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["code"], "core.auth/ACCESS_DENIED");
        assert_eq!(v["params"]["action"], "operate_resource");
        assert_eq!(v["instance"], "/api/v1/materials/spools");
    }
}
