//! Permissions: who may use which machine. Per person, per machine and per group of
//! machines; a machine is open to every member of the space, or needs permission. Shown in
//! the Space page: per person in its Members tab, groups and machines in its Permissions tab.
//! (Not to be mixed up with access: getting in, through doors with locks; that is physical,
//! and a thing of its own.)

use crate::access::actions::{self, Actions, DAMAGING};
use crate::access::{Access, Level, Role};
use crate::space_page::day;
use crate::{Store, escape, failed};
use axum::{
    Form, Router,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::post,
};
use serde::Deserialize;

/// A host's grant outside its bounds (decisions/20261119-host-role-and-area-rights.md, authz.md "A host's
/// grants"): never `device.manage` nor a damaging action, never on the host's own row. In the
/// no-self-elevation family, as `authz/ROLE_ABOVE_OWN`; api.md's error body.
pub(crate) fn host_bound(access: &Access, user: i64, beyond: bool) -> Result<(), Box<Response>> {
    if access.role != Role::Host || (user != access.user_id && !beyond) {
        return Ok(());
    }
    let text = if user == access.user_id {
        "a host does not grant on their own row"
    } else {
        "a host grants neither manage nor an action given by name"
    };
    Err(Box::new(
        (
            StatusCode::FORBIDDEN,
            axum::Json(serde_json::json!({ "code": "authz/ROLE_ABOVE_OWN", "text": text })),
        )
            .into_response(),
    ))
}

pub fn routes() -> Router<Store> {
    Router::new()
        .route("/permissions/people/{user}", post(set_permissions))
        .route("/machines/{id}/ask", post(ask))
        .route("/permissions/requests/{id}/{answer}", post(answer))
        .route("/permissions/groups/{group}/people/{user}", post(tick))
        .route(
            "/permissions/people/{user}/permission",
            post(give_permission),
        )
        .route("/permissions/groups", post(new_group))
        .route("/permissions/groups/{group}/remove", post(remove_group))
        .route("/permissions/groups/{group}/approval", post(group_approval))
        .route("/permissions/groups/{group}/hours", post(group_hours))
        .route("/permissions/groups/{group}/machines", post(group_machine))
        .route(
            "/permissions/groups/{group}/machines/{machine}/remove",
            post(group_machine_out),
        )
        .route("/permissions/groups/{group}/grants", post(group_grant))
        .route("/permissions/groups/{group}/locks", post(group_lock))
        .route(
            "/permissions/groups/{group}/locks/{machine}/{lock}/remove",
            post(group_lock_out),
        )
        .route("/permissions/locks", post(lock_open))
        .route(
            "/permissions/groups/{group}/grants/{user}/remove",
            post(group_ungrant),
        )
        .route("/machines/{id}/access", post(machine_access))
        .route("/machines/{id}/grants", post(grant))
        .route("/machines/{id}/grants/{user}/remove", post(ungrant))
}

/// The Space page's access parts: per member what they may use (for the Members tab), the
/// Groups tab, and the Machines tab.
pub(crate) struct Parts {
    /// The matrix of people and machine groups, for the Members tab.
    pub matrix: String,
    pub groups: String,
    pub machines: String,
}

/// The damaging actions a machine can be given by name (#314), only where one does something: typed
/// G-code where the hub sends it ([`crate::store::takes_commands`]; never a laser,
/// decisions/20261119-no-raw-gcode-on-a-laser.md, until #317), Start burn on a laser. No
/// "Firmware update" switch: nothing asks for `device.firmware` yet.
fn named_for(machine: &crate::store::Machine) -> Vec<(Actions, &'static str)> {
    if machine.kind == maker_connect_protocol::MachineKind::Laser {
        vec![(actions::MC_LASER_START, "Start burn")]
    } else if crate::store::takes_commands(&machine.link) {
        vec![(actions::DEVICE_GCODE, "G-code")]
    } else {
        Vec::new()
    }
}

/// The two levels to choose from, one chosen.
fn level_options(chosen: Level) -> String {
    [
        (Level::Use, "use: jobs, labels"),
        (Level::Operate, "operate: also move, heat"),
    ]
    .iter()
    .map(|(l, text)| {
        format!(
            r#"<option value="{v}"{sel}>{text}</option>"#,
            v = l.as_str(),
            sel = if *l == chosen { " selected" } else { "" }
        )
    })
    .collect()
}

fn x_form(action: &str, title: &str) -> String {
    format!(
        r#"<form method="post" action="{action}" data-async data-then="reload" data-done="Taken away"><span class="fw"><button class="btn primary" title="{title}" aria-label="{title}">×</button></span></form>"#,
        action = escape(action)
    )
}

