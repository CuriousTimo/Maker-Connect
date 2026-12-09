//! The cameras of a space (docs/archive/plans/cameras.md, "Step 2, the module `cameras`"): one table on
//! Postgres (`migrations/`), every query in the space's transaction ([`Work`]). The password is kept
//! as the machines' tokens are (plain, owner 2026-11-16); it is never sent back in a page and never
//! logged.

use crate::Store;
use crate::access::{Access, Level, Role};
use crate::store::pg::Bypass;
use crate::store::{Legacy, Work, now};

/// A camera as stored. `machine_id` empty: a room camera, seen with a `device.view` grant on it.
#[derive(Debug, Clone)]
pub struct Camera {
    pub id: i64,
    pub space_id: i64,
    pub name: String,
    pub source: String,
    pub url: String,
    pub username: Option<String>,
    pub password: Option<String>,
    pub machine_id: Option<String>,
    pub created_at: i64,
    /// An agent camera's own fingerprint (`source` = `agent`); `None` for a network camera.
    pub fingerprint: Option<String>,
    /// When the newest still of an agent camera arrived.
    pub snapshot_at: Option<i64>,
    /// A network camera's sub stream, read for small views (#136); `None`: the main address.
    pub sub_url: Option<String>,
}

/// What a form gives: the password `None` keeps the one stored.
pub struct CameraForm {
    pub name: String,
    pub url: String,
    pub username: Option<String>,
    pub password: Option<String>,
    pub machine_id: Option<String>,
    pub sub_url: Option<String>,
}

const COLUMNS: &str = "id, space_id, name, source, url, username, password, machine_id,
     unix_seconds(created_at), fingerprint, unix_seconds(snapshot_at), sub_url";

type Row = (
    i64,
    i64,
    String,
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    i64,
    Option<String>,
    Option<i64>,
    Option<String>,
);

fn camera(
    (
        id,
        space_id,
        name,
        source,
        url,
        username,
        password,
        machine_id,
        created_at,
        fingerprint,
        snapshot_at,
        sub_url,
    ): Row,
) -> Camera {
    Camera {
        id,
        space_id,
        name,
        source,
        url,
        username,
        password,
        machine_id,
        created_at,
        fingerprint,
        snapshot_at,
        sub_url,
    }
}

