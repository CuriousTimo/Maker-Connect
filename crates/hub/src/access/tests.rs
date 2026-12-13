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
    let old = include_str!("../../tests/rules-before-actions.txt");
    // Routes made after #313 have no "before": #315's host label, #318's statistics, #150's
    // settings backups, #213's cancelling of objects, #126's Spoolman API, #138's camera status.
    let rules: Vec<_> = RULES
        .iter()
        .filter(|(_, path, ..)| {
            ![
                "/space/host-label",
                // #335
                "/spaces/{uid}/spaceapi.json",
                "/space/spaceapi",
                "/space/open",
                "/instance/tracking",
                // #316 step 2: what an e-paper tag shows
                "/space/displays/shows",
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
                // #6
                "/prepare/label",
                // #308
                "/prepare/fonts/{file}",
                // OQ-17 (b)
                "/cameras/{id}/viewers",
                // #6 step 5
                "/api/v1/label-designs",
                "/api/v1/label-designs/{id}",
                // part 16, step 4
                "/machines/{id}/meter-log/start",
                "/machines/{id}/meter-log/stop",
                // part 16, step 6
                "/machines/{id}/waveform",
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
    assert!(page.contains(r#"<a href="/space/permissions" aria-current="page">Permissions</a>"#));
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
    // The last owner stays one (OQ-39, owner 2026-12-09: authz/LAST_OWNER).
    let lower_olga = "scope=organisation&role=admin";
    let (status, body) = w.post(&olga, "/space/members/1/role", lower_olga).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(body.contains("authz/LAST_OWNER"), "{body}");
    let (status, body) = w
        .post(&olga, "/space/members/1/remove", "scope=organisation")
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(
        body.contains("authz/LAST_OWNER"),
        "the last owner can't leave: {body}"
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
    // Nobody lowers their own role, also with another owner.
    let (status, body) = w.post(&olga, "/space/members/1/role", lower_olga).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(body.contains("authz/OWN_ROLE"), "{body}");
    let (status, body) = w
        .post(
            &mia,
            "/space/members/3/role",
            "scope=organisation&role=guest",
        )
        .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "a member changes no roles: {body}"
    );
    // Another owner may (not above them).
    assert_eq!(
        w.post(&adam, "/space/members/1/role", lower_olga).await.0,
        StatusCode::NO_CONTENT,
        "now there is another"
    );
    // An admin neither changes nor removes someone above them.
    let (status, body) = w
        .post(&olga, &format!("/space/members/{adam_id}/role"), lower_olga)
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(body.contains("authz/ROLE_ABOVE_OWN"), "{body}");
    let (status, body) = w
        .post(
            &olga,
            &format!("/space/members/{adam_id}/remove"),
            "scope=organisation",
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(body.contains("authz/ROLE_ABOVE_OWN"), "{body}");
    assert_eq!(
        w.post(&gus, &format!("/space/members/{adam_id}/remove"), "")
            .await
            .0,
        StatusCode::FORBIDDEN,
        "a guest removes nobody"
    );
}

/// OQ-17 (b) (owner 2026-12-09): a room camera is seen with a device.view grant on it, set by an admin
/// in Space; admins and owners see it always; a member sets none.
#[cfg(feature = "cameras")]
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_room_camera_is_seen_by_grant(pool: sqlx::PgPool) {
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
    let (_, gus) = w.person("gus", Some((org, Role::Guest)), None).await;
    let (mia_id, mia) = w.person("mia", Some((org, Role::Member)), None).await;
    let (_, hans) = w.person("hans", None, Some((space, Role::Host))).await;
    let (_, adam) = w.person("adam", Some((org, Role::Admin)), None).await;
    assert_eq!(
        w.post(
            &adam,
            "/cameras",
            "name=Hall&url=rtsp%3A%2F%2F192.0.2.1%2Fs"
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    let id = w.store.cameras(space).await.unwrap()[0].id;
    let sees = async |cookie: &str| w.get(cookie, "/cameras").await.1.contains("<b>Hall</b>");
    for (who, cookie, sees_it) in [
        ("gus", &gus, false),
        ("mia", &mia, false),
        ("hans", &hans, false),
        ("adam", &adam, true),
    ] {
        assert_eq!(sees(cookie).await, sees_it, "{who} before");
    }
    let viewers = format!("/cameras/{id}/viewers");
    assert_eq!(
        w.post(&mia, &viewers, &format!("user={mia_id}")).await.0,
        StatusCode::FORBIDDEN,
        "a member gives no grant"
    );
    assert_eq!(
        w.post(&adam, &viewers, &format!("user={mia_id}")).await.0,
        StatusCode::NO_CONTENT
    );
    for (who, cookie, sees_it) in [
        ("gus", &gus, false),
        ("mia", &mia, true),
        ("hans", &hans, false),
        ("adam", &adam, true),
    ] {
        assert_eq!(sees(cookie).await, sees_it, "{who} after");
    }
    assert_eq!(w.post(&adam, &viewers, "").await.0, StatusCode::NO_CONTENT);
    assert!(!sees(&mia).await, "taken away");
}

/// OQ-30 (owner 2026-12-09): a change with the cookie must come from this site, whatever the role;
/// from this site it goes through as the role allows.
#[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
#[cfg_attr(
    not(feature = "pg-tests"),
    ignore = "needs Postgres: the pg-tests feature"
)]
async fn a_cookie_change_comes_from_this_site(pool: sqlx::PgPool) {
    let w = World::new(&pool).await;
    let (org, _) = {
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
    let rename = |cookie: &str, origin: &'static str| {
        HttpRequest::post("/api/projects")
            .header("cookie", cookie)
            .header("host", "hub.local")
            .header("origin", origin)
            .header("content-type", "application/json")
            .body(Body::from(r#"{"name": "P"}"#))
            .unwrap()
    };
    for (name, role, allowed) in [
        ("gus", Role::Guest, false),
        ("mia", Role::Member, true),
        ("adam", Role::Admin, true),
        ("otto", Role::Owner, true),
    ] {
        let (_, cookie) = w.person(name, Some((org, role)), None).await;
        let (status, body) = w.send(rename(&cookie, "https://evil.example")).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{name} from another site");
        assert!(body.contains("another site"), "{name}: {body}");
        let (status, _) = w.send(rename(&cookie, "http://hub.local")).await;
        assert_eq!(
            status.is_success(),
            allowed,
            "{name} from this site: {status}"
        );
    }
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
    // OQ-30 (owner 2026-12-09): a token is no cookie, so another site's Origin does not matter.
    let (status, _) = w
        .send(
            HttpRequest::post("/api/projects")
                .header("authorization", format!("Bearer {token}"))
                .header("host", "hub.local")
                .header("origin", "https://evil.example")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"name": "Elsewhere"}"#))
                .unwrap(),
        )
        .await;
    assert!(status.is_success(), "a token from another site: {status}");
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
            text == include_str!("../../tests/routes.txt"),
            "the routes differ from tests/routes.txt"
        );
    }
}