pub(crate) async fn parts(store: &Store, access: &Access) -> Result<Parts, crate::store::BoxError> {
    let space = access.space;
    let admin = access.role >= Role::Admin;
    // Hosts handle requests and record inductions (grants.manage, bounded by host_bound).
    let staff = access.role >= Role::Host;
    let host_label = store.host_label(space).await?;
    let members = store.members(space).await?;
    let machines = store.machines(space).await?;
    let groups = store.groups(space).await?;
    // The door controllers, for their locks (wiki Design: Devices and Rights).
    let boards = store.door_controllers(space).await?;
    let mut closed_of = Vec::new();
    let mut machine_grants: Vec<(String, i64, crate::access::Grant)> = Vec::new();
    // The damaging actions given by name (#314), on every machine: (machine, person, actions).
    let mut named_of: Vec<(&str, i64, Actions)> = Vec::new();
    for machine in &machines {
        let closed = machine.induction_required;
        for g in store.grants(space, &machine.id).await? {
            named_of.push((&machine.id, g.user_id, g.actions & DAMAGING));
            // A grant of damaging actions only is no level.
            if closed && g.actions & actions::DEVICE_VIEW != 0 {
                machine_grants.push((machine.id.clone(), g.user_id, g));
            }
        }
        closed_of.push((machine, closed));
    }

    // Who may use what: a matrix, a person per row, a machine group per column (and doors,
    // planned). A tick saves at once; Permissions… per person for the rest (use or operate,
    // until when, single machines). Someone who is no admin sees only their own row.
    let mut matrix_rows = String::new();
    for m in members
        .iter()
        .filter(|m| staff || m.user_id == access.user_id)
    {
        let who = escape(&m.display_name);
        let guest = m.role == Role::Guest;
        // A host grants to anyone but themselves (host_bound).
        let grants_here = admin || staff && m.user_id != access.user_id;
        let cells: String = groups
            .iter()
            .map(|g| {
                if guest {
                    return r#"<td class="mx"><small class="muted">—</small></td>"#.to_owned();
                }
                let grant = g.grants.iter().find(|gr| gr.user_id == m.user_id);
                format!(
                    r#"<td class="mx"><label title="{who} · {group}"><input type="checkbox" data-mx-user="{user}" data-mx-group="{gid}"{checked}{disabled}></label><button type="button" class="mx-level" data-mx-level="{user}:{gid}" title="operate: jobs, moving, heating · use: jobs only. Click to switch."{shown}{disabled}>{level}</button></td>"#,
                    shown = if grant.is_some() { "" } else { " hidden" },
                    group = escape(&g.name),
                    user = m.user_id,
                    gid = g.id,
                    checked = if grant.is_some() { " checked" } else { "" },
                    disabled = if grants_here { "" } else { " disabled" },
                    level = grant.map(|gr| gr.level.as_str()).unwrap_or(""),
                )
            })
            .collect();
        // Permissions on single machines, outside the groups: counted, changed in the window.
        let single = machine_grants
            .iter()
            .filter(|(_, u, _)| *u == m.user_id)
            .count();
        let body = if guest {
            format!(
                r#"<p>{who} is a guest: guests look only, whatever they are given.</p><p class="muted">Make them a member (the role, above) to let them use machines.</p>"#
            )
        } else if machines.is_empty() {
            r#"<p>There are no machines in this space yet.</p>"#.to_owned()
        } else {
            let row = |on: String, label: String, grant: Option<&crate::access::Grant>| {
                format!(
                    r#"<tr><td><label class="pick"><input type="checkbox" name="on" value="{on}"{checked}> {label}</label></td><td><select name="level:{on}" aria-label="May">{levels}</select></td><td><input class="small" type="date" name="until:{on}" value="{date}" aria-label="Until"></td><td><input class="small" name="note:{on}" value="{note}" maxlength="200" placeholder="trained by…" aria-label="Note"></td></tr>"#,
                    checked = if grant.is_some() { " checked" } else { "" },
                    note = escape(grant.and_then(|g| g.note.as_deref()).unwrap_or("")),
                    levels = level_options(grant.map_or(Level::Use, |g| g.level)),
                    date = grant
                        .and_then(|g| g.expires_at)
                        .map(day)
                        .unwrap_or_default(),
                )
            };
            let mut rows = String::new();
            for g in &groups {
                rows += &row(
                    format!("g:{}", g.id),
                    format!(
                        "<b>{}</b> <small class=\"muted\">group, {}</small>",
                        escape(&g.name),
                        holds(g)
                    ),
                    g.grants.iter().find(|gr| gr.user_id == m.user_id),
                );
            }
            for (machine, closed) in &closed_of {
                if !*closed {
                    continue;
                }
                rows += &row(
                    format!("m:{}", machine.id),
                    escape(&machine.name),
                    machine_grants
                        .iter()
                        .find(|(id, u, _)| id == &machine.id && *u == m.user_id)
                        .map(|(_, _, g)| g),
                );
            }
            // Each damaging action its own switch, on the machines it is for (#314).
            let named: String = machines
                .iter()
                .filter(|machine| admin && !named_for(machine).is_empty())
                .map(|machine| {
                    let held = named_of
                        .iter()
                        .filter(|(id, u, _)| *id == machine.id && *u == m.user_id)
                        .fold(0, |a, (_, _, b)| a | b);
                    let switches: String = named_for(machine)
                        .iter()
                        .map(|(bit, text)| {
                            format!(
                                r#"<label class="pick"><input type="checkbox" name="named" value="{bit}:{id}"{checked}> {text}</label> "#,
                                id = escape(&machine.id),
                                checked = if held & bit != 0 { " checked" } else { "" },
                            )
                        })
                        .collect();
                    format!(r#"<tr><td>{}</td><td colspan="3">{switches}</td></tr>"#, escape(&machine.name))
                })
                .collect::<String>();
            // No table when no machine of the space has a switch that does something.
            let named = if named.is_empty() {
                named
            } else {
                format!(
                    r#"<table class="list perm-table"><thead><tr><th>Given by name</th><th colspan="3">Each its own permission; being owner does not give it</th></tr></thead><tbody>{named}</tbody></table>"#
                )
            };
            format!(
                r#"<form method="post" action="permissions/people/{id}" data-async data-then="reload" data-done="Permissions saved"><table class="list perm-table"><thead><tr><th>May use</th><th>As</th><th>Until</th><th>Note</th></tr></thead><tbody>{rows}</tbody></table><p class="muted" style="font-size:13px">Use: jobs and labels. Operate: also move, heat. No date: no end.</p>{named}<div class="dialog-actions"><span class="fw"><button type="button" class="btn ghost" data-close>Cancel</button></span><span class="fw"><button class="btn primary">Save</button></span></div></form>"#,
                id = m.user_id
            )
        };
        let edit = if grants_here {
            format!(
                r#"<span class="fw"><button type="button" class="btn small ghost" data-open-perm="{id}">Permissions…</button></span><dialog class="perm-dialog" data-perm="{id}" aria-label="Permissions of {who}"><div class="dialog-head"><h2>Permissions of {who}</h2><button type="button" class="close" data-close aria-label="Close">✕</button></div><section>{body}</section></dialog>"#,
                id = m.user_id
            )
        } else {
            String::new()
        };
        matrix_rows += &format!(
            r#"<tr><td><b>{who}</b><br><small>{role}</small></td>{cells}<td class="mx-more">{single}{edit}</td></tr>"#,
            role = escape(&crate::space_page::role_name(m.role, &host_label)),
            single = match single {
                0 => String::new(),
                1 => "<small>+ 1 machine</small> ".to_owned(),
                n => format!("<small>+ {n} machines</small> "),
            },
        );
    }
    let group_heads: String = groups
        .iter()
        .map(|g| {
            format!(
                r#"<th class="mx" title="{holds}">{name}</th>"#,
                name = escape(&g.name),
                holds = holds(g),
            )
        })
        .collect();
    // What people asked the staff for: give (what they asked, on that machine) or decline.
    let asked = if staff {
        store.requests(space).await?
    } else {
        Vec::new()
    };
    let requests = if asked.is_empty() {
        String::new()
    } else {
        let rows: String = asked
            .iter()
            .map(|r| {
                format!(
                    r#"<tr><td><b>{who}</b></td><td>{machine}</td><td><small>{what}</small></td><td class="since"><small>{at}</small></td><td class="mx-more"><form method="post" action="permissions/requests/{id}/give" data-async data-then="reload" data-done="Given"><span class="fw"><button class="btn small">{give}</button></span></form> <form method="post" action="permissions/requests/{id}/decline" data-async data-then="reload" data-done="Declined"><span class="fw"><button class="btn small ghost">Decline</button></span></form></td></tr>"#,
                    who = escape(&r.who),
                    machine = escape(&r.machine),
                    what = match (r.level, r.training) {
                        (Level::Operate, _) => "asks to operate",
                        (_, true) => "asks for a training",
                        _ => "asks for permission",
                    },
                    at = crate::space_page::local_day(r.asked_at),
                    id = r.id,
                    give = if r.training && r.level == Level::Use { "Trained: give it" } else { "Give" },
                )
            })
            .collect();
        format!(
            r#"<section class="section asked"><h3>Asked for <span class="tag">{n}</span></h3><p class="muted">People asked the staff to use a machine, or to operate one (move, heat). Give is what they asked for, on that machine; more under Permissions….</p><div class="table-wrap"><table><tbody>{rows}</tbody></table></div></section>"#,
            n = asked.len()
        )
    };
    let matrix = format!(
        r#"{requests}<section class="card"><h3>Who may use what</h3><p class="muted">A person per row, a group per column: a tick gives permission on everything in it, at once: its machines to use, its locks to open. Permissions… for the rest: use or operate, until when, single machines. Owners and admins too: managing is not using. Groups are made under Permissions.</p><div class="mx-wrap"><table class="list mx-table"><thead><tr><th>Who</th>{group_heads}{no_groups}<th></th></tr></thead><tbody>{matrix_rows}</tbody></table></div></section>"#,
        no_groups = if groups.is_empty() {
            r#"<th class="mx"><small class="muted">no groups yet</small></th>"#
        } else {
            ""
        },
    );

    // Machine groups: only machines; who may use them is set under Who may use what.
    let mut cards = String::new();
    let windows = store.group_windows(space).await?;
    for g in &groups {
        let devices: String = g
            .machines
            .iter()
            .map(|(id, name)| {
                format!(
                    r#"<li>{}{}</li>"#,
                    escape(name),
                    if admin {
                        x_form(
                            &format!("permissions/groups/{}/machines/{}/remove", g.id, id),
                            "Take out of the group",
                        )
                    } else {
                        String::new()
                    }
                )
            })
            .collect();
        let outside: String = machines
            .iter()
            .filter(|m| !g.machines.iter().any(|(id, _)| id == &m.id))
            .map(|m| {
                format!(
                    r#"<option value="{}">{}</option>"#,
                    escape(&m.id),
                    escape(&m.name)
                )
            })
            .collect();
        // Its locks: by name, the door controller in the title.
        let locks: String = g
            .locks
            .iter()
            .map(|(board, lock, name)| {
                format!(
                    r#"<li title="{on}">🔒 {name}{x}</li>"#,
                    on = escape(&board_name(&boards, board)),
                    name = escape(name),
                    x = if admin {
                        x_form(
                            &format!(
                                "permissions/groups/{}/locks/{}/{}/remove",
                                g.id, board, lock
                            ),
                            "Take out of the group",
                        )
                    } else {
                        String::new()
                    }
                )
            })
            .collect();
        let locks_outside: String = locks_in_use(&boards)
            .filter(|(b, n, _)| !g.locks.iter().any(|(id, l, _)| id == &b.id && l == n))
            .map(|(b, n, name)| {
                format!(
                    r#"<option value="{id}:{n}">{name} · {board}</option>"#,
                    id = escape(&b.id),
                    name = escape(&name),
                    board = escape(&b.name)
                )
            })
            .collect();
        let add_lock = if admin && !locks_outside.is_empty() {
            format!(
                r#"<li class="add"><form method="post" action="permissions/groups/{}/locks" data-async data-then="reload" data-done="Added to the group"><select name="lock" aria-label="Add a lock to {}" onchange="if (this.value) this.form.requestSubmit()"><option value="">+ lock</option>{locks_outside}</select></form></li>"#,
                g.id,
                escape(&g.name)
            )
        } else {
            String::new()
        };
        let add_device = if admin && !outside.is_empty() {
            format!(
                r#"<li class="add"><form method="post" action="permissions/groups/{}/machines" data-async data-then="reload" data-done="Added to the group"><select name="machine" aria-label="Add a machine to {}" onchange="if (this.value) this.form.requestSubmit()"><option value="">+ machine</option>{outside}</select></form></li>"#,
                g.id,
                escape(&g.name)
            )
        } else {
            String::new()
        };
        cards += &format!(
            r#"<article class="gcard"><header><b>{name}</b>{remove}</header><ul class="pchips">{devices}{locks}{add_device}{add_lock}</ul>{approval}{hours}{times}{who}</article>"#,
            // Item 6 (crate::quota): hours per week per member.
            hours = if admin {
                format!(
                    r#"<form method="post" action="permissions/groups/{}/hours" data-async data-done="Saved" class="ghours"><label>Hours per week per member <input name="hours" inputmode="decimal" size="4" value="{}" placeholder="no limit" aria-label="Hours per week per member on this group's machines"></label> <button class="btn small ghost">Save</button> <small class="muted">hosts, admins and owners are not counted</small></form>"#,
                    g.id,
                    g.hours_per_week.map(|h| h.to_string()).unwrap_or_default()
                )
            } else if let Some(h) = g.hours_per_week {
                format!(r#"<p class="gwho">{h} hours per week per member.</p>"#)
            } else {
                String::new()
            },
            name = escape(&g.name),
            // Item 5 (docs/notes/hub-extras.md): a host, admin or owner approves what members put on
            // its printers.
            approval = if admin {
                format!(
                    r#"<form method="post" action="permissions/groups/{}/approval" data-async data-done="Saved" class="gapproval"><label><input type="checkbox" name="on" value="1"{} onchange="this.form.requestSubmit()"> Jobs need approval <small class="muted">a host, admin or owner approves what members put on its printers</small></label></form>"#,
                    g.id,
                    if g.jobs_need_approval { " checked" } else { "" }
                )
            } else if g.jobs_need_approval {
                r#"<p class="gwho">Jobs on its printers need approval.</p>"#.to_owned()
            } else {
                String::new()
            },
            times = crate::pages::times_page::group_times(
                g.id,
                windows.get(&g.id).map_or(&[][..], Vec::as_slice),
                admin
            ),
            remove = if admin {
                format!(
                    r#"<form method="post" action="permissions/groups/{}/remove" data-async data-then="reload" data-done="Group removed" data-confirm="Remove the group {}? The permissions on it go too; those per machine stay."><span class="fw"><button class="btn small ghost" title="Remove the group">Remove</button></span></form>"#,
                    g.id,
                    escape(&g.name)
                )
            } else {
                String::new()
            },
            who = if g.grants.is_empty() {
                r#"<p class="gwho">Nobody has it yet: tick it for someone under Who may use what.</p>"#
                    .to_owned()
            } else {
                format!(
                    r#"<p class="gwho">{} {}.</p>"#,
                    g.grants
                        .iter()
                        .map(|gr| escape(&gr.display_name))
                        .collect::<Vec<_>>()
                        .join(", "),
                    if g.grants.len() == 1 {
                        "has it"
                    } else {
                        "have it"
                    }
                )
            },
        );
    }
    let new_group = if admin {
        r#"<form method="post" action="permissions/groups" data-async data-then="reload" data-done="Group made" class="gnew"><input name="name" required maxlength="60" placeholder="3D printers" aria-label="Name of a new group"><select name="kind" aria-label="Start with"><option value="">empty</option><option value="all">with all machines</option><option value="fdm">with all 3D printers</option><option value="laser">with all lasers</option><option value="label">with all label printers</option></select><span class="fw"><button class="btn ghost">New group</button></span></form>"#
    } else {
        ""
    };
    let groups_html = format!(
        r#"<section class="card"><h3>Groups</h3><p class="muted">Machines and locks that go together: the 3D printers, the lockers. Who has a group is ticked under Who may use what; it gives every machine in it to use and every lock in it to open, also those added later.</p><div class="gcards">{}</div>{new_group}</section>"#,
        if cards.is_empty() {
            r#"<p class="muted">No groups yet.</p>"#.to_owned()
        } else {
            cards
        }
    );

    // Each machine, per type (owner, 2026-11-27: "per type staat incl deuren"): open to every
    // member, or only with permission; and who has it.
    let mut rows: Vec<(maker_connect_protocol::MachineKind, String)> = Vec::new();
    for (machine, closed) in &closed_of {
        let in_groups: Vec<String> = groups
            .iter()
            .filter(|g| g.machines.iter().any(|(id, _)| id == &machine.id))
            .map(|g| escape(&g.name))
            .collect();
        let who: Vec<String> = members
            .iter()
            .filter_map(|m| {
                let direct = machine_grants
                    .iter()
                    .find(|(id, u, _)| id == &machine.id && *u == m.user_id)
                    .map(|(_, _, g)| g.level);
                let via = groups
                    .iter()
                    .filter(|g| g.machines.iter().any(|(id, _)| id == &machine.id))
                    .flat_map(|g| {
                        g.grants.iter().filter(|gr| {
                            gr.user_id == m.user_id
                                && gr.expires_at.is_none_or(|t| t > crate::store::now())
                        })
                    })
                    .map(|gr| gr.level)
                    .max();
                direct
                    .max(via)
                    .map(|l| format!("{} · {}", escape(&m.display_name), l.as_str()))
            })
            .collect();
        // Three choices, one always on: open to every member, needs permission, or needs a
        // training (a permission that says someone was shown how).
        let mode = if !*closed {
            0
        } else if machine.training {
            2
        } else {
            1
        };
        let toggle = if admin {
            let choice = |value: u8, text: &str| {
                format!(
                    r#"<label><input type="radio" name="induction" value="{value}"{checked} onchange="this.form.requestSubmit()"> {text}</label>"#,
                    checked = if value == mode { " checked" } else { "" }
                )
            };
            format!(
                r#"<form method="post" action="machines/{id}/access" data-async data-then="reload" data-done="Saved" class="pchoice">{a}{b}{c}</form>"#,
                id = escape(&machine.id),
                a = choice(0, "open to every member"),
                b = choice(1, "needs permission"),
                c = choice(2, "needs training"),
            )
        } else {
            format!(
                "<small>{}</small>",
                ["open to every member", "needs permission", "needs training"][mode as usize]
            )
        };
        rows.push((machine.kind, format!(
            r#"<tr><td><b>{name}</b></td><td><small>{groups}</small></td><td>{toggle}</td><td><small>{who}</small></td></tr>"#,
            name = escape(&machine.name),
            groups = if in_groups.is_empty() {
                "—".to_owned()
            } else {
                in_groups.join(", ")
            },
            who = if !admin {
                String::new()
            } else if !*closed {
                "every member".to_owned()
            } else if who.is_empty() {
                "nobody yet".to_owned()
            } else {
                who.join(", ")
            },
        )));
    }
    // A table per type, in the order of the kinds; the doors last.
    let table = |head: &str, body: &str| {
        format!(
            r#"<div class="table-wrap"><table><thead><tr><th>{head}</th><th>Groups</th><th>Access</th><th>Who may use it</th></tr></thead><tbody>{body}</tbody></table></div>"#
        )
    };
    let mut kinds: Vec<maker_connect_protocol::MachineKind> =
        rows.iter().map(|(k, _)| *k).collect();
    kinds.sort_by_key(|k| k.label());
    kinds.dedup();
    let mut per_type = String::new();
    for kind in kinds {
        let body: String = rows
            .iter()
            .filter(|(k, _)| *k == kind)
            .map(|(_, row)| row.as_str())
            .collect();
        per_type += &format!("<h4>{}</h4>{}", plural(kind), table(kind.label(), &body));
    }
    let doors = door_rows(&boards, &groups, &members, admin);
    if !doors.is_empty() {
        per_type += &format!(
            r#"<h4>Doors</h4><div class="table-wrap"><table><thead><tr><th>Lock</th><th>Groups</th><th>Access</th><th>Who may open it</th></tr></thead><tbody>{doors}</tbody></table></div>"#
        );
    }
    let machines_html = format!(
        r#"<section class="card"><h3>Machines</h3><p class="muted">A new machine needs permission, for everyone: owners and admins manage it, but use it only with permission like anyone else. Whoever adds a machine gets it. Open a machine to let every member use it. A lock has no use, operate or training: who has it may open it; owners and admins always may.</p>{}</section>"#,
        if per_type.is_empty() {
            r#"<p class="muted">No machines yet.</p>"#.to_owned()
        } else {
            per_type
        }
    );
    Ok(Parts {
        matrix,
        groups: groups_html,
        machines: machines_html,
    })
}

/// What a group holds, said short: "2 machines, 1 lock".
fn holds(g: &crate::access::Group) -> String {
    let count = |n: usize, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
    match (g.machines.len(), g.locks.len()) {
        (m, 0) => count(m, "machine"),
        (0, l) => count(l, "lock"),
        (m, l) => format!("{}, {}", count(m, "machine"), count(l, "lock")),
    }
}

/// A kind's heading: its label, more than one.
fn plural(kind: maker_connect_protocol::MachineKind) -> String {
    use maker_connect_protocol::MachineKind;
    match kind {
        MachineKind::Other => "Other machines".to_owned(),
        MachineKind::Cnc => "CNC machines".to_owned(),
        MachineKind::Cameras => "Cameras".to_owned(),
        kind => format!("{}s", kind.label()),
    }
}

fn board_name(boards: &[crate::store::Machine], id: &str) -> String {
    boards
        .iter()
        .find(|b| b.id == id)
        .map_or_else(String::new, |b| b.name.clone())
}

/// Every lock in use of the space's door controllers: (board, lock from 0, its name).
fn locks_in_use(
    boards: &[crate::store::Machine],
) -> impl Iterator<Item = (&crate::store::Machine, u32, String)> {
    boards.iter().flat_map(|b| {
        let count = b.details.as_ref().and_then(|d| d.lock_count).unwrap_or(0);
        (0..count)
            .filter(|n| !b.locks_off.contains(n))
            .map(move |n| (b, n, crate::access_page::lock_name(b, n)))
    })
}

/// The Doors rows: each lock in use, its groups, open to every member or needs permission, and
/// who may open it.
fn door_rows(
    boards: &[crate::store::Machine],
    groups: &[crate::access::Group],
    members: &[crate::access::Member],
    admin: bool,
) -> String {
    locks_in_use(boards)
        .map(|(board, n, name)| {
            let holding: Vec<&crate::access::Group> = groups
                .iter()
                .filter(|g| g.locks.iter().any(|(id, l, _)| id == &board.id && *l == n))
                .collect();
            let open = board.locks_open.contains(&n);
            let toggle = if admin {
                let choice = |value: u8, text: &str| {
                    format!(
                        r#"<label><input type="radio" name="open" value="{value}"{checked} onchange="this.form.requestSubmit()"> {text}</label>"#,
                        checked = if (value == 1) == open { " checked" } else { "" }
                    )
                };
                format!(
                    r#"<form method="post" action="permissions/locks" data-async data-then="reload" data-done="Saved" class="pchoice"><input type="hidden" name="machine" value="{id}"><input type="hidden" name="lock" value="{n}">{a}{b}</form>"#,
                    id = escape(&board.id),
                    a = choice(1, "open to every member"),
                    b = choice(0, "needs permission"),
                )
            } else {
                format!(
                    "<small>{}</small>",
                    if open { "open to every member" } else { "needs permission" }
                )
            };
            let now = crate::store::now();
            let who: Vec<String> = members
                .iter()
                .filter(|m| {
                    holding.iter().any(|g| {
                        g.grants.iter().any(|gr| {
                            gr.user_id == m.user_id && gr.expires_at.is_none_or(|t| t > now)
                        })
                    })
                })
                .map(|m| escape(&m.display_name))
                .collect();
            format!(
                r#"<tr><td><b>{name}</b><br><small class="muted">{board}</small></td><td><small>{groups}</small></td><td>{toggle}</td><td><small>{who}</small></td></tr>"#,
                name = escape(&name),
                board = escape(&board.name),
                groups = if holding.is_empty() {
                    "—".to_owned()
                } else {
                    holding.iter().map(|g| escape(&g.name)).collect::<Vec<_>>().join(", ")
                },
                who = if !admin {
                    String::new()
                } else if open {
                    "every member".to_owned()
                } else if who.is_empty() {
                    "owners and admins only".to_owned()
                } else {
                    format!("{}; owners and admins", who.join(", "))
                },
            )
        })
        .collect()
}

#[derive(Deserialize)]
struct GroupLockForm {
    /// "board id:lock from 0".
    lock: String,
}

/// `POST /permissions/groups/{group}/locks`: a lock into a group.
async fn group_lock(
    access: Access,
    State(store): State<Store>,
    Path(group): Path<i64>,
    Form(form): Form<GroupLockForm>,
) -> Response {
    let Some((machine, lock)) = form
        .lock
        .rsplit_once(':')
        .and_then(|(m, l)| Some((m.to_owned(), l.parse::<u32>().ok()?)))
    else {
        return (StatusCode::BAD_REQUEST, "no such lock").into_response();
    };
    lock_in_group(&access, &store, group, &machine, lock, true).await
}

/// `POST /permissions/groups/{group}/locks/{machine}/{lock}/remove`.
async fn group_lock_out(
    access: Access,
    State(store): State<Store>,
    Path((group, machine, lock)): Path<(i64, String, u32)>,
) -> Response {
    lock_in_group(&access, &store, group, &machine, lock, false).await
}

async fn lock_in_group(
    access: &Access,
    store: &Store,
    group: i64,
    machine: &str,
    lock: u32,
    member: bool,
) -> Response {
    match store
        .set_group_lock(access.space, group, machine, lock, member)
        .await
    {
        Ok(true) => {
            let name = store
                .group_name(access.space, group)
                .await
                .ok()
                .flatten()
                .unwrap_or_default();
            let what = lock_label(store, access.space, machine, lock).await;
            let action = if member {
                "put a lock in the group"
            } else {
                "took a lock out of the group"
            };
            let _ = store.audit(access, action, &name, &what).await;
            StatusCode::NO_CONTENT.into_response()
        }
        Ok(false) => (StatusCode::NOT_FOUND, "no such group or lock").into_response(),
        Err(error) => failed(error),
    }
}

/// "Locker 1 · Door controller 4B28", for the audit log.
async fn lock_label(store: &Store, space: i64, machine: &str, lock: u32) -> String {
    let boards = store.door_controllers(space).await.unwrap_or_default();
    boards.iter().find(|b| b.id == machine).map_or_else(
        || format!("lock {}", lock + 1),
        |b| format!("{} · {}", crate::access_page::lock_name(b, lock), b.name),
    )
}

#[derive(Deserialize)]
struct LockOpenForm {
    machine: String,
    lock: u32,
    open: u8,
}

/// `POST /permissions/locks`: a lock open to every member, or needing permission.
async fn lock_open(
    access: Access,
    State(store): State<Store>,
    Form(form): Form<LockOpenForm>,
) -> Response {
    let open = form.open == 1;
    match store
        .set_lock_open(access.space, &form.machine, form.lock, open)
        .await
    {
        Ok(true) => {
            let what = lock_label(&store, access.space, &form.machine, form.lock).await;
            let how = if open {
                "open to every member"
            } else {
                "needs permission"
            };
            let _ = store
                .audit(&access, "changed who may open", &what, how)
                .await;
            StatusCode::NO_CONTENT.into_response()
        }
        Ok(false) => (StatusCode::NOT_FOUND, "no such door controller").into_response(),
        Err(error) => failed(error),
    }
}

#[derive(Deserialize)]
struct AccessForm {
    induction: Option<String>,
}

async fn machine_access(
    access: Access,
    State(store): State<Store>,
    Path(machine): Path<String>,
    Form(form): Form<AccessForm>,
) -> Response {
    // "1": needs permission; "2": needs training; "0" (or nothing): open to every member.
    let mode = match form.induction.as_deref() {
        Some("1") => 1,
        Some("2") => 2,
        _ => 0,
    };
    match store.set_access_mode(access.space, &machine, mode).await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => (StatusCode::NOT_FOUND, "no such machine").into_response(),
        Err(error) => failed(error),
    }
}

#[derive(Deserialize)]
struct GrantForm {
    user: i64,
    level: String,
    /// `2026-12-31`: the grant ends at the end of that day (UTC); empty: no end.
    until: Option<String>,
}

async fn grant(
    access: Access,
    State(store): State<Store>,
    Path(machine): Path<String>,
    Form(form): Form<GrantForm>,
) -> Response {
    let (level, until) = match grant_terms(&form.level, form.until.as_deref()) {
        Ok(terms) => terms,
        Err(response) => return *response,
    };
    if store
        .role_of(form.user, access.space)
        .await
        .ok()
        .flatten()
        .is_none()
    {
        return (StatusCode::BAD_REQUEST, "not a member of this space").into_response();
    }
    match store
        .set_grant(
            access.space,
            &machine,
            form.user,
            level,
            access.user_id,
            until,
        )
        .await
    {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => failed(error),
    }
}

/// What a permission gives (use or operate) and until when (the end of that day).
fn grant_terms(level: &str, until: Option<&str>) -> Result<(Level, Option<i64>), Box<Response>> {
    let Some(level) = Level::parse(level).filter(|l| matches!(l, Level::Use | Level::Operate))
    else {
        return Err(Box::new(
            (StatusCode::BAD_REQUEST, "use or operate").into_response(),
        ));
    };
    let until = match until.map(str::trim).filter(|d| !d.is_empty()) {
        None => None,
        Some(date) => match end_of_day(date) {
            Some(at) => Some(at),
            None => {
                return Err(Box::new(
                    (StatusCode::BAD_REQUEST, "a date as 2026-12-31").into_response(),
                ));
            }
        },
    };
    Ok((level, until))
}

/// The end of a day (`2026-12-31`, UTC), as Unix seconds.
pub(crate) fn end_of_day(date: &str) -> Option<i64> {
    let mut parts = date.split('-');
    let (y, m, d): (i64, i64, i64) = (
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    );
    if parts.next().is_some()
        || !(1..=12).contains(&m)
        || !(1..=31).contains(&d)
        || !(1970..=9999).contains(&y)
    {
        return None;
    }
    // Days since 1970-01-01 (Howard Hinnant's days_from_civil).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + 86_399)
}

async fn ungrant(
    access: Access,
    State(store): State<Store>,
    Path((machine, user)): Path<(String, i64)>,
) -> Response {
    match store.remove_grant(access.space, &machine, user).await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => (StatusCode::NOT_FOUND, "no such permission").into_response(),
        Err(error) => failed(error),
    }
}