impl Work {
    /// The space's cameras, by name.
    pub async fn cameras(&mut self) -> sqlx::Result<Vec<Camera>> {
        let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM cameras WHERE space_id = $1 ORDER BY name COLLATE \"C\", id"
        )))
        .bind(self.space)
        .fetch_all(self.c())
        .await?;
        Ok(rows.into_iter().map(camera).collect())
    }

    pub async fn camera(&mut self, id: i64) -> sqlx::Result<Option<Camera>> {
        let row: Option<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM cameras WHERE space_id = $1 AND id = $2"
        )))
        .bind(self.space)
        .bind(id)
        .fetch_optional(self.c())
        .await?;
        Ok(row.map(camera))
    }

    pub async fn add_camera(&mut self, form: &CameraForm) -> sqlx::Result<i64> {
        sqlx::query_scalar(
            "INSERT INTO cameras (space_id, name, url, username, password, machine_id, created_at, sub_url)
             VALUES ($1, $2, $3, $4, $5, $6, at_unix($7), $8) RETURNING id",
        )
        .bind(self.space)
        .bind(&form.name)
        .bind(&form.url)
        .bind(&form.username)
        .bind(&form.password)
        .bind(&form.machine_id)
        .bind(now())
        .bind(&form.sub_url)
        .fetch_one(self.c())
        .await
    }

    /// Changes a camera; `false` when it is not in the space.
    pub async fn change_camera(&mut self, id: i64, form: &CameraForm) -> sqlx::Result<bool> {
        let changed = sqlx::query(
            "UPDATE cameras SET name = $3, url = $4, username = $5,
                 password = COALESCE($6, password), machine_id = $7, sub_url = $8
             WHERE space_id = $1 AND id = $2",
        )
        .bind(self.space)
        .bind(id)
        .bind(&form.name)
        .bind(&form.url)
        .bind(&form.username)
        .bind(&form.password)
        .bind(&form.machine_id)
        .bind(&form.sub_url)
        .execute(self.c())
        .await?
        .rows_affected();
        Ok(changed > 0)
    }

    /// A USB camera of an agent registers: one camera per `(space, fingerprint)`, a new token each
    /// time. Returns its id.
    pub async fn register_agent_camera(
        &mut self,
        fingerprint: &str,
        name: &str,
        token: &str,
        registration: &str,
    ) -> sqlx::Result<i64> {
        sqlx::query_scalar(
            "INSERT INTO cameras (space_id, name, source, url, created_at, fingerprint, token,
                 registration)
             VALUES ($1, $2, 'agent', '', at_unix($3), $4, $5, $6)
             ON CONFLICT (space_id, fingerprint) WHERE fingerprint IS NOT NULL
             DO UPDATE SET token = EXCLUDED.token, registration = EXCLUDED.registration
             RETURNING id",
        )
        .bind(self.space)
        .bind(name)
        .bind(now())
        .bind(fingerprint)
        .bind(token)
        .bind(registration)
        .fetch_one(self.c())
        .await
    }

    /// What the admin sets on an agent camera: its name and what it watches. `false` when it is not
    /// an agent camera of the space.
    pub async fn change_agent_camera(
        &mut self,
        id: i64,
        name: &str,
        machine_id: Option<&str>,
    ) -> sqlx::Result<bool> {
        let changed = sqlx::query(
            "UPDATE cameras SET name = $3, machine_id = $4
             WHERE space_id = $1 AND id = $2 AND source = 'agent'",
        )
        .bind(self.space)
        .bind(id)
        .bind(name)
        .bind(machine_id)
        .execute(self.c())
        .await?
        .rows_affected();
        Ok(changed > 0)
    }

    /// Who holds `device.view` on a camera by a grant (OQ-17 (b)).
    pub async fn camera_viewers(&mut self, id: i64) -> sqlx::Result<Vec<i64>> {
        sqlx::query_scalar(
            "SELECT user_id FROM action_grants WHERE space_id = $1 AND camera_id = $2
                 AND actions & $3 <> 0 AND (expires_at IS NULL OR expires_at > now())",
        )
        .bind(self.space)
        .bind(id)
        .bind(crate::access::actions::DEVICE_VIEW)
        .fetch_all(self.c())
        .await
    }

    /// Gives (`on`) or takes away `device.view` on a camera of the space for a person; `false` when
    /// the camera is not in the space.
    pub async fn set_camera_viewer(
        &mut self,
        id: i64,
        user: i64,
        on: bool,
        by: i64,
    ) -> sqlx::Result<bool> {
        if self.camera(id).await?.is_none() {
            return Ok(false);
        }
        if on {
            sqlx::query(
                "INSERT INTO action_grants (space_id, camera_id, user_id, actions, granted_by, granted_at)
                 VALUES ($1, $2, $3, $4, $5, now())
                 ON CONFLICT (camera_id, user_id) WHERE camera_id IS NOT NULL
                 DO UPDATE SET actions = excluded.actions, granted_by = excluded.granted_by,
                     granted_at = excluded.granted_at, expires_at = NULL",
            )
            .bind(self.space)
            .bind(id)
            .bind(user)
            .bind(crate::access::actions::DEVICE_VIEW)
            .bind(by)
            .execute(self.c())
            .await?;
        } else {
            sqlx::query(
                "DELETE FROM action_grants WHERE space_id = $1 AND camera_id = $2 AND user_id = $3",
            )
            .bind(self.space)
            .bind(id)
            .bind(user)
            .execute(self.c())
            .await?;
        }
        Ok(true)
    }

    /// Keeps a still an agent camera sent as its newest; the bytes as they came.
    pub async fn keep_snapshot(&mut self, id: i64, jpeg: &[u8]) -> sqlx::Result<()> {
        sqlx::query(
            "INSERT INTO camera_snapshots (camera_id, space_id, jpeg) VALUES ($2, $1, $3)
             ON CONFLICT (camera_id) DO UPDATE SET jpeg = EXCLUDED.jpeg",
        )
        .bind(self.space)
        .bind(id)
        .bind(jpeg)
        .execute(self.c())
        .await?;
        sqlx::query("UPDATE cameras SET snapshot_at = at_unix($3) WHERE space_id = $1 AND id = $2")
            .bind(self.space)
            .bind(id)
            .bind(now())
            .execute(self.c())
            .await?;
        Ok(())
    }

    /// The newest still of a camera, as it was sent.
    pub async fn snapshot(&mut self, id: i64) -> sqlx::Result<Option<Vec<u8>>> {
        sqlx::query_scalar(
            "SELECT jpeg FROM camera_snapshots WHERE space_id = $1 AND camera_id = $2",
        )
        .bind(self.space)
        .bind(id)
        .fetch_optional(self.c())
        .await
    }

    /// Removes a camera; `false` when it is not in the space.
    pub async fn remove_camera(&mut self, id: i64) -> sqlx::Result<bool> {
        let removed = sqlx::query("DELETE FROM cameras WHERE space_id = $1 AND id = $2")
            .bind(self.space)
            .bind(id)
            .execute(self.c())
            .await?
            .rows_affected();
        Ok(removed > 0)
    }
}

