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
mod tests {
    use super::*;

    use axum::Router;
    use axum::body::Body;
    use axum::http::Request as HttpRequest;
    use http_body_util::BodyExt;

    use tower::ServiceExt;

    /// The per-role route snapshot (authz.md "Presets", risk R-5): each route's action or gate lets
    /// through the same callers (role × device level held) as its role/level rule before #313
    /// (`tests/rules-before-actions.txt`); the only differences are the decided ones listed here.
    #[test]
    fn actions_let_through_whom_the_roles_did() {
        use actions::*;
        const EXPECTED: &[&str] = &[
            // #314 (decisions/20261118-damaging-actions-by-grant.md): Start burn by its grant by name only.
            "/machines/{id}/start-burn owner operate",
            "/machines/{id}/start-burn owner manage",
            "/machines/{id}/start-burn admin operate",
            "/machines/{id}/start-burn admin manage",
            "/machines/{id}/start-burn member operate",
            // #313 (owner, journal:authz-313:0003): the queue needs `queue.manage`, a guest no more.
            "/machines/{id}/queue/order guest view",
            "/machines/{id}/queue/{item}/remove guest view",
        ];
        let held = [
            0,
            VIEW,
            USE,
            level_actions(Level::Operate),
            level_actions(Level::Operate) | DEVICE_MANAGE,
        ];
        let held_name = ["none", "view", "use", "operate", "manage"];
        let old = include_str!("../tests/rules-before-actions.txt");
        // Routes made after #313 have no "before": #315's host label, #318's statistics, #150's
        // settings backups, #213's cancelling of objects, #126's Spoolman API, #138's camera status.
        let rules: Vec<_> = RULES
            .iter()
            .filter(|(_, path, ..)| {
                ![
                    "/space/host-label",
                    "/instance/tracking",
                    // docs/notes/hub-extras.md, item 5
                    "/machines/{id}/queue/{item}/approve",
                    "/machines/{id}/queue/{item}/refuse",
                    "/permissions/groups/{group}/approval",
                    // item 6
                    "/permissions/groups/{group}/hours",
                    // item 7
                    "/trainings",
                    "/trainings/{session}/remove",
                    "/trainings/{session}/join",
                    "/trainings/{session}/leave",
                    "/trainings/{session}/passed/{user}",
                    // item 8
                    "/api/v1/materials/laser-sheets",
                    "/api/v1/materials/laser-sheets/{id}",
                    "/api/v1/materials/laser-sheets/{id}/settings",
                    "/api/v1/materials/laser-settings/{id}",
                    // #134
                    "/api/v1/materials/scales",
                    "/api/v1/materials/spools/{id}/weigh",
                    "/machines/{id}/settings-backup",
                    "/machines/{id}/settings-backups/{backup}",
                    "/machines/{id}/settings-backups/{backup}/remove",
                    "/machines/{id}/cancel-object",
                    "/machines/{id}/uncancel-object",
                    // #138
                    "/cameras/{id}/status",
                ]
                .contains(path)
                    && !path.starts_with("/spoolman/api/v1/")
            })
            .collect();
        assert_eq!(old.lines().count(), rules.len());
        let mut found = Vec::new();
        for (line, (method, path, new, _)) in old.lines().zip(rules) {
            let mut parts = line.trim_start_matches('(').splitn(4, ", ");
            let unq = |s: Option<&str>| s.unwrap().trim_matches('"').to_owned();
            assert_eq!(
                (unq(parts.next()), unq(parts.next())),
                (method.to_string(), path.to_string())
            );
            let was = parts.next().unwrap();
            let gate = match was {
                "Public" => Some(Gate::Public),
                "Signed" => Some(Gate::Session),
                "InstanceAdmin" => Some(Gate::InstanceAdmin),
                _ => None,
            };
            if let Some(gate) = gate {
                assert_eq!(*new, Need::Gate(gate), "{path}");
                continue;
            }
            let inner = &was[was.find('(').unwrap() + 1..was.len() - 1];
            // The host role (#315) came after these rules: no "before" to compare.
            for role in Role::ALL.into_iter().filter(|r| *r != Role::Host) {
                for (h, &held) in held.iter().enumerate() {
                    // What a person of this role can hold (`actions_of`): the rest is no case.
                    if held & role_device_cap(role) != held {
                        continue;
                    }
                    let before = if was.starts_with("Role(") {
                        role >= Role::parse(&inner.to_lowercase()).unwrap()
                    } else {
                        let wanted = level_wanted(Level::parse(&inner.to_lowercase()).unwrap());
                        held & wanted == wanted
                    };
                    let after = match *new {
                        Need::Gate(gate) => gate == Gate::SpaceMember,
                        Need::Role(r, _) => role >= r,
                        Need::Area(a) => {
                            role >= lowest_role(a)
                                && (!path.starts_with("/machines/{id}/") || held & DEVICE_VIEW != 0)
                        }
                        Need::Device(a) => held & a == a,
                        Need::Machine(l, _) => held & level_wanted(l) == level_wanted(l),
                    };
                    if before != after {
                        found.push(format!("{path} {} {}", role.as_str(), held_name[h]));
                    }
                }
            }
        }
        assert_eq!(found, EXPECTED);
    }

    /// Every route that changes something has a rule; none falls to "refused" by mistake
    /// (or worse, through). Read from the source, so a new route is checked too.
    #[test]
    fn every_change_has_a_rule() {
        // Every source file, read when the test runs: a new module cannot be forgotten.
        let sources = crate::access::route_sources();
        let mut missing = Vec::new();
        let mut checked = 0;
        for source in &sources {
            for piece in source.split(".route(").skip(1) {
                let piece = piece.trim_start();
                let path = match piece.strip_prefix('"').and_then(|r| r.split('"').next()) {
                    Some(p) if p.starts_with('/') => p,
                    _ if piece.starts_with("protocol::") => continue,
                    _ => continue,
                };
                // Up to the next route, or the end of the router (not into what follows it).
                let call = piece.split(".route(").next().unwrap_or("");
                let call = call.split(';').next().unwrap_or("");
                let call = call.split("\n}").next().unwrap_or("");
                let call = &call[..call.len().min(400)];
                for (word, method) in [
                    ("post(", Method::POST),
                    ("put(", Method::PUT),
                    ("patch(", Method::PATCH),
                    ("delete(", Method::DELETE),
                ] {
                    if call.contains(word) {
                        checked += 1;
                        if need(&method, path).is_none() {
                            missing.push(format!("{method} {path}"));
                        }
                    }
                }
            }
        }
        assert!(checked > 60, "{checked}");
        assert!(missing.is_empty(), "routes without a rule: {missing:?}");
    }

    struct World {
        store: Store,
        app: Router,
    }

    impl World {
        async fn new(pool: &sqlx::PgPool) -> Self {
            let store = Store::for_test(pool).await;
            let app = crate::app(store.clone());
            World { store, app }
        }

        /// A user in an organisation (or in one space only) with a role; their cookie.
        async fn person(
            &self,
            name: &str,
            org: Option<(i64, Role)>,
            space: Option<(i64, Role)>,
        ) -> (i64, String) {
            let store = &self.store;
            let user = store.create_user(name, name, "x", false).await.unwrap();
            if let Some((org, role)) = org {
                store
                    .set_org_membership(user, store.a_space_of(org).await, role.as_str())
                    .await
                    .unwrap();
            }
            if let Some((space, role)) = space {
                store
                    .set_membership(user, space, role.as_str())
                    .await
                    .unwrap();
            }
            let token = store.create_session(user, None, "", "").await.unwrap();
            (user, format!("{}={token}", crate::auth::COOKIE))
        }

        async fn send(&self, request: HttpRequest<Body>) -> (StatusCode, String) {
            let response = self.app.clone().oneshot(request).await.unwrap();
            let status = response.status();
            let body = response.into_body().collect().await.unwrap().to_bytes();
            (status, String::from_utf8_lossy(&body).into_owned())
        }