// ---- machine groups ------------------------------------------------------------------------

#[derive(Deserialize)]
struct AskForm {
    /// `operate`: to move, heat and send G-code too; else `use`.
    #[serde(default)]
    level: Option<String>,
}

/// Someone asks the staff for permission (or a training) on a machine they may not use, or to
/// operate one they may only use (ui.md, Ask for permission).
async fn ask(
    access: Access,
    State(store): State<Store>,
    Path(machine): Path<String>,
    Form(form): Form<AskForm>,
) -> Response {
    let level = match form.level.as_deref() {
        None | Some("use") => Level::Use,
        Some("operate") => Level::Operate,
        Some(_) => return (StatusCode::BAD_REQUEST, "use or operate").into_response(),
    };
    let grants = match store.grants_of(&access).await {
        Ok(grants) => grants,
        Err(error) => return failed(error),
    };
    let may = store.lock().unwrap().may(&access, &machine, level, &grants);
    match may {
        None => return (StatusCode::NOT_FOUND, "no such machine").into_response(),
        Some(true) => {
            return (
                StatusCode::CONFLICT,
                format!("you may {} it already", level.as_str()),
            )
                .into_response();
        }
        Some(false) => {}
    }
    match store
        .ask_permission(access.space, access.user_id, &machine, level)
        .await
    {
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => failed(error),
    }
}

