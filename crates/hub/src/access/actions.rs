//! The actions registry (docs/design/authz.md#actions, decisions/20261119-actions-and-presets.md): each
//! action a fixed bit of one `bigint`, so an action set is one number (OQ-27: one bigint). Device actions
//! are held per person per device (`device_access`); area actions follow the role. A route that needs no
//! action names a [`Gate`].

use super::{Level, Role};

/// A set of actions: one bit each.
pub type Actions = i64;

// Device actions (authz.md, "Device actions").
pub const DEVICE_VIEW: Actions = 1 << 0;
pub const DEVICE_MOVE: Actions = 1 << 1;
pub const DEVICE_HEAT: Actions = 1 << 2;
pub const DEVICE_GCODE: Actions = 1 << 3;
pub const DEVICE_MANAGE: Actions = 1 << 4;
pub const DEVICE_FIRMWARE: Actions = 1 << 5;
pub const JOB_START: Actions = 1 << 6;
pub const JOB_CONTROL: Actions = 1 << 7;
pub const MC_LASER_START: Actions = 1 << 8;

// Area actions (authz.md, "Area actions"; labels and door access not named: OQ-14, OQ-10).
pub const ORGANISATION_MANAGE: Actions = 1 << 16;
pub const SPACE_MANAGE: Actions = 1 << 17;
pub const SPACE_MEMBERS_VIEW: Actions = 1 << 18;
pub const SPACE_MEMBERS_MANAGE: Actions = 1 << 19;
pub const TOKENS_MANAGE: Actions = 1 << 20;
pub const AUDIT_VIEW: Actions = 1 << 21;
pub const GRANTS_VIEW: Actions = 1 << 22;
pub const GRANTS_MANAGE: Actions = 1 << 23;
pub const DEVICES_MANAGE: Actions = 1 << 24;
pub const FILES_VIEW: Actions = 1 << 25;
pub const FILES_MANAGE: Actions = 1 << 26;
pub const QUEUE_VIEW: Actions = 1 << 27;
pub const QUEUE_MANAGE: Actions = 1 << 28;
pub const FARM_VIEW: Actions = 1 << 29;
pub const FARM_USE: Actions = 1 << 30;
pub const FARM_MANAGE: Actions = 1 << 31;
pub const STOCK_VIEW: Actions = 1 << 32;
pub const STOCK_USE: Actions = 1 << 33;
pub const STOCK_MANAGE: Actions = 1 << 34;
pub const CAMERAS_MANAGE: Actions = 1 << 35;

/// Every action by its registry name.
pub const NAMES: &[(Actions, &str)] = &[
    (DEVICE_VIEW, "device.view"),
    (DEVICE_MOVE, "device.move"),
    (DEVICE_HEAT, "device.heat"),
    (DEVICE_GCODE, "device.gcode"),
    (DEVICE_MANAGE, "device.manage"),
    (DEVICE_FIRMWARE, "device.firmware"),
    (JOB_START, "job.start"),
    (JOB_CONTROL, "job.control"),
    (MC_LASER_START, "mc.laser.start"),
    (ORGANISATION_MANAGE, "organisation.manage"),
    (SPACE_MANAGE, "space.manage"),
    (SPACE_MEMBERS_VIEW, "space.members.view"),
    (SPACE_MEMBERS_MANAGE, "space.members.manage"),
    (TOKENS_MANAGE, "tokens.manage"),
    (AUDIT_VIEW, "audit.view"),
    (GRANTS_VIEW, "grants.view"),
    (GRANTS_MANAGE, "grants.manage"),
    (DEVICES_MANAGE, "devices.manage"),
    (FILES_VIEW, "files.view"),
    (FILES_MANAGE, "files.manage"),
    (QUEUE_VIEW, "queue.view"),
    (QUEUE_MANAGE, "queue.manage"),
    (FARM_VIEW, "farm.view"),
    (FARM_USE, "farm.use"),
    (FARM_MANAGE, "farm.manage"),
    (STOCK_VIEW, "stock.view"),
    (STOCK_USE, "stock.use"),
    (STOCK_MANAGE, "stock.manage"),
    (CAMERAS_MANAGE, "cameras.manage"),
];

pub fn name(action: Actions) -> &'static str {
    NAMES
        .iter()
        .find(|(a, _)| *a == action)
        .map_or("?", |(_, n)| n)
}

/// What lets a caller through a route that needs no action (authz.md, "Gates").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    Public,
    Session,
    SpaceMember,
    InstanceAdmin,
}

/// The device presets (authz.md, "Presets"). The damaging actions are never in one.
pub const VIEW: Actions = DEVICE_VIEW;
pub const USE: Actions = VIEW | JOB_START | JOB_CONTROL;
pub const OPERATE: Actions = USE | DEVICE_MOVE | DEVICE_HEAT;
pub const MANAGE: Actions = OPERATE | DEVICE_MANAGE;
/// The damaging actions (#314): granted by name to a person on a device, never by a preset or a role
/// (decisions/20261118-damaging-actions-by-grant.md: "Being owner is not having had the laser course").
pub const DAMAGING: Actions = DEVICE_GCODE | MC_LASER_START | DEVICE_FIRMWARE;