impl Store {
    /// A space's cameras, by name ([`Work::cameras`]).
    pub async fn cameras(&self, space: i64) -> sqlx::Result<Vec<Camera>> {
        crate::stock::in_space!(self, space, |w| w.cameras()).await
    }

    /// The camera a token belongs to, with the space and the fingerprint it registered with: what
    /// `PUT /c/snapshot` is checked against.
    pub(crate) async fn camera_by_token(
        &self,
        token: &str,
    ) -> sqlx::Result<Option<(i64, i64, Option<String>)>> {
        sqlx::query_as("SELECT id, space_id, fingerprint FROM cameras WHERE token = $1")
            .bind(token)
            .fetch_optional(self.pg().admin(Bypass::Secret))
            .await
    }
}

impl Legacy {
    /// Whether `access` may watch this camera (owner, 2026-11-16): a machine camera whoever
    /// may see the machine; a room camera (or one whose machine is gone) an admin or owner, and
    /// whoever holds `device.view` on it by a grant (OQ-17 (b), owner 2026-12-09). `grants`: the
    /// space's machines and camera grants ([`crate::Store::grants_for`], View).
    pub fn may_view_camera(
        &self,
        access: &Access,
        camera: &Camera,
        grants: &crate::access::Grants,
    ) -> bool {
        if camera.space_id != access.space {
            return false;
        }
        match &camera.machine_id {
            Some(machine) => match self.may(access, machine, Level::View, grants) {
                Some(may) => may,
                None => access.role >= Role::Admin,
            },
            None => access.role >= Role::Admin || grants.sees_camera(camera.id),
        }
    }

    /// The cameras on a machine that `access` may watch, of the space's `cameras`: for its page's
    /// Camera tab.
    pub fn machine_cameras(
        &self,
        access: &Access,
        machine: &str,
        grants: &crate::access::Grants,
        cameras: Vec<Camera>,
    ) -> Vec<Camera> {
        cameras
            .into_iter()
            .filter(|c| c.machine_id.as_deref() == Some(machine))
            .filter(|c| self.may_view_camera(access, c, grants))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn access(space: i64, role: Role) -> Access {
        Access {
            user_id: 1,
            actor: "test".to_owned(),
            space,
            role,
            token_id: None,
            session_id: None,
            instance_admin: false,
        }
    }

    fn form(name: &str, machine: Option<&str>) -> CameraForm {
        CameraForm {
            name: name.to_owned(),
            url: "rtsp://192.0.2.10:554/stream".to_owned(),
            username: Some("admin".to_owned()),
            password: Some("secret".to_owned()),
            machine_id: machine.map(str::to_owned),
            sub_url: None,
        }
    }

    /// Stored, changed (an empty password keeps the old one), removed; another space sees nothing.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_camera_is_of_its_space(pool: sqlx::PgPool) {
        let store = crate::store::Store::for_test(&pool).await;
        let space = store.default_space().await.unwrap().0;
        let other = {
            let owner = store.create_user("olga", "Olga", "x", false).await.unwrap();
            store
                .create_organisation("Fablab", "Werkplaats", owner)
                .await
                .unwrap()
                .1
        };
        let mut w = store.work(space).await.unwrap();
        let id = w.add_camera(&form("Hall", None)).await.unwrap();
        w.commit(&store).await.unwrap();
        assert_eq!(store.cameras(space).await.unwrap().len(), 1);
        let mut o = store.work(other).await.unwrap();
        assert!(o.cameras().await.unwrap().is_empty());
        assert!(o.camera(id).await.unwrap().is_none());
        assert!(!o.change_camera(id, &form("x", None)).await.unwrap());
        assert!(!o.set_camera_viewer(id, 1, true, 1).await.unwrap());
        assert!(!o.remove_camera(id).await.unwrap());
        o.commit(&store).await.unwrap();
        let mut w = store.work(space).await.unwrap();
        let mut f = form("Hall 2", None);
        f.password = None;
        assert!(w.change_camera(id, &f).await.unwrap());
        let c = w.camera(id).await.unwrap().unwrap();
        assert_eq!(c.name, "Hall 2");
        assert_eq!(c.password.as_deref(), Some("secret"));
        assert_eq!(c.source, "rtsp");
        assert!(w.remove_camera(id).await.unwrap());
        assert!(w.cameras().await.unwrap().is_empty());
        w.commit(&store).await.unwrap();
    }