/// The staff answer a request: `give` (what was asked, on that machine) or `decline`.
async fn answer(
    access: Access,
    State(store): State<Store>,
    Path((id, answer)): Path<(i64, String)>,
) -> Response {
    let give = match answer.as_str() {
        "give" => true,
        "decline" => false,
        _ => return (StatusCode::NOT_FOUND, "give or decline").into_response(),
    };
    if access.role == Role::Host {
        let asked = store.requests(access.space).await;
        if let Some(r) = asked.ok().and_then(|a| a.into_iter().find(|r| r.id == id))
            && let Err(r) = host_bound(&access, r.user_id, false)
        {
            return *r;
        }
    }
    let answered = store
        .answer_request(access.space, id, give, access.user_id)
        .await;
    match answered {
        Ok(Some(r)) => {
            let what = match (r.level, r.training) {
                (Level::Operate, _) => "operate",
                (_, true) => "a training",
                _ => "permission",
            };
            let _ = store
                .audit(
                    &access,
                    if give {
                        "gave what was asked for on"
                    } else {
                        "declined what was asked for on"
                    },
                    &r.machine,
                    &format!("{}: {what}", r.who),
                )
                .await;
            StatusCode::NO_CONTENT.into_response()
        }
        Ok(None) => (StatusCode::NOT_FOUND, "no such request").into_response(),
        Err(error) => failed(error),
    }
}

