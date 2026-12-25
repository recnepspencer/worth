//! Real directed movement, settlement and publication observations.
mod trace;

use super::fixture::{clock, config, principal, LABEL, NODE, NOTE, SCORE};
use worth_authz::{Ability, FieldPolicy, Grant, GrantTarget, Rights};
use worth_home::Home;
use worth_id::{EntityId, ScopeKey};
use worth_relational::{AspectDecl, Schema, MAIN};
use worth_value::Value;

pub(super) const WHO: EntityId = principal(81);
pub(super) fn schema() -> Schema {
    Schema::builder()
        .program_name("directed")
        .naming(worth_relational::NamingScheme::new(super::fixture::NAMES))
        .table(NODE)
        .aspect(AspectDecl::field(LABEL, NODE, FieldPolicy::Open))
        .aspect(AspectDecl::field(NOTE, NODE, FieldPolicy::Open))
        .aspect(AspectDecl::counter(SCORE, NODE, 0, 100))
        .build()
        .unwrap()
}

pub(super) fn seed(home: &Home) -> EntityId {
    home.act(MAIN, |tx| {
        tx.set_principal(WHO, true)?;
        let rights = Rights::of(&[
            Ability::Read,
            Ability::ReadSensitive,
            Ability::Write,
            Ability::Enter,
            Ability::Commit,
        ]);
        tx.grant(&Grant::allow(
            principal(82),
            WHO,
            rights,
            GrantTarget::Branch(MAIN),
        ))?;
        tx.grant(&Grant::allow(
            principal(83),
            WHO,
            rights,
            GrantTarget::Scope(ScopeKey::DEFAULT),
        ))?;
        Ok(())
    })
    .unwrap();
    home.act(MAIN, |tx| {
        let row = tx.create(NODE, 0, ScopeKey::DEFAULT)?;
        tx.put(row, LABEL, vec![Value::Int(2)])?;
        tx.put(row, NOTE, vec![Value::Int(0)])?;
        Ok(row)
    })
    .unwrap()
    .0
}

pub(super) fn vectors() -> Vec<i64> {
    include_str!("../../../../proofs/lean/merge_candidate/MergeCandidate.lean")
        .lines()
        .find_map(|s| s.strip_prefix("def revertVectors : List Nat := ["))
        .unwrap()
        .trim_end_matches(']')
        .split(", ")
        .map(|x| x.parse().unwrap())
        .collect()
}
mod settlement;