    /// A sub stream (#136): stored with the camera, changed, and cleared by an empty field.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn a_sub_stream_is_kept_with_its_camera(pool: sqlx::PgPool) {
        let store = crate::Store::for_test(&pool).await;
        let (space, _) = store.default_space().await.unwrap();
        let mut w = store.work(space).await.unwrap();
        let mut f = form("Hall", None);
        f.sub_url = Some("rtsp://192.0.2.10:554/sub".to_owned());
        let id = w.add_camera(&f).await.unwrap();
        let sub = |c: Camera| c.sub_url;
        assert_eq!(sub(w.camera(id).await.unwrap().unwrap()), f.sub_url);
        f.sub_url = Some("rtsp://192.0.2.10:554/102".to_owned());
        assert!(w.change_camera(id, &f).await.unwrap());
        assert_eq!(sub(w.camera(id).await.unwrap().unwrap()), f.sub_url);
        f.sub_url = None;
        assert!(w.change_camera(id, &f).await.unwrap());
        assert_eq!(sub(w.camera(id).await.unwrap().unwrap()), None);
        w.commit(&store).await.unwrap();
    }

    /// Who may watch (owner, 2026-11-16; room cameras by grant, OQ-17 (b) 2026-12-09), per role and
    /// kind of camera.
    #[sqlx::test(migrator = "crate::store::pg::MIGRATOR")]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn who_may_watch(pool: sqlx::PgPool) {
        let store = crate::store::Store::for_test(&pool).await;
        let space = store.default_space().await.unwrap().0;
        let mk3s = crate::profiles::find("prusa/mk3s").unwrap();
        let open = store.add_virtual(space, mk3s).await.unwrap();
        let inducted = store.add_virtual(space, mk3s).await.unwrap();
        let removed = store.add_virtual(space, mk3s).await.unwrap();
        store
            .set_induction_required(space, &inducted, true)
            .await
            .unwrap();
        // The person of `access` (user 1), an owner: rights come from a membership (device_access);
        // each role below is capped from it.
        let owner = store.create_user("olga", "Olga", "x", false).await.unwrap();
        assert_eq!(owner, 1);
        store.set_membership(owner, space, "owner").await.unwrap();
        let mut w = store.work(space).await.unwrap();
        let mut ids = Vec::new();
        for (name, machine) in [
            ("a", Some(open.as_str())),
            ("b", Some(inducted.as_str())),
            ("c", Some(removed.as_str())),
            ("d", None),
            ("e", None),
        ] {
            ids.push(w.add_camera(&form(name, machine)).await.unwrap());
        }
        let [on_open, on_inducted, gone, room_admin, room_member] = ids[..] else {
            unreachable!()
        };
        // device.view on room camera e, given and taken: the grant is what counts.
        assert!(
            w.set_camera_viewer(room_member, owner, true, owner)
                .await
                .unwrap()
        );
        assert!(
            w.set_camera_viewer(room_admin, owner, true, owner)
                .await
                .unwrap()
        );
        assert!(
            w.set_camera_viewer(room_admin, owner, false, owner)
                .await
                .unwrap()
        );
        assert_eq!(w.camera_viewers(room_member).await.unwrap(), [owner]);
        assert!(w.camera_viewers(room_admin).await.unwrap().is_empty());
        let mut cameras = std::collections::HashMap::new();
        w.commit(&store).await.unwrap();
        let grants = store
            .grants_for(&access(space, Role::Owner), Level::View)
            .await
            .unwrap();
        let elsewhere = store
            .grants_for(&access(space + 1, Role::Owner), Level::View)
            .await
            .unwrap();
        // Its machine removed: the camera stays, watching nothing (its key clears).
        assert!(store.remove_machine(space, &removed).await.unwrap());
        let mut w = store.work(space).await.unwrap();
        for id in &ids {
            cameras.insert(*id, w.camera(*id).await.unwrap().unwrap());
        }
        w.commit(&store).await.unwrap();
        assert_eq!(cameras[&gone].machine_id, None);
        let all = store.cameras(space).await.unwrap();
        let s = store.lock().unwrap();
        let may =
            |role: Role, id: i64| s.may_view_camera(&access(space, role), &cameras[&id], &grants);
        for role in Role::ALL {
            // Whoever may see the machine (a guest has View), with or without induction.
            assert!(may(role, on_open), "{role:?}");
            assert!(may(role, on_inducted), "{role:?}");
            // A camera whose machine is gone: a room camera, no grant: admins and owners.
            assert_eq!(may(role, gone), role >= Role::Admin, "{role:?}");
            assert_eq!(may(role, room_admin), role >= Role::Admin, "{role:?}");
            // With a device.view grant on it, every role.
            assert!(may(role, room_member), "{role:?}");
        }
        // Another space sees none of them.
        assert!(!s.may_view_camera(
            &access(space + 1, Role::Owner),
            &cameras[&on_open],
            &elsewhere
        ));
        assert_eq!(
            s.machine_cameras(&access(space, Role::Guest), &open, &grants, all)
                .len(),
            1
        );
    }

    /// OQ-17 (b): the migration makes a device.view grant on each room camera for every person below
    /// admin whose role reached its view_role (space or organisation role, the higher); a camera on a
    /// machine gets none; then view_role goes.
    #[sqlx::test(migrations = false)]
    #[cfg_attr(
        not(feature = "pg-tests"),
        ignore = "needs Postgres: the pg-tests feature"
    )]
    async fn room_camera_roles_become_grants(pool: sqlx::PgPool) {
        const BEFORE: i64 = 20261208003000;
        let migrator = &*crate::store::pg::MIGRATOR;
        migrator.run_to(BEFORE, &pool).await.unwrap();
        // Users 1-5: owner, admin, member, guest, organisation member (guest in the space).
        sqlx::raw_sql(
            "INSERT INTO users (id, name, display_name, created_at)
                 SELECT n, 'u' || n, 'U' || n, now() FROM generate_series(1, 5) n;
             INSERT INTO memberships (user_id, space_id, role, created_at) VALUES
                 (1, 1, 'owner', now()), (2, 1, 'admin', now()), (3, 1, 'member', now()),
                 (4, 1, 'guest', now()), (5, 1, 'guest', now());
             INSERT INTO org_memberships (user_id, organisation_id, role, created_at) VALUES (5, 1, 'member', now());
             INSERT INTO machines (id, space_id, name, kind, agent_version, token, registered_at, link)
                 VALUES ('m', 1, 'M', '\"fdm\"', '0.1.0', 'tm', now(), 'virtual');
             INSERT INTO cameras (id, space_id, name, url, machine_id, view_role, created_at) VALUES
                 (1, 1, 'guests', 'rtsp://x', NULL, 'guest', now()),
                 (2, 1, 'members', 'rtsp://x', NULL, 'member', now()),
                 (3, 1, 'admins', 'rtsp://x', NULL, 'admin', now()),
                 (4, 1, 'on m', 'rtsp://x', 'm', 'guest', now());",
        )
        .execute(&pool)
        .await
        .unwrap();
        migrator.run(&pool).await.unwrap();
        let grants: Vec<(i64, i64, i64)> = sqlx::query_as(
            "SELECT camera_id, user_id, actions FROM action_grants WHERE camera_id IS NOT NULL
             ORDER BY camera_id, user_id",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(
            grants,
            [(1, 3, 1), (1, 4, 1), (1, 5, 1), (2, 3, 1), (2, 5, 1)]
        );
        let column: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM information_schema.columns WHERE table_name = 'cameras' AND column_name = 'view_role'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(column, 0, "view_role is gone");
    }
}