#[derive(Deserialize)]
struct TickForm {
    /// "1": ticked; else not.
    on: String,
    /// `use` or `operate`: switched from the matrix; none: what they had, else operate.
    level: Option<String>,
}

/// A tick in the matrix: someone may use a group (with "use", or as they had it), or not.
/// Answers the level they have now.
async fn tick(
    access: Access,
    State(store): State<Store>,
    Path((group, user)): Path<(i64, i64)>,
    Form(form): Form<TickForm>,
) -> Response {
    if let Err(r) = host_bound(&access, user, form.level.as_deref() == Some("manage")) {
        return *r;
    }
    let Ok(Some(name)) = store.group_name(access.space, group).await else {
        return (StatusCode::NOT_FOUND, "no such group").into_response();
    };
    if store
        .role_of(user, access.space)
        .await
        .ok()
        .flatten()
        .is_none_or(|r| r == Role::Guest)
    {
        return (
            StatusCode::BAD_REQUEST,
            "guests look only: make them a member first",
        )
            .into_response();
    }
    let (who, _) = store.names_for_log(access.space, Some(user), None).await;
    let had = store
        .groups(access.space)
        .await
        .ok()
        .and_then(|gs| gs.into_iter().find(|g| g.id == group))
        .and_then(|g| g.grants.into_iter().find(|gr| gr.user_id == user));
    // A tick means they may use the machines fully (operate); "use" (jobs only) is chosen.
    let asked = form
        .level
        .as_deref()
        .and_then(Level::parse)
        .filter(|l| matches!(l, Level::Use | Level::Operate));
    let done = if form.on == "1" {
        match (had, asked) {
            (Some(gr), None) => Ok(Some(gr.level)),
            (had, asked) => {
                let level = asked.unwrap_or(Level::Operate);
                let until = had.and_then(|g| g.expires_at);
                let set = store
                    .set_group_grant(access.space, group, user, level, access.user_id, until)
                    .await;
                set.map(|()| Some(level))
            }
        }
    } else {
        let removed = store.remove_group_grant(access.space, group, user).await;
        removed.map(|_| None)
    };
    let done = match done {
        Ok(None) => {
            let _ = store
                .audit(&access, "took permission away on the group", &name, &who)
                .await;
            Ok(String::new())
        }
        Ok(Some(level)) => {
            let _ = store
                .audit(
                    &access,
                    "gave permission on the group",
                    &name,
                    &format!("{who} · {}", level.as_str()),
                )
                .await;
            Ok(level.as_str().to_owned())
        }
        Err(error) => Err(error),
    };
    match done {
        Ok(level) => level.into_response(),
        Err(error) => failed(error),
    }
}