        async fn get(&self, cookie: &str, path: &str) -> (StatusCode, String) {
            self.send(
                HttpRequest::get(path)
                    .header("cookie", cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
        }

        async fn post(&self, cookie: &str, path: &str, form: &str) -> (StatusCode, String) {
            self.send(
                HttpRequest::post(path)
                    .header("cookie", cookie)
                    .header("content-type", "application/x-www-form-urlencoded")
                    .header("x-requested-with", "fetch")
                    .body(Body::from(form.to_owned()))
                    .unwrap(),
            )
            .await
        }
    }

    /// Permission per group: a new machine is closed; a group of 3D printers opens them all
    /// at once for a member, also one put in later; per machine still counts, the most wins.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn times_hold_back_open_and_start_but_not_admins(pool: sqlx::PgPool) {
        use crate::access::times::Right;
        let w = World::new(&pool).await;
        let (org, space) = {
            let owner = w
                .store
                .create_user("olga", "Olga", "x", false)
                .await
                .unwrap();
            w.store
                .create_organisation("Fablab", "Werkplaats", owner)
                .await
                .unwrap()
        };
        let (adam_id, adam) = w.person("adam", Some((org, Role::Admin)), None).await;
        let (mia_id, mia) = w.person("mia", Some((org, Role::Member)), None).await;
        let p1 = w
            .store
            .add_virtual(space, crate::profiles::find("prusa/mk3s").unwrap())
            .await
            .unwrap();
        let who = |user_id, role| Access {
            user_id,
            actor: String::new(),
            space,
            role,
            token_id: None,
            instance_admin: false,
            session_id: None,
        };
        let (as_mia, as_adam) = (who(mia_id, Role::Member), who(adam_id, Role::Admin));
        // Friday 2026-11-27 in Amsterdam (UTC+1): 10:00 and 13:00; Saturday 10:00.
        let fri_10: jiff::Timestamp = "2026-11-27T09:00:00Z".parse().unwrap();
        let fri_13: jiff::Timestamp = "2026-11-27T12:00:00Z".parse().unwrap();
        let sat_10: jiff::Timestamp = "2026-11-28T09:00:00Z".parse().unwrap();
        let not_at = async |a: &Access, at| {
            w.store
                .not_at(a, Right::Machine(&p1, Level::Use), at)
                .await
                .unwrap()
        };
        w.post(&adam, "/permissions/groups", "name=Printers&kind=fdm")
            .await;
        let group = w.store.groups(space).await.unwrap()[0].id;
        w.post(
            &adam,
            &format!("/permissions/groups/{group}/grants"),
            &format!("user={mia_id}&level=use"),
        )
        .await;
        assert_eq!(
            not_at(&as_mia, fri_13).await,
            None,
            "no times: at all times"
        );
        // The group gives it Mon–Fri 09:00–12:00 only.
        let times = format!("/permissions/groups/{group}/times");
        assert_eq!(
            w.post(&mia, &times, "day=0&from=09:00&to=12:00").await.0,
            StatusCode::FORBIDDEN,
            "members set no times"
        );
        let (status, body) = w
            .post(
                &adam,
                &times,
                "day=0&day=1&day=2&day=3&day=4&from=09:00&to=12:00",
            )
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
        assert_eq!(not_at(&as_mia, fri_10).await, None);
        let why = not_at(&as_mia, fri_13)
            .await
            .expect("outside the group's times");
        assert!(why.contains("Mon–Fri 09:00–12:00"), "{why}");
        assert_eq!(not_at(&as_adam, fri_13).await, None, "admins always");
        // A permission on the machine itself has no times.
        w.post(
            &adam,
            &format!("/machines/{p1}/grants"),
            &format!("user={mia_id}&level=use"),
        )
        .await;
        assert_eq!(not_at(&as_mia, fri_13).await, None);
        // Opening hours: Saturdays 10:00–16:00 only; then Friday is closed for everyone but staff.
        let (status, body) = w
            .post(&adam, "/space/hours", "day=5&from=10:00&to=16:00")
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
        assert!(
            not_at(&as_mia, fri_10)
                .await
                .unwrap()
                .contains("opening hours")
        );
        assert_eq!(not_at(&as_mia, sat_10).await, None);
        assert_eq!(not_at(&as_adam, fri_10).await, None);
        // A closed day closes the Saturday too.
        let (status, body) = w
            .post(
                &adam,
                "/space/closed",
                "name=Sinterklaas&first=2026-11-28&last=",
            )
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
        assert!(
            not_at(&as_mia, sat_10)
                .await
                .unwrap()
                .contains("Sinterklaas")
        );
        // Taken away again: open.
        let t = w.store.space_times(space).await.unwrap();
        w.post(
            &adam,
            &format!("/space/closed/{}/remove", t.closed[0].id),
            "",
        )
        .await;
        w.post(&adam, &format!("/space/hours/{}/remove", t.hours[0].id), "")
            .await;
        assert_eq!(not_at(&as_mia, fri_10).await, None);
        // The zone: a known one only.
        assert_eq!(
            w.post(&adam, "/space/time-zone", "zone=Mars/Olympus")
                .await
                .0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            w.post(&adam, "/space/time-zone", "zone=UTC").await.0,
            StatusCode::NO_CONTENT
        );
        // 09:00 UTC is now 09:00, still in the group's window; the page shows the card.
        let (_, page) = w.get(&adam, "/space/general").await;
        assert!(page.contains("Opening hours"), "{page}");
        // A removed group takes its times along.
        w.post(&adam, &format!("/permissions/groups/{group}/remove"), "")
            .await;
        assert!(w.store.group_windows(space).await.unwrap().is_empty());
    }

    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn groups_give_permission_on_many_machines(pool: sqlx::PgPool) {
        let w = World::new(&pool).await;
        let (org, space) = {
            let owner = w
                .store
                .create_user("olga", "Olga", "x", false)
                .await
                .unwrap();
            w.store
                .create_organisation("Fablab", "Werkplaats", owner)
                .await
                .unwrap()
        };
        let (_, adam) = w.person("adam", Some((org, Role::Admin)), None).await;
        let (mia_id, mia) = w.person("mia", Some((org, Role::Member)), None).await;
        let (p1, p2, laser) = {
            let mk3s = crate::profiles::find("prusa/mk3s").unwrap();
            (
                w.store.add_virtual(space, mk3s).await.unwrap(),
                w.store.add_virtual(space, mk3s).await.unwrap(),
                w.store
                    .add_virtual(space, crate::profiles::find("ortur/lm2-pro-s2").unwrap())
                    .await
                    .unwrap(),
            )
        };
        let as_mia = Access {
            user_id: mia_id,
            actor: "mia".into(),
            space,
            role: Role::Member,
            token_id: None,
            instance_admin: false,
            session_id: None,
        };
        let level = async |m: &str| {
            let grants = w.store.grants_of(&as_mia).await.unwrap();
            w.store
                .lock()
                .unwrap()
                .machine_level(&as_mia, m, &grants)
                .unwrap()
        };
        assert_eq!(
            level(&p1).await,
            Level::View,
            "a new machine needs permission"
        );
        // Members make no groups.
        assert_eq!(
            w.post(&mia, "/permissions/groups", "name=Mine&kind=fdm")
                .await
                .0,
            StatusCode::FORBIDDEN
        );
        let (status, body) = w
            .post(&adam, "/permissions/groups", "name=3D+printers&kind=fdm")
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
        let group = w.store.groups(space).await.unwrap()[0].clone();
        assert_eq!(group.machines.len(), 2, "both printers, not the laser");
        // With all machines: the printers and the laser.
        let all = {
            let s = &w.store;
            let id = s
                .create_group(space, "Everything", Some("all"))
                .await
                .unwrap();
            let n = s
                .groups(space)
                .await
                .unwrap()
                .into_iter()
                .find(|g| g.id == id)
                .unwrap()
                .machines
                .len();
            s.remove_group(space, id).await.unwrap();
            n
        };
        assert_eq!(all, 3);
        let grants = format!("/permissions/groups/{}/grants", group.id);
        assert_eq!(
            w.post(&adam, &grants, &format!("user={mia_id}&level=use"))
                .await
                .0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            (level(&p1).await, level(&p2).await, level(&laser).await),
            (Level::Use, Level::Use, Level::View)
        );
        // Per machine as well: the most counts.
        w.post(
            &adam,
            &format!("/machines/{p1}/grants"),
            &format!("user={mia_id}&level=operate"),
        )
        .await;
        assert_eq!(
            (level(&p1).await, level(&p2).await),
            (Level::Operate, Level::Use)
        );
        // A printer put in later is opened too; one taken out is closed again.
        let p3 = w
            .store
            .add_virtual(space, crate::profiles::find("prusa/mk3s").unwrap())
            .await
            .unwrap();
        assert_eq!(level(&p3).await, Level::View);
        w.post(
            &adam,
            &format!("/permissions/groups/{}/machines", group.id),
            &format!("machine={p3}"),
        )
        .await;
        assert_eq!(level(&p3).await, Level::Use);
        w.post(
            &adam,
            &format!("/permissions/groups/{}/machines/{p2}/remove", group.id),
            "",
        )
        .await;
        assert_eq!(level(&p2).await, Level::View);
        // Ended: only what the machine itself gives is left.
        w.post(
            &adam,
            &grants,
            &format!("user={mia_id}&level=use&until=2020-01-01"),
        )
        .await;
        assert_eq!(
            (level(&p1).await, level(&p3).await),
            (Level::Operate, Level::View)
        );
        // Removing the group takes its permissions; those per machine stay.
        w.post(&adam, &grants, &format!("user={mia_id}&level=use"))
            .await;
        assert_eq!(
            w.post(
                &adam,
                &format!("/permissions/groups/{}/remove", group.id),
                ""
            )
            .await
            .0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            (level(&p1).await, level(&p3).await),
            (Level::Operate, Level::View)
        );
        // From the Members list: on a group, or on a machine; only to members.
        let g2 = w
            .store
            .create_group(space, "Printers", Some("fdm"))
            .await
            .unwrap();
        let give = format!("/permissions/people/{mia_id}/permission");
        assert_eq!(
            w.post(&adam, &give, &format!("on=g:{g2}&level=use"))
                .await
                .0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(level(&p3).await, Level::Use);
        assert_eq!(
            w.post(&adam, &give, &format!("on=m:{laser}&level=operate"))
                .await
                .0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(level(&laser).await, Level::Operate);
        assert_eq!(
            w.post(&mia, &give, &format!("on=m:{laser}&level=operate"))
                .await
                .0,
            StatusCode::FORBIDDEN,
            "members give no permission"
        );
        let adam_id = w.store.user_id("adam").await.unwrap().unwrap();
        // Being an admin does not mean having had the course: Adam manages the laser (its
        // name, its permissions) but may not use it until he gives himself permission.
        let as_adam = Access {
            user_id: adam_id,
            actor: "adam".into(),
            space,
            role: Role::Admin,
            token_id: None,
            instance_admin: false,
            session_id: None,
        };
        let adam_may = async |need: Level| {
            let grants = w.store.grants_for(&as_adam, need).await.unwrap();
            w.store
                .lock()
                .unwrap()
                .may(&as_adam, &laser, need, &grants)
                .unwrap()
        };
        assert!(adam_may(Level::Manage).await && !adam_may(Level::Use).await);
        assert_eq!(
            w.post(&adam, &format!("/machines/{laser}/name"), "name=Laser")
                .await
                .0,
            StatusCode::NO_CONTENT,
            "managing: yes"
        );
        assert_eq!(
            w.post(&adam, &format!("/machines/{laser}/command"), "action=home")
                .await
                .0,
            StatusCode::FORBIDDEN,
            "using: not without permission"
        );
        // He sets his own permissions in Space, like anyone's.
        assert_eq!(
            w.post(
                &adam,
                &format!("/permissions/people/{adam_id}/permission"),
                &format!("on=m:{laser}&level=operate")
            )
            .await
            .0,
            StatusCode::NO_CONTENT,
            "in Space, his own too"
        );
        assert!(adam_may(Level::Operate).await);
        // Open to every member, and closed again: the two choices.
        w.post(&adam, &format!("/machines/{p2}/access"), "induction=0")
            .await;
        assert_eq!(
            level(&p2).await,
            Level::Operate,
            "open: every member operates it"
        );
        w.post(&adam, &format!("/machines/{p2}/access"), "induction=1")
            .await;
        assert_eq!(
            level(&p2).await,
            Level::Use,
            "closed again: through the group Printers"
        );
        // On Space → Permissions: an admin sees everyone's permissions, with a Permissions…
        // window per person; a member sees only their own (My permissions), without it.
        let (status, page) = w.get(&adam, "/space/permissions").await;
        assert_eq!(status, StatusCode::OK);
        assert!(
            page.contains(&format!(
                r#"data-mx-user="{mia_id}" data-mx-group="{g2}" checked>"#
            )),
            "Mia's tick in the matrix"
        );
        assert!(
            page.contains(&format!(r#"data-open-perm="{adam_id}""#)),
            "his own row too: set in Space"
        );
        assert!(
            page.contains(&format!(r#"data-open-perm="{mia_id}""#)),
            "her window"
        );
        assert!(
            page.contains(r#"<a href="/space/permissions" aria-current="page">Permissions</a>"#)
        );
        let (status, page) = w.get(&mia, "/space").await;
        assert_eq!(status, StatusCode::OK);
        assert!(
            page.contains(&format!(
                r#"data-mx-user="{mia_id}" data-mx-group="{g2}" checked disabled>"#
            )),
            "her own row, not to change"
        );
        // A tick in the matrix: off takes it away, on gives "operate" (everything); the
        // level under it switches to "use" (jobs only). Not for a member.
        let tick = format!("/permissions/groups/{g2}/people/{mia_id}");
        assert_eq!(w.post(&mia, &tick, "on=0").await.0, StatusCode::FORBIDDEN);
        assert_eq!(w.post(&adam, &tick, "on=0").await.0, StatusCode::OK);
        assert_eq!(level(&p3).await, Level::View);
        let (status, now) = w.post(&adam, &tick, "on=1").await;
        assert_eq!((status, now.as_str()), (StatusCode::OK, "operate"));
        assert_eq!(level(&p3).await, Level::Operate);
        let (status, now) = w.post(&adam, &tick, "on=1&level=use").await;
        assert_eq!((status, now.as_str()), (StatusCode::OK, "use"));
        assert_eq!(level(&p3).await, Level::Use);
        assert!(
            !page.contains(r#"data-open-perm=""#),
            "a member changes nothing"
        );
        // The window saves all at once: ticked is given (its level, its end), unticked taken.
        let save = format!("/permissions/people/{mia_id}");
        let form = format!(
            "on=g:{g2}&level:g:{g2}=operate&until:g:{g2}=&on=m:{p1}&level:m:{p1}=use&until:m:{p1}=2099-01-01"
        );
        let (status, body) = w.post(&adam, &save, &form).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
        assert_eq!(
            (level(&p3).await, level(&laser).await),
            (Level::Operate, Level::View),
            "the laser's own permission: unticked, gone"
        );
        assert_eq!(
            level(&p1).await,
            Level::Operate,
            "the most of group and machine"
        );
        assert_eq!(w.post(&mia, &save, "").await.0, StatusCode::FORBIDDEN);
        assert_eq!(w.post(&adam, &save, "").await.0, StatusCode::NO_CONTENT);
        assert_eq!(
            (level(&p1).await, level(&p3).await),
            (Level::View, Level::View),
            "nothing ticked: nothing left"
        );
        // Needs training: Mia asks the staff (once, however often she clicks); the staff
        // give it, and she may use it.
        let p4 = w
            .store
            .add_virtual(space, crate::profiles::find("prusa/mk3s").unwrap())
            .await
            .unwrap();
        assert_eq!(
            w.post(&adam, &format!("/machines/{p4}/access"), "induction=2")
                .await
                .0,
            StatusCode::NO_CONTENT
        );
        assert!(w.store.machine(space, &p4).await.unwrap().unwrap().training);
        assert_eq!(level(&p4).await, Level::View);
        let ask = format!("/machines/{p4}/ask");
        assert_eq!(w.post(&mia, &ask, "").await.0, StatusCode::NO_CONTENT);
        assert_eq!(w.post(&mia, &ask, "").await.0, StatusCode::NO_CONTENT);
        let asked = w.store.requests(space).await.unwrap();
        assert_eq!(asked.len(), 1, "asked once");
        assert!(asked[0].training);
        let (_, page) = w.get(&adam, "/space/permissions").await;
        assert!(page.contains("asks for a training"), "the staff see it");
        let give = format!("/permissions/requests/{}/give", asked[0].id);
        assert_eq!(
            w.post(&mia, &give, "").await.0,
            StatusCode::FORBIDDEN,
            "not hers to give"
        );
        assert_eq!(w.post(&adam, &give, "").await.0, StatusCode::NO_CONTENT);
        assert_eq!(level(&p4).await, Level::Use);
        assert_eq!(
            w.post(&adam, &give, "").await.0,
            StatusCode::NOT_FOUND,
            "answered"
        );
        assert_eq!(
            w.post(&mia, &ask, "").await.0,
            StatusCode::CONFLICT,
            "she may use it now"
        );
        // Using is not operating: Controls asks for 'operate' (once); Give gives that.
        let page = w.get(&mia, &format!("/machines/{p4}")).await.1;
        assert!(
            page.contains(r#"<input type="hidden" name="level" value="operate"><button>Ask for permission</button>"#),
            "Controls offers to ask"
        );
        assert_eq!(
            w.post(&mia, &ask, "level=run").await.0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            w.post(&mia, &ask, "level=operate").await.0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            w.post(&mia, &ask, "level=operate").await.0,
            StatusCode::NO_CONTENT
        );
        let asked = w.store.requests(space).await.unwrap();
        assert_eq!(asked.len(), 1, "asked once");
        assert_eq!(asked[0].level, Level::Operate);
        let page = w.get(&mia, &format!("/machines/{p4}")).await.1;
        assert!(
            !page.contains(r#"value="operate"><button>"#),
            "asked: no button"
        );
        let (_, page) = w.get(&adam, "/space/permissions").await;
        assert!(page.contains("asks to operate"), "the staff see it");
        let give = format!("/permissions/requests/{}/give", asked[0].id);
        assert_eq!(w.post(&adam, &give, "").await.0, StatusCode::NO_CONTENT);
        assert_eq!(level(&p4).await, Level::Operate);
        assert_eq!(
            w.post(&mia, &ask, "level=operate").await.0,
            StatusCode::CONFLICT,
            "she may operate it now"
        );
        // Someone else's space's group: not found.
        let other = {
            let owner = w.store.create_user("zed", "Zed", "x", false).await.unwrap();
            let (_, b) = w
                .store
                .create_organisation("Zuid", "Hal", owner)
                .await
                .unwrap();
            w.store.create_group(b, "Theirs", None).await.unwrap()
        };
        assert_eq!(
            w.post(
                &adam,
                &format!("/permissions/groups/{other}/grants"),
                &format!("user={mia_id}&level=use")
            )
            .await
            .0,
            StatusCode::NOT_FOUND
        );
    }

    /// A queue: everyone looks; members move and take out their own prints only, and only
    /// among themselves (the others keep their place); staff change anything.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_queue_is_changed_by_whom_it_is_of(pool: sqlx::PgPool) {
        let w = World::new(&pool).await;
        let (org, space) = {
            let owner = w
                .store
                .create_user("olga", "Olga", "x", false)
                .await
                .unwrap();
            w.store
                .create_organisation("Fablab", "Werkplaats", owner)
                .await
                .unwrap()
        };
        let (_, adam) = w.person("adam", Some((org, Role::Admin)), None).await;
        let (mia_id, mia) = w.person("mia", Some((org, Role::Member)), None).await;
        let (zoe_id, _) = w.person("zoe", Some((org, Role::Member)), None).await;
        let (m, a, b, c) = {
            let m = w
                .store
                .add_virtual(space, crate::profiles::find("prusa/mk3s").unwrap())
                .await
                .unwrap();
            w.store
                .add_file(space, "f1", "a.gcode", 10, &Default::default())
                .await
                .unwrap();
            let file = w.store.file(space, "f1").await.unwrap().unwrap();
            for by in [(mia_id, "mia"), (zoe_id, "zoe"), (mia_id, "mia")] {
                w.store.queue_add(space, &m, &file, Some(by)).await.unwrap();
            }
            let q: Vec<i64> = w
                .store
                .queue_of(space, &m)
                .await
                .unwrap()
                .iter()
                .map(|q| q.id)
                .collect();
            (m, q[0], q[1], q[2])
        };
        let order = format!("/machines/{m}/queue/order");
        let ids = |v: [i64; 3]| format!("ids={},{},{}", v[0], v[1], v[2]);
        let now = async || -> Vec<i64> {
            w.store
                .queue_of(space, &m)
                .await
                .unwrap()
                .iter()
                .map(|q| q.id)
                .collect()
        };
        // Mia swaps her own two: Zoe's stays second.
        assert_eq!(
            w.post(&mia, &order, &ids([c, b, a])).await.0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(now().await, [c, b, a]);
        // Moving Zoe's, or getting ahead of it: no.
        assert_eq!(
            w.post(&mia, &order, &ids([b, c, a])).await.0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            w.post(&mia, &order, &ids([c, a, b])).await.0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(now().await, [c, b, a], "unchanged");
        // Taking out: her own, not Zoe's.
        assert_eq!(
            w.post(&mia, &format!("/machines/{m}/queue/{b}/remove"), "")
                .await
                .0,
            StatusCode::FORBIDDEN
        );
        // Staff: anything.
        assert_eq!(
            w.post(&adam, &order, &ids([b, a, c])).await.0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(now().await, [b, a, c]);
        assert_eq!(
            w.post(&adam, &format!("/machines/{m}/queue/{b}/remove"), "")
                .await
                .0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            w.post(&mia, &format!("/machines/{m}/queue/{a}/remove"), "")
                .await
                .0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(now().await, [c]);
    }

    /// A machine moves to another space, by an instance admin only (design
    /// decisions/20261119-device-move.md): not by an admin of the organisation, not while it has
    /// work (`409 device/JOB_OPEN`). Permissions on it stay behind.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_machine_moves_to_another_space(pool: sqlx::PgPool) {
        let w = World::new(&pool).await;
        let (_, a1, a2) = {
            let owner = w
                .store
                .create_user("olga", "Olga", "x", false)
                .await
                .unwrap();
            let (org, a1) = w
                .store
                .create_organisation("Fablab", "Werkplaats", owner)
                .await
                .unwrap();
            let a2 = w.store.create_space(a1, "Lab").await.unwrap();
            (org, a1, a2)
        };
        // All signed in to the first space.
        let in_first = async |name: &str, role: Role, instance_admin: bool| {
            let user = w
                .store
                .create_user(name, name, "x", instance_admin)
                .await
                .unwrap();
            w.store
                .set_org_membership(user, a1, role.as_str())
                .await
                .unwrap();
            let token = w
                .store
                .create_session(user, Some(a1), "", "")
                .await
                .unwrap();
            (user, format!("{}={token}", crate::auth::COOKIE))
        };
        let (_, adam) = in_first("adam", Role::Admin, false).await;
        let (mia_id, mia) = in_first("mia", Role::Member, false).await;
        // Who runs the server, an admin here too.
        let (_, ian) = in_first("ian", Role::Admin, true).await;
        let m = {
            let m = w
                .store
                .add_virtual(a1, crate::profiles::find("prusa/mk3s").unwrap())
                .await
                .unwrap();
            w.store.set_takes_work(a1, &m, true).await.unwrap();
            m
        };
        w.post(&adam, &format!("/machines/{m}/access"), "induction=1")
            .await;
        w.post(
            &adam,
            &format!("/machines/{m}/grants"),
            &format!("user={mia_id}&level=use"),
        )
        .await;
        assert_eq!(
            w.store.grants(a1, &m).await.unwrap().len(),
            1,
            "mia's permission before the move"
        );
        let uid_a2 = w.store.space_uid(a2).await.unwrap();
        let to = |uid: &str| format!("space={uid}");
        let path = format!("/machines/{m}/move");
        assert_eq!(
            w.post(&mia, &path, &to(&uid_a2)).await.0,
            StatusCode::FORBIDDEN,
            "a member does not manage it"
        );
        assert_eq!(
            w.post(&adam, &path, &to(&uid_a2)).await.0,
            StatusCode::FORBIDDEN,
            "an admin of the organisation does not move machines between spaces"
        );
        assert_eq!(
            w.post(&ian, &path, "space=nowhere").await.0,
            StatusCode::NOT_FOUND,
            "no such space"
        );
        // Work under way: not now.
        sqlx::query(
            "INSERT INTO jobs (space_id, machine_id, file_id, file_name, state, created_at) VALUES ($1, $2, 'f', 'a.gcode', 'printing', at_unix(0))",
        )
        .bind(a1)
        .bind(&m)
        .execute(w.store.pg().admin_in_tests())
        .await
        .unwrap();
        let (status, why) = w.post(&ian, &path, &to(&uid_a2)).await;
        assert_eq!(status, StatusCode::CONFLICT, "{why}");
        assert_eq!(why, r#"{"code":"device/JOB_OPEN"}"#);
        sqlx::query("UPDATE jobs SET state = 'stopped', taken_at = at_unix(1)")
            .execute(w.store.pg().admin_in_tests())
            .await
            .unwrap();
        let (status, body) = w.post(&ian, &path, &to(&uid_a2)).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
        {
            assert!(
                w.store.machine(a1, &m).await.unwrap().is_none(),
                "gone from the first space"
            );
            let moved = w.store.machine(a2, &m).await.unwrap();
            assert!(moved.is_some(), "in the second");
            assert!(
                !moved.unwrap().takes_work,
                "no work from the new space's queue until someone says"
            );
        }
        let grants: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM action_grants WHERE machine_id = $1")
                .bind(&m)
                .fetch_one(w.store.pg().admin_in_tests())
                .await
                .unwrap();
        assert_eq!(grants, 0, "permissions stay behind");
        for (space, action) in [(a1, "moved to another space"), (a2, "moved here")] {
            let n = w
                .store
                .audit_log(space, 500)
                .await
                .unwrap()
                .iter()
                .filter(|l| l.action == action)
                .count();
            assert_eq!(n, 1, "{action} in the audit log of space {space}");
        }
    }

    /// Two makerspaces on one server: neither sees, nor touches, the other's machines,
    /// files or spools; a member of an organisation is in all its spaces.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn organisations_never_see_each_other(pool: sqlx::PgPool) {
        let w = World::new(&pool).await;
        let (a_org, a1, a2, b_org, b1) = {
            let owner = w
                .store
                .create_user("root", "Root", "x", true)
                .await
                .unwrap();
            let (a_org, a1) = w
                .store
                .create_organisation("Fablab Noord", "Werkplaats", owner)
                .await
                .unwrap();
            let a2 = w.store.create_space(a1, "Lab").await.unwrap();
            let (b_org, b1) = w
                .store
                .create_organisation("Makers Zuid", "Hal", owner)
                .await
                .unwrap();
            (a_org, a1, a2, b_org, b1)
        };
        let profile = crate::profiles::find("prusa/mk3s").unwrap();
        let (a_machine, b_machine) = (
            w.store.add_virtual(a1, profile).await.unwrap(),
            w.store.add_virtual(b1, profile).await.unwrap(),
        );
        let (_, ann) = w.person("ann", Some((a_org, Role::Member)), None).await;
        let (_, bob) = w.person("bob", Some((b_org, Role::Admin)), None).await;
        // Ann starts in the first of her spaces by name (the Lab): to the workshop.
        assert_eq!(
            w.post(&ann, "/spaces/switch", &format!("space={a1}"))
                .await
                .0,
            StatusCode::NO_CONTENT
        );
        // Each sees their own machine only.
        let (_, list) = w.get(&ann, "/api/machines").await;
        assert!(
            list.contains(&a_machine) && !list.contains(&b_machine),
            "{list}"
        );
        let (_, list) = w.get(&bob, "/api/machines").await;
        assert!(
            list.contains(&b_machine) && !list.contains(&a_machine),
            "{list}"
        );
        // Another organisation's machine is not there at all, even for an admin.
        let (status, _) = w
            .post(&bob, &format!("/machines/{a_machine}/command"), "gcode=G28")
            .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _) = w
            .post(&bob, &format!("/machines/{a_machine}/name"), "name=mine")
            .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        // A's projects are not B's: a project Ann makes is in her list, not in Bob's.
        let (status, body) = w
            .send(
                HttpRequest::post("/api/projects")
                    .header("cookie", &ann)
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"name": "Prusament"}"#))
                    .unwrap(),
            )
            .await;
        assert!(status.is_success(), "{status} {body}");
        assert!(w.get(&ann, "/api/projects").await.1.contains("Prusament"));
        assert!(!w.get(&bob, "/api/projects").await.1.contains("Prusament"));
        // Ann is in both of her organisation's spaces, and can go to either; not to B's.
        let spaces: Vec<i64> = w
            .store
            .spaces_of(2)
            .await
            .unwrap()
            .iter()
            .map(|s| s.id)
            .collect();
        assert_eq!(spaces.len(), 2);
        assert!(spaces.contains(&a1) && spaces.contains(&a2));
        let (status, _) = w.post(&ann, "/spaces/switch", &format!("space={a2}")).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let (_, list) = w.get(&ann, "/api/machines").await;
        assert_eq!(list, "[]", "the lab has no machines");
        let (status, _) = w.post(&ann, "/spaces/switch", &format!("space={b1}")).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    /// Roles: a guest looks only; a member uploads and runs open machines; only admins add
    /// machines and members; nobody gives a role above their own; an organisation keeps an
    /// owner.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn roles_say_who_may(pool: sqlx::PgPool) {
        let w = World::new(&pool).await;
        let (org, space) = {
            let owner = w
                .store
                .create_user("olga", "Olga", "x", false)
                .await
                .unwrap();
            w.store
                .create_organisation("Fablab", "Werkplaats", owner)
                .await
                .unwrap()
        };
        let olga = {
            format!(
                "{}={}",
                crate::auth::COOKIE,
                w.store.create_session(1, None, "", "").await.unwrap()
            )
        };
        let (_, gus) = w.person("gus", Some((org, Role::Guest)), None).await;
        let (_, mia) = w.person("mia", Some((org, Role::Member)), None).await;
        let (adam_id, adam) = w.person("adam", Some((org, Role::Admin)), None).await;
        let machine = {
            let m = w
                .store
                .add_virtual(space, crate::profiles::find("prusa/mk3s").unwrap())
                .await
                .unwrap();
            // Open to every member: this test is about roles, not permissions.
            w.store
                .set_induction_required(space, &m, false)
                .await
                .unwrap();
            m
        };
        let upload = |cookie: &str| {
            HttpRequest::post("/api/files?name=cube.gcode")
                .header("cookie", cookie)
                .body(Body::from("G28\n"))
                .unwrap()
        };
        assert_eq!(w.send(upload(&gus)).await.0, StatusCode::FORBIDDEN);
        assert_eq!(w.send(upload(&mia)).await.0, StatusCode::CREATED);
        assert_eq!(
            w.get(&gus, "/api/machines").await.0,
            StatusCode::OK,
            "a guest looks"
        );
        assert_eq!(
            w.post(&gus, &format!("/machines/{machine}/command"), "gcode=G28")
                .await
                .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            w.post(&mia, &format!("/machines/{machine}/command"), "action=home")
                .await
                .0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            w.post(&mia, &format!("/machines/{machine}/name"), "name=x")
                .await
                .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            w.post(&mia, "/space/invites", "role=member").await.0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            w.post(&adam, &format!("/machines/{machine}/name"), "name=Gonzo")
                .await
                .0,
            StatusCode::NO_CONTENT
        );
        // An admin does not make owners, nor touch one.
        assert_eq!(
            w.post(
                &adam,
                "/space/members/3/role",
                "scope=organisation&role=owner"
            )
            .await
            .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            w.post(
                &adam,
                "/space/members/1/role",
                "scope=organisation&role=member"
            )
            .await
            .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            w.post(
                &adam,
                "/space/members/3/role",
                "scope=organisation&role=admin"
            )
            .await
            .0,
            StatusCode::NO_CONTENT
        );
        // The last owner stays one.
        assert_eq!(
            w.post(
                &olga,
                "/space/members/1/role",
                "scope=organisation&role=admin"
            )
            .await
            .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            w.post(
                &olga,
                &format!("/space/members/{adam_id}/role"),
                "scope=organisation&role=owner"
            )
            .await
            .0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            w.post(
                &olga,
                "/space/members/1/role",
                "scope=organisation&role=admin"
            )
            .await
            .0,
            StatusCode::NO_CONTENT,
            "now there is another"
        );
    }

    /// A machine that needs an induction: a member without one may not use it; with "use"
    /// runs jobs but sends no G-code; with "operate" does both; an ended one counts no more.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn inductions_open_a_machine(pool: sqlx::PgPool) {
        let w = World::new(&pool).await;
        let (org, space) = {
            let owner = w
                .store
                .create_user("olga", "Olga", "x", false)
                .await
                .unwrap();
            w.store
                .create_organisation("Fablab", "Werkplaats", owner)
                .await
                .unwrap()
        };
        let (_, adam) = w.person("adam", Some((org, Role::Admin)), None).await;
        let (mia_id, mia) = w.person("mia", Some((org, Role::Member)), None).await;
        let laser = w
            .store
            .add_virtual(space, crate::profiles::find("ortur/lm2-pro-s2").unwrap())
            .await
            .unwrap();
        assert_eq!(
            w.post(&adam, &format!("/machines/{laser}/access"), "induction=1")
                .await
                .0,
            StatusCode::NO_CONTENT
        );
        let command = format!("/machines/{laser}/command");
        let media = format!("/machines/{laser}/job");
        assert_eq!(
            w.post(&mia, &command, "action=home").await.0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            w.post(&mia, &media, "action=pause").await.0,
            StatusCode::FORBIDDEN
        );
        let grants = format!("/machines/{laser}/grants");
        assert_eq!(
            w.post(&adam, &grants, &format!("user={mia_id}&level=use"))
                .await
                .0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            w.post(&mia, &command, "action=home").await.0,
            StatusCode::FORBIDDEN,
            "use is not operate"
        );
        assert_ne!(
            w.post(&mia, &media, "action=pause").await.0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            w.post(&adam, &grants, &format!("user={mia_id}&level=operate"))
                .await
                .0,
            StatusCode::NO_CONTENT
        );
        // A laser in a space that asks for PPE: first the glasses (crate::safety). Switching
        // off never waits for them. (A space that does not ask: no glasses needed.)
        assert_eq!(
            w.post(&mia, &command, "action=home").await.0,
            StatusCode::NO_CONTENT,
            "not asked: on"
        );
        assert_eq!(
            w.post(&mia, "/space/safety", "on=1").await.0,
            StatusCode::FORBIDDEN,
            "an admin switches it"
        );
        assert_eq!(
            w.post(&adam, "/space/safety", "on=1").await.0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            w.post(&mia, &command, "action=home").await.0,
            StatusCode::PRECONDITION_REQUIRED
        );
        assert_ne!(
            w.post(&mia, &command, "action=laser-off").await.0,
            StatusCode::NO_CONTENT,
            "Laser off is gone"
        );
        let ppe = format!("/machines/{laser}/ppe");
        assert_eq!(
            w.post(&mia, &ppe, "").await.0,
            StatusCode::BAD_REQUEST,
            "nothing ticked"
        );
        assert_eq!(
            w.post(&mia, &ppe, "have=Laser+safety+glasses").await.0,
            StatusCode::OK
        );
        assert_eq!(
            w.post(&mia, &command, "action=home").await.0,
            StatusCode::NO_CONTENT
        );
        // Its manager says it needs safety glasses and hearing protection: asked again, and
        // both are needed.
        assert_eq!(
            w.post(
                &adam,
                &format!("/machines/{laser}/safety"),
                "item=Safety+glasses&other=Hearing+protection"
            )
            .await
            .0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            w.post(&mia, &command, "action=home").await.0,
            StatusCode::PRECONDITION_REQUIRED
        );
        assert_eq!(
            w.post(&mia, &ppe, "have=Safety+glasses").await.0,
            StatusCode::BAD_REQUEST,
            "not without hearing protection"
        );
        assert_eq!(
            w.post(&mia, &ppe, "have=Safety+glasses&have=Hearing+protection")
                .await
                .0,
            StatusCode::OK
        );
        assert_eq!(
            w.post(&mia, &command, "action=home").await.0,
            StatusCode::NO_CONTENT
        );
        // Until a day long gone: ended.
        assert_eq!(
            w.post(
                &adam,
                &grants,
                &format!("user={mia_id}&level=operate&until=2020-01-01")
            )
            .await
            .0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            w.post(&mia, &command, "action=home").await.0,
            StatusCode::FORBIDDEN
        );
        // Members may not give inductions.
        assert_eq!(
            w.post(&mia, &grants, &format!("user={mia_id}&level=operate"))
                .await
                .0,
            StatusCode::FORBIDDEN
        );
    }

    /// #314: an owner and a member who operate a printer and a laser (both open to members), and how
    /// the owner gives `bit` by name to the member in the Permissions window.
    async fn damaging(pool: &sqlx::PgPool) -> (World, String, (i64, String), String, String) {
        let w = World::new(pool).await;
        let olga = w
            .store
            .create_user("olga", "Olga", "x", false)
            .await
            .unwrap();
        let (org, space) = w
            .store
            .create_organisation("Fablab", "Werkplaats", olga)
            .await
            .unwrap();
        let olga = format!(
            "{}={}",
            crate::auth::COOKIE,
            w.store.create_session(olga, None, "", "").await.unwrap()
        );
        let mia = w.person("mia", Some((org, Role::Member)), None).await;
        let mut ids = Vec::new();
        for profile in ["prusa/mk3s", "ortur/lm2-pro-s2"] {
            let m = w
                .store
                .add_virtual(space, crate::profiles::find(profile).unwrap())
                .await
                .unwrap();
            w.store
                .set_induction_required(space, &m, false)
                .await
                .unwrap();
            ids.push(m);
        }
        let laser = ids.pop().unwrap();
        (w, olga, mia, ids.pop().unwrap(), laser)
    }

    async fn give_by_name(w: &World, olga: &str, mia: i64, bit: actions::Actions, machine: &str) {
        let (status, body) = w
            .post(
                olga,
                &format!("/permissions/people/{mia}"),
                &format!("named={bit}:{machine}"),
            )
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    }

    /// `device.gcode`: typed G-code needs its grant by name; operating (the owner too) is not enough.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn device_gcode_needs_a_grant(pool: sqlx::PgPool) {
        let (w, olga, (mia_id, mia), printer, _) = damaging(&pool).await;
        let command = format!("/machines/{printer}/command");
        for who in [&olga, &mia] {
            assert_eq!(
                w.post(who, &command, "action=home").await.0,
                StatusCode::NO_CONTENT
            );
            let (status, why) = w.post(who, &command, "gcode=M115").await;
            assert_eq!(
                (status, why.as_str()),
                (StatusCode::FORBIDDEN, action_refusal(actions::DEVICE_GCODE))
            );
        }
        give_by_name(&w, &olga, mia_id, actions::DEVICE_GCODE, &printer).await;
        assert_eq!(
            w.post(&mia, &command, "gcode=M115").await.0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            w.post(&olga, &command, "gcode=M115").await.0,
            StatusCode::FORBIDDEN
        );
    }

    /// `mc.laser.start`: Start burn needs its grant by name; operating (the owner too) is not enough.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn mc_laser_start_needs_a_grant(pool: sqlx::PgPool) {
        let (w, olga, (mia_id, mia), _, laser) = damaging(&pool).await;
        let burn = format!("/machines/{laser}/start-burn");
        for who in [&olga, &mia] {
            let (status, why) = w.post(who, &burn, "confirm=true").await;
            assert_eq!(
                (status, why.as_str()),
                (
                    StatusCode::FORBIDDEN,
                    action_refusal(actions::MC_LASER_START)
                )
            );
        }
        give_by_name(&w, &olga, mia_id, actions::MC_LASER_START, &laser).await;
        // Past the grant, the handler's own checks: nothing is loaded.
        let (status, why) = w.post(&mia, &burn, "confirm=true").await;
        assert_eq!(
            (status, why.as_str()),
            (StatusCode::CONFLICT, "no job is loaded on this laser")
        );
    }

    /// `device.firmware`: no preset and no role holds it; no switch gives it yet.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn device_firmware_needs_a_grant(pool: sqlx::PgPool) {
        let (w, _, (mia_id, _), printer, _) = damaging(&pool).await;
        let space: i64 = sqlx::query_scalar("SELECT space_id FROM machines WHERE id = $1")
            .bind(&printer)
            .fetch_one(w.store.pg().admin_in_tests())
            .await
            .unwrap();
        let holds = |user_id, role| {
            let access = Access {
                user_id,
                actor: String::new(),
                space,
                role,
                token_id: None,
                session_id: None,
                instance_admin: false,
            };
            let store = w.store.clone();
            let printer = printer.clone();
            async move {
                let grants = store.grants_of(&access).await.unwrap();
                store
                    .lock()
                    .unwrap()
                    .holds(&access, &printer, actions::DEVICE_FIRMWARE, &grants)
            }
        };
        let olga_id = w.store.user_id("olga").await.unwrap().unwrap();
        assert_eq!(holds(olga_id, Role::Owner).await, Some(false));
        assert_eq!(holds(mia_id, Role::Member).await, Some(false));
    }

    /// #315: a host (a space role, named per space) between member and admin; Olga the owner, Mia a
    /// member, Hank the host; a printer that needs permission.
    async fn hosted(
        pool: &sqlx::PgPool,
    ) -> (World, String, (i64, String), (i64, String), (String, i64)) {
        let (w, olga, mia, printer, _) = damaging(pool).await;
        let space: i64 = sqlx::query_scalar("SELECT space_id FROM machines WHERE id = $1")
            .bind(&printer)
            .fetch_one(w.store.pg().admin_in_tests())
            .await
            .unwrap();
        w.store
            .set_induction_required(space, &printer, true)
            .await
            .unwrap();
        let hank = w.person("hank", None, Some((space, Role::Host))).await;
        (w, olga, mia, hank, (printer, space))
    }

    /// A host's grant: a level on a machine to someone else, with a note (an induction recorded).
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_host_records_an_induction(pool: sqlx::PgPool) {
        let (w, _, (mia_id, _), (_, hank), (printer, space)) = hosted(&pool).await;
        let form = format!("on=m:{printer}&level:m:{printer}=use&note:m:{printer}=course+given");
        let (status, body) = w
            .post(&hank, &format!("/permissions/people/{mia_id}"), &form)
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
        let g = w.store.grants(space, &printer).await.unwrap();
        assert_eq!(
            (g[0].user_id, g[0].level, g[0].note.as_deref()),
            (mia_id, Level::Use, Some("course given"))
        );
        // The Permissions tab shows the host the window and the requests; the label names the role.
        w.store.set_host_label(space, "Medewerker").await.unwrap();
        let (status, page) = w.get(&hank, "/space/permissions").await;
        assert_eq!(status, StatusCode::OK);
        assert!(page.contains("Medewerker (host)") && page.contains("data-open-perm"));
        assert!(!page.contains(r#"name="named""#), "no switches by name");
    }

    /// Bound: a host's grant never holds a damaging action (given by name).
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_host_grants_no_damaging_action(pool: sqlx::PgPool) {
        let (w, _, (mia_id, _), (_, hank), (printer, _)) = hosted(&pool).await;
        let (status, body) = w
            .post(
                &hank,
                &format!("/permissions/people/{mia_id}"),
                &format!("named={}:{printer}", actions::DEVICE_GCODE),
            )
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert!(body.contains("authz/ROLE_ABOVE_OWN"), "{body}");
    }

    /// Bound: a host's grant never holds `device.manage` (the level manage), nor does the role.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_host_grants_no_device_manage(pool: sqlx::PgPool) {
        let (w, _, (mia_id, _), (hank_id, hank), (printer, _)) = hosted(&pool).await;
        let (status, body) = w
            .post(
                &hank,
                &format!("/permissions/people/{mia_id}/permission"),
                &format!("on=m:{printer}&level=manage"),
            )
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert!(body.contains("authz/ROLE_ABOVE_OWN"), "{body}");
        // device_access: a host as a member, never device.manage.
        let held: i64 = sqlx::query_scalar(
            "SELECT actions FROM device_access WHERE user_id = $1 AND machine_id = $2",
        )
        .bind(hank_id)
        .bind(&printer)
        .fetch_one(w.store.pg().admin_in_tests())
        .await
        .unwrap();
        assert_eq!(held, actions::VIEW);
        assert_eq!(
            w.post(&hank, &format!("/machines/{printer}/access"), "induction=0")
                .await
                .0,
            StatusCode::FORBIDDEN
        );
    }

    /// Bound: a host never grants to their own row, nor answers their own request.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_host_never_grants_to_themselves(pool: sqlx::PgPool) {
        let (w, _, _, (hank_id, hank), (printer, space)) = hosted(&pool).await;
        let form = format!("on=m:{printer}&level:m:{printer}=use");
        let (status, body) = w
            .post(&hank, &format!("/permissions/people/{hank_id}"), &form)
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert!(body.contains("authz/ROLE_ABOVE_OWN"), "{body}");
        assert_eq!(
            w.post(&hank, &format!("/machines/{printer}/ask"), "")
                .await
                .0,
            StatusCode::NO_CONTENT
        );
        let id = w.store.requests(space).await.unwrap()[0].id;
        let (status, body) = w
            .post(&hank, &format!("/permissions/requests/{id}/give"), "")
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert!(body.contains("authz/ROLE_ABOVE_OWN"), "{body}");
    }

    /// A host answers someone else's request; never the space's settings, roles or tokens; host is
    /// offered in invites and the member list, for this space only.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_host_handles_requests_not_the_space(pool: sqlx::PgPool) {
        let (w, olga, (mia_id, mia), (hank_id, hank), (printer, space)) = hosted(&pool).await;
        w.post(&mia, &format!("/machines/{printer}/ask"), "").await;
        let id = w.store.requests(space).await.unwrap()[0].id;
        assert_eq!(
            w.post(&hank, &format!("/permissions/requests/{id}/give"), "")
                .await
                .0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            w.store.grants(space, &printer).await.unwrap()[0].user_id,
            mia_id
        );
        for (path, form) in [
            ("/space/name", "name=x"),
            ("/space/host-label", "label=x"),
            ("/space/invites", "role=member&scope=space"),
            ("/space/tokens", "name=x&role=member"),
        ] {
            assert_eq!(
                w.post(&hank, path, form).await.0,
                StatusCode::FORBIDDEN,
                "{path}"
            );
        }
        assert_eq!(
            w.post(
                &hank,
                &format!("/space/members/{mia_id}/role"),
                "role=host&scope=space"
            )
            .await
            .0,
            StatusCode::FORBIDDEN
        );
        // The owner: host by invite for this space, never for the whole organisation.
        assert_eq!(
            w.post(&olga, "/space/invites", "role=host&scope=space")
                .await
                .0,
            StatusCode::OK
        );
        assert_eq!(
            w.post(&olga, "/space/invites", "role=host&scope=organisation")
                .await
                .0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            w.post(&olga, "/space/host-label", "label=Medewerker")
                .await
                .0,
            StatusCode::NO_CONTENT
        );
        let (_, page) = w.get(&olga, "/space/members").await;
        assert!(page.contains(r#"<option value="host">Medewerker (host)</option>"#));
        assert!(page.contains("Medewerker (host)</option>") && page.contains("hank"));
        assert_eq!(
            w.store.role_of(hank_id, space).await.unwrap(),
            Some(Role::Host)
        );
    }

    /// A laser job starts only when a person, in their session, presses Start: `print` and
    /// "Start again from there" do; an API token's print is refused; the copies after the
    /// first wait in the queue and nothing starts them.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_laser_starts_only_by_a_person(pool: sqlx::PgPool) {
        use crate::store::{JobState, LASER_NEVER_ALONE};
        let w = World::new(&pool).await;
        let (org, space) = {
            let owner = w
                .store
                .create_user("olga", "Olga", "x", false)
                .await
                .unwrap();
            w.store
                .create_organisation("Fablab", "Werkplaats", owner)
                .await
                .unwrap()
        };
        let (adam_id, adam) = w.person("adam", Some((org, Role::Admin)), None).await;
        let (laser, token) = {
            let s = &w.store;
            let laser = s
                .add_virtual(space, crate::profiles::find("ortur/lm2-pro-s2").unwrap())
                .await
                .unwrap();
            let token = s
                .virtual_machines()
                .await
                .unwrap()
                .into_iter()
                .find(|(m, ..)| *m == laser)
                .unwrap()
                .1;
            s.add_file(
                space,
                "f1",
                "sign.gcode",
                10,
                &crate::gcode::FileMeta {
                    kind: Some(maker_connect_protocol::MachineKind::Laser),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
            s.report(&token, &Default::default()).await.unwrap();
            (laser, token)
        };
        async fn jobs(w: &World, laser: &str) -> (i64, usize) {
            let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM jobs WHERE machine_id = $1")
                .bind(laser)
                .fetch_one(w.store.pg().admin_in_tests())
                .await
                .unwrap();
            let space: i64 = sqlx::query_scalar("SELECT space_id FROM machines WHERE id = $1")
                .bind(laser)
                .fetch_one(w.store.pg().admin_in_tests())
                .await
                .unwrap();
            (n, w.store.queue_of(space, laser).await.unwrap().len())
        }
        // An API token (no session) may not start a laser, even with permission to use it.
        assert_eq!(
            w.post(
                &adam,
                &format!("/machines/{laser}/grants"),
                &format!("user={adam_id}&level=operate")
            )
            .await
            .0,
            StatusCode::NO_CONTENT
        );
        let (status, body) = w.post(&adam, "/space/tokens", "name=Bot&role=admin").await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let api = serde_json::from_str::<serde_json::Value>(&body).unwrap()["token"]
            .as_str()
            .unwrap()
            .to_owned();
        let (status, body) = w
            .send(
                HttpRequest::post("/files/f1/print")
                    .header("authorization", format!("Bearer {api}"))
                    .header("content-type", "application/x-www-form-urlencoded")
                    .body(Body::from(format!("machine={laser}")))
                    .unwrap(),
            )
            .await;
        assert_eq!(
            (status, body.as_str()),
            (StatusCode::CONFLICT, LASER_NEVER_ALONE),
            "a token never starts a laser"
        );
        assert_eq!(jobs(&w, &laser).await, (0, 0));
        // HS7b: a laser takes one loaded job: no copies, no queue.
        let (status, body) = w
            .post(
                &adam,
                "/files/f1/print",
                &format!("machine={laser}&copies=3"),
            )
            .await;
        assert_eq!(
            (status, body.as_str()),
            (
                StatusCode::CONFLICT,
                "a laser takes one job at a time: no copies"
            )
        );
        // A person: the job is loaded, not started; nothing starts it by itself.
        let (status, body) = w
            .post(&adam, "/files/f1/print", &format!("machine={laser}"))
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(jobs(&w, &laser).await, (1, 0));
        {
            let s = &w.store;
            let job = s.active_job(space, &laser).await.unwrap().unwrap();
            assert_eq!(job.state, JobState::Loaded);
            assert_eq!(job.by.as_deref(), Some("adam"));
            assert_eq!(s.start_queued().await.unwrap(), 0, "a loaded job waits");
            assert_eq!(s.dispatch().await.unwrap(), 0);
        }
        // A token's replace takes nothing off: the loaded job stays (it is refused first).
        let (status, body) = w
            .send(
                HttpRequest::post("/files/f1/print")
                    .header("authorization", format!("Bearer {api}"))
                    .header("content-type", "application/x-www-form-urlencoded")
                    .body(Body::from(format!("machine={laser}&replace=true")))
                    .unwrap(),
            )
            .await;
        assert_eq!(
            (status, body.as_str()),
            (StatusCode::CONFLICT, LASER_NEVER_ALONE)
        );
        assert_eq!(
            w.store
                .active_job(space, &laser)
                .await
                .unwrap()
                .unwrap()
                .state,
            JobState::Loaded
        );
        // Stop on a loaded job: not now (the job never ran); the job stays loaded.
        let (status, body) = w
            .post(&adam, &format!("/machines/{laser}/job"), "action=stop")
            .await;
        assert_eq!(
            (status, body.as_str()),
            (
                StatusCode::CONFLICT,
                "not now: the job is loaded, not started"
            )
        );
        assert_eq!(
            w.store
                .active_job(space, &laser)
                .await
                .unwrap()
                .unwrap()
                .state,
            JobState::Loaded
        );
        let (status, _) = w
            .post(&adam, &format!("/machines/{laser}/job"), "action=pause")
            .await;
        assert_eq!(status, StatusCode::CONFLICT, "a loaded job is not paused");
        // "Take it off" (unload): it ends stopped, never started.
        let (status, body) = w
            .post(&adam, &format!("/machines/{laser}/job"), "action=unload")
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
        assert!(w.store.active_job(space, &laser).await.unwrap().is_none());
        let (status, body) = w
            .post(&adam, "/files/f1/print", &format!("machine={laser}"))
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(jobs(&w, &laser).await, (2, 0));
        {
            let s = &w.store;
            let job = s.active_job(space, &laser).await.unwrap().unwrap();
            s.set_job(space, job.id, JobState::Finished, None)
                .await
                .unwrap();
        }
        w.store.report(&token, &Default::default()).await.unwrap();
        assert_eq!(jobs(&w, &laser).await, (2, 0));
        // "Start again from there": a person; interrupted jobs start again.
        {
            let s = &w.store;
            let job = s.job(space, 2).await.unwrap().unwrap();
            s.set_job(space, job.id, JobState::Stopped, None)
                .await
                .unwrap();
            s.set_restart_line(space, job.id, 5).await.unwrap();
        }
        let (status, body) = w
            .post(&adam, &format!("/machines/{laser}/job"), "action=restart")
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
        assert_eq!(jobs(&w, &laser).await.0, 3);
        // Stop or pause with no job: "no job on this machine".
        w.store
            .set_job(space, 3, JobState::Finished, None)
            .await
            .unwrap();
        w.store.report(&token, &Default::default()).await.unwrap();
        for action in ["stop", "pause"] {
            let (status, body) = w
                .post(
                    &adam,
                    &format!("/machines/{laser}/job"),
                    &format!("action={action}"),
                )
                .await;
            assert_eq!(
                (status, body.as_str()),
                (StatusCode::NOT_FOUND, "no job on this machine"),
                "{action}"
            );
        }
    }

    /// An invite link: a newcomer makes an account and is in; the link works once.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn an_invite_link_lets_one_person_in(pool: sqlx::PgPool) {
        let w = World::new(&pool).await;
        let (org, space) = {
            let owner = w
                .store
                .create_user("olga", "Olga", "x", false)
                .await
                .unwrap();
            w.store
                .create_organisation("Fablab", "Werkplaats", owner)
                .await
                .unwrap()
        };
        let (_, adam) = w.person("adam", Some((org, Role::Admin)), None).await;
        let (status, body) = w
            .post(&adam, "/space/invites", "role=member&scope=organisation")
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let path = serde_json::from_str::<serde_json::Value>(&body).unwrap()["path"]
            .as_str()
            .unwrap()
            .to_owned();
        let (status, page) = w
            .send(HttpRequest::get(&path).body(Body::empty()).unwrap())
            .await;
        assert_eq!(status, StatusCode::OK);
        assert!(
            page.contains("adam") && page.contains("Fablab") && page.contains("member"),
            "{page}"
        );
        let join = |form: &str| {
            HttpRequest::post(&path)
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(form.to_owned()))
                .unwrap()
        };
        let (status, _) = w
            .send(join(
                "display_name=Nina&name=nina&password=a+long+password&again=a+long+password",
            ))
            .await;
        assert_eq!(status, StatusCode::SEE_OTHER);
        let nina = w.store.user_id("nina").await.unwrap().unwrap();
        assert_eq!(
            w.store.role_of(nina, space).await.unwrap(),
            Some(Role::Member)
        );
        let (status, _) = w
            .send(join(
                "display_name=Other&name=other&password=a+long+password&again=a+long+password",
            ))
            .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "used");
        // An admin of one space only cannot invite into the whole organisation.
        let (_, sam) = w.person("sam", None, Some((space, Role::Admin))).await;
        assert_eq!(
            w.post(&sam, "/space/invites", "role=member&scope=organisation")
                .await
                .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            w.post(&sam, "/space/invites", "role=member&scope=space")
                .await
                .0,
            StatusCode::OK
        );
    }

    /// An API token: in the address (as Moonraker sends it) or a header; its role holds;
    /// revoked, it stops; what it did is in the audit log under its name.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn tokens_and_the_audit_log(pool: sqlx::PgPool) {
        let w = World::new(&pool).await;
        let (org, space) = {
            let owner = w
                .store
                .create_user("olga", "Olga", "x", false)
                .await
                .unwrap();
            w.store
                .create_organisation("Fablab", "Werkplaats", owner)
                .await
                .unwrap()
        };
        let (_, adam) = w.person("adam", Some((org, Role::Admin)), None).await;
        let (status, body) = w
            .post(&adam, "/space/tokens", "name=Voron&role=member")
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let token = serde_json::from_str::<serde_json::Value>(&body).unwrap()["token"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(token.starts_with(TOKEN_PREFIX));
        // A token is no person: /api/me gives its name, its space and its role (#179).
        let (status, me) = w
            .send(
                HttpRequest::get("/api/me")
                    .header("authorization", format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{me}");
        let me: serde_json::Value = serde_json::from_str(&me).unwrap();
        assert_eq!(
            me["name"], "token \"Voron\"",
            "named as the audit log names it"
        );
        assert_eq!(
            (
                &me["space"]["id"],
                &me["space"]["role"],
                &me["instance_admin"]
            ),
            (
                &serde_json::json!(space),
                &serde_json::json!("member"),
                &serde_json::json!(false)
            )
        );
        // A client that sends no headers: the token in the address, the path after it.
        let (status, _) = w
            .send(
                HttpRequest::get(format!("/t/{token}/api/me"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
        assert_eq!(status, StatusCode::OK);
        let (status, _) = w
            .send(
                HttpRequest::post("/api/projects")
                    .header("authorization", format!("Bearer {token}"))
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"name": "Prusa"}"#))
                    .unwrap(),
            )
            .await;
        assert!(status.is_success(), "{status}");
        // A member's token does not add machines.
        let (status, _) = w
            .send(
                HttpRequest::post("/klipper")
                    .header("authorization", format!("Bearer {token}"))
                    .header("content-type", "application/x-www-form-urlencoded")
                    .body(Body::from("name=x"))
                    .unwrap(),
            )
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        // A made-up token, a header someone set themselves: nothing.
        let (status, _) = w
            .send(
                HttpRequest::get("/t/mct_nonsense/api/me")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        let (status, _) = w
            .send(
                HttpRequest::get("/api/me")
                    .header(crate::auth::TOKEN_HEADER, &token)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
        assert_eq!(
            status,
            StatusCode::UNAUTHORIZED,
            "the header is the server's own, not the client's"
        );
        let log = w.store.audit_log(space, 10).await.unwrap();
        assert!(
            log.iter()
                .any(|l| l.actor == "token \"Voron\"" && l.action == "made a project"),
            "{log:?}"
        );
        assert!(
            log.iter()
                .any(|l| l.actor == "adam" && l.action == "made an API token"),
            "{log:?}"
        );
        // Revoked: it stops.
        let id = w.store.tokens(space).await.unwrap()[0].id;
        assert_eq!(
            w.post(&adam, &format!("/space/tokens/{id}/revoke"), "")
                .await
                .0,
            StatusCode::NO_CONTENT
        );
        let (status, _) = w
            .send(
                HttpRequest::get(format!("/t/{token}/api/me"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    /// Every route and what it answers, as checked in (`tests/routes.txt`): the route paths
    /// as `route_sources` parses them, `RULES`, the status of each method on each path for
    /// each role and for no session (the router called with made-up path parameters), and a
    /// hash of the page shell and of every embedded style and script. Moving code must not
    /// change it. `MAKER_CONNECT_REGENERATE_ROUTES=1` writes it anew.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(all(
            feature = "cameras",
            feature = "pg-tests",
            not(feature = "dev-virtual")
        )),
        ignore = "the snapshot is of the release build with all modules (docs/archive/plans/hub-modules.md), \
                  without `dev-virtual`, on Postgres"
    )]
    async fn the_routes_are_as_checked_in(pool: sqlx::PgPool) {
        use sha2::{Digest, Sha256};
        use std::fmt::Write as _;
        let hash = |bytes: &[u8]| -> String {
            Sha256::digest(bytes)
                .iter()
                .fold(String::new(), |mut out, b| {
                    let _ = write!(out, "{b:02x}");
                    out
                })
        };

        // The route paths.
        let mut paths = std::collections::BTreeSet::new();
        for source in route_sources() {
            for piece in source.split(".route(").skip(1) {
                let piece = piece.trim_start();
                let path = match piece.strip_prefix('"').and_then(|r| r.split('"').next()) {
                    Some(p) if p.starts_with('/') => p,
                    _ => continue,
                };
                paths.insert(path.to_owned());
            }
        }
        let mut text = String::new();
        text.push_str("# route paths\n");
        for path in &paths {
            let _ = writeln!(text, "{path}");
        }
        text.push_str("# RULES\n");
        for rule in RULES {
            let _ = writeln!(text, "{rule:?}");
        }

        // The status of each method on each path, for no session and for each role.
        text.push_str("# status: method path, then none guest member host admin owner\n");
        // A new hub: the store emptied again, its owner and organisation, and a session for
        // no one and for each role.
        async fn new_hub(pool: &sqlx::PgPool) -> (World, Vec<Option<String>>) {
            let store = Store::fresh_for_test(pool).await;
            let w = World {
                app: crate::app(store.clone()),
                store,
            };
            let owner = w
                .store
                .create_user("olga", "Olga", "x", false)
                .await
                .unwrap();
            let (org, _) = w
                .store
                .create_organisation("Fablab", "Werkplaats", owner)
                .await
                .unwrap();
            let mut cookies: Vec<Option<String>> = vec![None];
            for role in [
                Role::Guest,
                Role::Member,
                Role::Host,
                Role::Admin,
                Role::Owner,
            ] {
                let name = role.as_str();
                // A host is a space role only (no organisation host).
                let (in_org, in_space) = match role {
                    Role::Host => (None, Some((w.store.a_space_of(org).await, role))),
                    _ => (Some((org, role)), None),
                };
                cookies.push(Some(w.person(name, in_org, in_space).await.1));
            }
            (w, cookies)
        }
        let mut fresh: Option<(World, Vec<Option<String>>)> = None;
        for path in &paths {
            let mut address = String::new();
            let mut rest = path.as_str();
            while let Some(open) = rest.find('{') {
                address.push_str(&rest[..open]);
                let close = rest[open..].find('}').unwrap() + open;
                address.push_str(if rest[open..].starts_with("{*") {
                    "9/9"
                } else {
                    "9"
                });
                rest = &rest[close + 1..];
            }
            address.push_str(rest);
            for method in [
                Method::GET,
                Method::POST,
                Method::PUT,
                Method::PATCH,
                Method::DELETE,
            ] {
                // Every line starts on a new hub (the database emptied again). A line whose
                // calls were all refused before a handler ran (401, 403, 405) leaves the hub as
                // it was, so the next line keeps it.
                if fresh.is_none() {
                    fresh = Some(new_hub(&pool).await);
                }
                let (w, cookies) = fresh.as_ref().unwrap();
                let mut keep = true;
                let mut line = format!("{method} {path} =>");
                for cookie in cookies {
                    let mut request = HttpRequest::builder()
                        .method(method.clone())
                        .uri(&address)
                        .header("x-requested-with", "fetch");
                    if let Some(cookie) = cookie {
                        request = request.header("cookie", cookie);
                    }
                    let response = w
                        .app
                        .clone()
                        .oneshot(request.body(Body::empty()).unwrap())
                        .await
                        .unwrap();
                    let status = response.status().as_u16();
                    keep &= matches!(status, 401 | 403 | 405);
                    let _ = write!(line, " {status}");
                }
                if !keep {
                    fresh = None;
                }
                text.push_str(&line);
                text.push('\n');
            }
        }

        // The page shell, and every embedded style and script, by file.
        text.push_str("# embedded\n");
        let _ = writeln!(
            text,
            "header {}",
            hash(crate::header("Space", "", "").as_bytes())
        );
        fn assets(dir: &std::path::Path, out: &mut Vec<(String, Vec<u8>)>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    assets(&path, out);
                } else if path.extension().is_some_and(|x| x == "css" || x == "js") {
                    let name = path.file_name().unwrap().to_string_lossy().into_owned();
                    out.push((name, std::fs::read(&path).unwrap()));
                }
            }
        }
        let mut files = Vec::new();
        assets(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut files,
        );
        files.sort();
        for (name, bytes) in files {
            let _ = writeln!(text, "{name} {}", hash(&bytes));
        }

        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/routes.txt");
        if std::env::var("MAKER_CONNECT_REGENERATE_ROUTES").is_ok_and(|v| v == "1") {
            std::fs::write(path, &text).unwrap();
        } else {
            assert!(
                text == include_str!("../tests/routes.txt"),
                "the routes differ from tests/routes.txt"
            );
        }
    }
}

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
