//! The principals and grants the suites register: rights on rows come from
//! the shared scope, and rights on a branch carry the lifecycle rights they
//! go with there, never the rows'.

use worth_query_host::{Ability, EntityId, Grant, GrantTarget, Home, Rights, ScopeKey, MAIN};

use super::{Cad, SCOPE};

/// Registers principal `name` holding `abilities` on the shared scope's
/// rows and on the main branch itself, with the branch lifecycle rights
/// they go with there: a reader may enter and fork `MAIN`, a writer may
/// also commit to it. Rights on the branch never stand in for the rows'.
pub fn principal(home: &Home<Cad>, name: &str, abilities: &[Ability]) -> EntityId {
    let who = home
        .governance()
        .register_principal(name.as_bytes())
        .expect("registers");
    grant(home, (name, who), abilities, GrantTarget::Scope(SCOPE));
    grant(
        home,
        (&format!("{name}@main"), who),
        abilities,
        GrantTarget::Branch(MAIN),
    );
    who
}

/// The rights a grant of `abilities` on `target` holds: on a branch, with
/// the lifecycle rights they go with there ([`on_branch`]).
pub fn rights_on(target: GrantTarget, abilities: &[Ability]) -> Rights {
    match target {
        GrantTarget::Branch(_) => Rights::of(&on_branch(abilities)),
        GrantTarget::Scope(_) | GrantTarget::Entity(_) => Rights::of(abilities),
    }
}

/// `abilities` with the branch lifecycle rights they go with on a branch:
/// anyone granted on it may enter it, a reader may also fork it, and a
/// writer may also commit to it.
fn on_branch(abilities: &[Ability]) -> Vec<Ability> {
    let mut held = abilities.to_vec();
    held.push(Ability::Enter);
    if abilities.contains(&Ability::Read) {
        held.push(Ability::Fork);
    }
    if abilities.contains(&Ability::Write) {
        held.push(Ability::Commit);
    }
    held
}

/// Registers `name` able to enter `MAIN` and nothing more: it holds no
/// right on any row.
pub fn entrant<P>(home: &Home<P>, name: &str) -> EntityId {
    let who = home
        .governance()
        .register_principal(name.as_bytes())
        .expect("registers");
    grant(
        home,
        (&format!("{name}@main"), who),
        &[],
        GrantTarget::Branch(MAIN),
    );
    who
}

/// Grants `who` `abilities` on `target` under the grant id `label`; on a
/// branch, with the lifecycle rights they go with there ([`on_branch`]).
pub fn grant<P>(
    home: &Home<P>,
    (label, who): (&str, EntityId),
    abilities: &[Ability],
    target: GrantTarget,
) {
    let governance = home.governance();
    let id = governance.grant_id(label.as_bytes());
    let grant = Grant::allow(id, who, rights_on(target, abilities), target);
    governance.grant(&grant).expect("grants");
}

pub const EDITOR: &[Ability] = &[Ability::Read, Ability::ReadSensitive, Ability::Write];
/// An editor who may also merge into and delete the branches it holds.
pub const OWNER: &[Ability] = &[
    Ability::Read,
    Ability::ReadSensitive,
    Ability::Write,
    Ability::Merge,
    Ability::Delete,
];
/// The partitions besides `SCOPE` the editor of [`editor_home`](super::editor_home) also
/// edits; every other principal is granted `SCOPE` alone.
pub const EDITED_ELSEWHERE: [ScopeKey; 2] = [ScopeKey::new(1), ScopeKey::new(2)];
pub const VIEWER: &[Ability] = &[Ability::Read];