/// Someone's permissions at once, from the window in Members: every group and every machine
/// that needs permission; ticked (`on`) is given with its level and end, unticked taken away.
async fn set_permissions(
    access: Access,
    State(store): State<Store>,
    Path(user): Path<i64>,
    Form(form): Form<Vec<(String, String)>>,
) -> Response {
    let get = |key: &str| form.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str());
    // A grant's note (an induction given, say): trimmed, at most 200 characters; empty: none.
    let note = |on: &str| -> String {
        get(&format!("note:{on}"))
            .unwrap_or("")
            .trim()
            .chars()
            .take(200)
            .collect()
    };
    let beyond = form
        .iter()
        .any(|(k, v)| k == "named" || (k.starts_with("level:") && v == "manage"));
    if let Err(r) = host_bound(&access, user, beyond) {
        return *r;
    }
    let ticked: Vec<&str> = form
        .iter()
        .filter(|(k, _)| k == "on")
        .map(|(_, v)| v.as_str())
        .collect();
    if store
        .role_of(user, access.space)
        .await
        .ok()
        .flatten()
        .is_none_or(|r| r == Role::Guest)
    {
        return (
            StatusCode::BAD_REQUEST,
            "guests look only: make them a member first",
        )
            .into_response();
    }
    let groups = match store.groups(access.space).await {
        Ok(groups) => groups,
        Err(error) => return failed(error),
    };
    let machines = match store.machines(access.space).await {
        Ok(machines) => machines,
        Err(error) => return failed(error),
    };
    // The machines that need permission.
    let closed: Vec<(String, String)> = machines
        .iter()
        .filter(|m| m.induction_required)
        .map(|m| (m.id.clone(), m.name.clone()))
        .collect();
    // What is given and taken, in order; a refused date stops there, and what came before it is
    // saved still (as each change was saved by itself before).
    let mut given = Vec::new();
    let mut on_groups = Vec::new();
    let mut on_machines = Vec::new();
    let mut refused = None;
    'form: {
        for g in groups {
            let on = format!("g:{}", g.id);
            if ticked.contains(&on.as_str()) {
                let (level, until) = match grant_terms(
                    get(&format!("level:{on}")).unwrap_or("use"),
                    get(&format!("until:{on}")),
                ) {
                    Ok(t) => t,
                    Err(r) => {
                        refused = Some(r);
                        break 'form;
                    }
                };
                on_groups.push((g.id, Some((level, until, note(&on)))));
                given.push(format!("{} · {}", g.name, level.as_str()));
            } else {
                on_groups.push((g.id, None));
            }
        }
        for (machine, name) in closed {
            let on = format!("m:{machine}");
            if ticked.contains(&on.as_str()) {
                let (level, until) = match grant_terms(
                    get(&format!("level:{on}")).unwrap_or("use"),
                    get(&format!("until:{on}")),
                ) {
                    Ok(t) => t,
                    Err(r) => {
                        refused = Some(r);
                        break 'form;
                    }
                };
                on_machines.push((machine, Some((level, until, note(&on)))));
                given.push(format!("{name} · {}", level.as_str()));
            } else {
                on_machines.push((machine, None));
            }
        }
    }
    // The damaging actions by name, per machine of the space: what is ticked of what it can be given.
    let mut named = Vec::new();
    for machine in &machines {
        let mut ticked: Actions = 0;
        for (bit, _) in named_for(machine) {
            let value = format!("{bit}:{}", machine.id);
            if form.iter().any(|(k, v)| k == "named" && *v == value) {
                ticked |= bit;
                given.push(format!("{} · {}", machine.name, actions::name(bit)));
            }
        }
        named.push((machine.id.clone(), ticked));
    }
    // A host leaves what was given by name as it is (they could not have given it).
    if access.role == Role::Host {
        named.clear();
    }
    let saved = store
        .set_permissions(
            access.space,
            user,
            access.user_id,
            &on_groups,
            &on_machines,
            &named,
        )
        .await;
    let result = match (saved, refused) {
        (Err(error), _) => Err(error),
        (Ok(()), Some(refused)) => Ok(Err(refused)),
        (Ok(()), None) => Ok(Ok(given)),
    };
    match result {
        Ok(Ok(given)) => {
            let (who, _) = store.names_for_log(access.space, Some(user), None).await;
            let _ = store
                .audit(
                    &access,
                    "set the permissions of",
                    &who,
                    &if given.is_empty() {
                        "only the open machines".to_owned()
                    } else {
                        given.join(", ")
                    },
                )
                .await;
            StatusCode::NO_CONTENT.into_response()
        }
        Ok(Err(response)) => *response,
        Err(error) => failed(error),
    }
}