/// A level as a device action set: its preset (a stored grant's Manage is Operate, as before).
pub const fn level_actions(level: Level) -> Actions {
    match level {
        Level::View => VIEW,
        Level::Use => USE,
        Level::Operate | Level::Manage => OPERATE,
    }
}

/// A grant's actions as the level the UI shows (the highest preset it holds): the way back from
/// [`level_actions`] for what the Space page and the times read of an `action_grants` row.
pub const fn grant_level(actions: Actions) -> Level {
    if actions & OPERATE == OPERATE {
        Level::Operate
    } else if actions & USE == USE {
        Level::Use
    } else {
        Level::View
    }
}

/// The area actions a role holds in a space of kind `makerspace` (authz.md's role table). Area rights per
/// space are not built yet, so these are every space's. `organisation.manage` is not here: it comes from
/// an organisation role only.
pub const fn role_areas(role: Role) -> Actions {
    const GUEST: Actions = FILES_VIEW | QUEUE_VIEW | FARM_VIEW | STOCK_VIEW;
    const MEMBER: Actions =
        GUEST | SPACE_MEMBERS_VIEW | FILES_MANAGE | QUEUE_MANAGE | FARM_USE | STOCK_USE;
    const ADMIN: Actions = MEMBER
        | SPACE_MANAGE
        | SPACE_MEMBERS_MANAGE
        | TOKENS_MANAGE
        | AUDIT_VIEW
        | GRANTS_VIEW
        | GRANTS_MANAGE
        | DEVICES_MANAGE
        | FARM_MANAGE
        | STOCK_MANAGE
        | CAMERAS_MANAGE;
    match role {
        Role::Guest => GUEST,
        Role::Member => MEMBER,
        // A host: a member's, the queue's every item (crate::queue's staff) and grants bounded as
        // crate::permissions_page::host_bound has it; never a `.manage` beyond those.
        Role::Host => MEMBER | GRANTS_VIEW | GRANTS_MANAGE,
        Role::Admin | Role::Owner => ADMIN,
    }
}

/// The lowest role holding an area action ([`role_areas`]). `organisation.manage` is held by no space
/// role: its route lets an admin through, and the handler asks for the organisation role (authz.md).
pub fn lowest_role(action: Actions) -> Role {
    let mut roles = Role::ALL;
    roles.reverse();
    roles
        .into_iter()
        .find(|r| role_areas(*r) & action == action)
        .unwrap_or(Role::Admin)
}

/// The device actions a level's named gate wants (`Need::Machine`): Manage only `device.manage`, as
/// [`crate::store::Legacy::may`] has it.
pub const fn level_wanted(level: Level) -> Actions {
    match level {
        Level::Manage => DEVICE_MANAGE,
        level => level_actions(level),
    }
}

/// The most a caller acting with `role` may hold on a device: what an API token with that role reaches
/// (token scopes are not built yet; a token acts with a role, at most its maker's). A damaging action
/// reaches as far as its grant by name.
pub const fn role_device_cap(role: Role) -> Actions {
    match role {
        Role::Guest => VIEW,
        Role::Member | Role::Host => OPERATE | DAMAGING,
        Role::Admin | Role::Owner => MANAGE | DAMAGING,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_action_has_its_own_bit_below_63() {
        let mut all: Actions = 0;
        for (bit, name) in NAMES {
            assert_eq!(bit.count_ones(), 1, "{name}");
            assert!(bit.trailing_zeros() < 63, "{name}");
            assert_eq!(all & bit, 0, "{name} twice");
            all |= bit;
        }
        assert_eq!(NAMES.len(), 9 + 20);
    }

    #[test]
    fn presets_grow_and_hold_no_damaging_action() {
        assert_eq!(USE & VIEW, VIEW);
        assert_eq!(OPERATE & USE, USE);
        assert_eq!(MANAGE & OPERATE, OPERATE);
        for preset in [VIEW, USE, OPERATE, MANAGE] {
            assert_eq!(preset & DAMAGING, 0);
        }
        for level in [Level::View, Level::Use, Level::Operate, Level::Manage] {
            assert_eq!(level_actions(level) & DAMAGING, 0);
        }
        for role in Role::ALL {
            assert_eq!(role_areas(role) & ORGANISATION_MANAGE, 0);
        }
        for level in [Level::View, Level::Use, Level::Operate] {
            assert_eq!(grant_level(level_actions(level)), level);
        }
        assert!(role_areas(Role::Guest) & FILES_MANAGE == 0);
        assert!(role_areas(Role::Member) & SPACE_MANAGE == 0);
        // A host never holds space.manage, space.members.manage, tokens.manage or another .manage.
        let host = role_areas(Role::Host);
        assert_eq!(
            host & !role_areas(Role::Member),
            GRANTS_VIEW | GRANTS_MANAGE
        );
        assert_eq!(role_device_cap(Role::Host), role_device_cap(Role::Member));
        assert_eq!(lowest_role(GRANTS_MANAGE), Role::Host);
        assert_eq!(lowest_role(SPACE_MEMBERS_MANAGE), Role::Admin);
    }
}