#[derive(Deserialize)]
struct PermissionForm {
    /// `g:<group id>` or `m:<machine id>`.
    on: String,
    level: String,
    until: Option<String>,
}

/// Gives a member permission on a group or a machine, or changes it: from the Members tab.
async fn give_permission(
    access: Access,
    State(store): State<Store>,
    Path(user): Path<i64>,
    Form(form): Form<PermissionForm>,
) -> Response {
    if let Err(r) = host_bound(&access, user, form.level == "manage") {
        return *r;
    }
    let (level, until) = match grant_terms(&form.level, form.until.as_deref()) {
        Ok(terms) => terms,
        Err(response) => return *response,
    };
    if store
        .role_of(user, access.space)
        .await
        .ok()
        .flatten()
        .is_none_or(|r| r == Role::Guest)
    {
        return (
            StatusCode::BAD_REQUEST,
            "guests look only: make them a member first",
        )
            .into_response();
    }
    let (who, _) = store.names_for_log(access.space, Some(user), None).await;
    let until_text = until
        .map(|t| format!(" until {}", day(t)))
        .unwrap_or_default();
    let done = if let Some(group) = form
        .on
        .strip_prefix("g:")
        .and_then(|g| g.parse::<i64>().ok())
    {
        let Ok(Some(name)) = store.group_name(access.space, group).await else {
            return (StatusCode::NOT_FOUND, "no such group").into_response();
        };
        store
            .set_group_grant(access.space, group, user, level, access.user_id, until)
            .await
            .map(|()| ("gave permission on the group", name))
    } else if let Some(machine) = form.on.strip_prefix("m:") {
        let found = store.machine(access.space, machine).await;
        let Ok(Some(m)) = found else {
            return (StatusCode::NOT_FOUND, "no such machine").into_response();
        };
        store
            .set_grant(access.space, machine, user, level, access.user_id, until)
            .await
            .map(|()| ("gave permission on", m.name))
    } else {
        return (StatusCode::BAD_REQUEST, "a group or a machine").into_response();
    };
    match done {
        Ok((action, target)) => {
            let _ = store
                .audit(
                    &access,
                    action,
                    &target,
                    &format!("{who} · {}{until_text}", level.as_str()),
                )
                .await;
            StatusCode::NO_CONTENT.into_response()
        }
        Err(error) => failed(error),
    }
}

#[derive(Deserialize)]
struct GroupForm {
    name: String,
    /// fdm, laser or label: start with all the space's machines of that kind.
    kind: Option<String>,
}

async fn new_group(
    access: Access,
    State(store): State<Store>,
    Form(form): Form<GroupForm>,
) -> Response {
    let name: String = form.name.trim().chars().take(60).collect();
    if name.is_empty() {
        return (StatusCode::BAD_REQUEST, "a name").into_response();
    }
    let kind = form
        .kind
        .as_deref()
        .filter(|k| matches!(*k, "all" | "fdm" | "laser" | "label"));
    let made = store.create_group(access.space, &name, kind).await;
    match made {
        Ok(_) => {
            let filled = match kind {
                Some("all") => "with all machines",
                Some("fdm") => "with all 3D printers",
                Some("laser") => "with all lasers",
                Some("label") => "with all label printers",
                _ => "",
            };
            let _ = store
                .audit(&access, "made the machine group", &name, filled)
                .await;
            StatusCode::NO_CONTENT.into_response()
        }
        Err(error) => failed(error),
    }
}

#[derive(Deserialize)]
struct ApprovalForm {
    /// The checkbox: present when ticked.
    on: Option<String>,
}

/// Jobs need approval, per group (docs/notes/hub-extras.md, item 5).
async fn group_approval(
    access: Access,
    State(store): State<Store>,
    Path(group): Path<i64>,
    Form(form): Form<ApprovalForm>,
) -> Response {
    let on = form.on.is_some();
    let name = store
        .group_name(access.space, group)
        .await
        .ok()
        .flatten()
        .unwrap_or_default();
    match store.set_group_approval(access.space, group, on).await {
        Ok(true) => {
            let what = if on {
                "made jobs need approval in the machine group"
            } else {
                "let jobs start without approval in the machine group"
            };
            let _ = store.audit(&access, what, &name, "").await;
            StatusCode::NO_CONTENT.into_response()
        }
        Ok(false) => (StatusCode::NOT_FOUND, "no such group").into_response(),
        Err(error) => failed(error),
    }
}

#[derive(Deserialize)]
struct HoursForm {
    /// Hours per week per member; empty: no limit.
    #[serde(default)]
    hours: String,
}

/// Hours per week per member, per group (crate::quota, item 6).
async fn group_hours(
    access: Access,
    State(store): State<Store>,
    Path(group): Path<i64>,
    Form(form): Form<HoursForm>,
) -> Response {
    let text = form.hours.trim().replace(',', ".");
    let hours = if text.is_empty() {
        None
    } else {
        match text.parse::<f64>() {
            Ok(h) if h.is_finite() && h > 0.0 && h <= 168.0 => Some(h),
            _ => {
                return (
                    StatusCode::BAD_REQUEST,
                    "hours per week: a number from more than 0 to 168, or empty for no limit",
                )
                    .into_response();
            }
        }
    };
    let name = store
        .group_name(access.space, group)
        .await
        .ok()
        .flatten()
        .unwrap_or_default();
    match crate::quota::set_group_hours(&store, access.space, group, hours).await {
        Ok(true) => {
            let what = match hours {
                Some(h) => format!("set {h} hours per week per member in the machine group"),
                None => "took the hours per week away in the machine group".to_owned(),
            };
            let _ = store.audit(&access, &what, &name, "").await;
            StatusCode::NO_CONTENT.into_response()
        }
        Ok(false) => (StatusCode::NOT_FOUND, "no such group").into_response(),
        Err(error) => failed(error),
    }
}

async fn remove_group(
    access: Access,
    State(store): State<Store>,
    Path(group): Path<i64>,
) -> Response {
    let name = store
        .group_name(access.space, group)
        .await
        .ok()
        .flatten()
        .unwrap_or_default();
    let removed = store.remove_group(access.space, group).await;
    match removed {
        Ok(true) => {
            let _ = store
                .audit(&access, "removed the machine group", &name, "")
                .await;
            StatusCode::NO_CONTENT.into_response()
        }
        Ok(false) => (StatusCode::NOT_FOUND, "no such group").into_response(),
        Err(error) => failed(error),
    }
}

#[derive(Deserialize)]
struct GroupMachineForm {
    machine: String,
}

async fn group_machine(
    access: Access,
    State(store): State<Store>,
    Path(group): Path<i64>,
    Form(form): Form<GroupMachineForm>,
) -> Response {
    let set = match store
        .set_group_machine(access.space, group, &form.machine, true)
        .await
    {
        Ok(true) => Ok(Some(
            store
                .group_name(access.space, group)
                .await
                .ok()
                .flatten()
                .unwrap_or_default(),
        )),
        Ok(false) => Ok(None),
        Err(error) => Err(error),
    };
    match set {
        Ok(Some(name)) => {
            let (_, machine) = store
                .names_for_log(access.space, None, Some(&form.machine))
                .await;
            let _ = store
                .audit(&access, "put a machine in the group", &name, &machine)
                .await;
            StatusCode::NO_CONTENT.into_response()
        }
        Ok(None) => (StatusCode::NOT_FOUND, "no such group or machine").into_response(),
        Err(error) => failed(error),
    }
}

async fn group_machine_out(
    access: Access,
    State(store): State<Store>,
    Path((group, machine)): Path<(i64, String)>,
) -> Response {
    let set = match store
        .set_group_machine(access.space, group, &machine, false)
        .await
    {
        Ok(true) => Ok(Some(
            store
                .group_name(access.space, group)
                .await
                .ok()
                .flatten()
                .unwrap_or_default(),
        )),
        Ok(false) => Ok(None),
        Err(error) => Err(error),
    };
    match set {
        Ok(Some(name)) => {
            let (_, machine) = store
                .names_for_log(access.space, None, Some(&machine))
                .await;
            let _ = store
                .audit(&access, "took a machine out of the group", &name, &machine)
                .await;
            StatusCode::NO_CONTENT.into_response()
        }
        Ok(None) => (StatusCode::NOT_FOUND, "no such group or machine").into_response(),
        Err(error) => failed(error),
    }
}

async fn group_grant(
    access: Access,
    State(store): State<Store>,
    Path(group): Path<i64>,
    Form(form): Form<GrantForm>,
) -> Response {
    if let Err(r) = host_bound(&access, form.user, form.level == "manage") {
        return *r;
    }
    let (level, until) = match grant_terms(&form.level, form.until.as_deref()) {
        Ok(terms) => terms,
        Err(response) => return *response,
    };
    if !matches!(store.group_name(access.space, group).await, Ok(Some(_))) {
        return (StatusCode::NOT_FOUND, "no such group").into_response();
    }
    if store
        .role_of(form.user, access.space)
        .await
        .ok()
        .flatten()
        .is_none()
    {
        return (StatusCode::BAD_REQUEST, "not a member of this space").into_response();
    }
    let set = match store
        .set_group_grant(access.space, group, form.user, level, access.user_id, until)
        .await
    {
        Ok(()) => Ok(store
            .group_name(access.space, group)
            .await
            .ok()
            .flatten()
            .unwrap_or_default()),
        Err(error) => Err(error),
    };
    match set {
        Ok(name) => {
            let (who, _) = store
                .names_for_log(access.space, Some(form.user), None)
                .await;
            let until = until
                .map(|t| format!(" until {}", day(t)))
                .unwrap_or_default();
            let _ = store
                .audit(
                    &access,
                    "gave permission on the group",
                    &name,
                    &format!("{who} · {}{until}", level.as_str()),
                )
                .await;
            StatusCode::NO_CONTENT.into_response()
        }
        Err(error) => failed(error),
    }
}

async fn group_ungrant(
    access: Access,
    State(store): State<Store>,
    Path((group, user)): Path<(i64, i64)>,
) -> Response {
    if let Err(r) = host_bound(&access, user, false) {
        return *r;
    }
    if !matches!(store.group_name(access.space, group).await, Ok(Some(_))) {
        return (StatusCode::NOT_FOUND, "no such group").into_response();
    }
    let removed = match store.remove_group_grant(access.space, group, user).await {
        Ok(true) => Ok(Some(
            store
                .group_name(access.space, group)
                .await
                .ok()
                .flatten()
                .unwrap_or_default(),
        )),
        Ok(false) => Ok(None),
        Err(error) => Err(error),
    };
    match removed {
        Ok(Some(name)) => {
            let (who, _) = store.names_for_log(access.space, Some(user), None).await;
            let _ = store
                .audit(&access, "took permission away on the group", &name, &who)
                .await;
            StatusCode::NO_CONTENT.into_response()
        }
        Ok(None) => (StatusCode::NOT_FOUND, "no such permission").into_response(),
        Err(error) => failed(error),
    }
}
