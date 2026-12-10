//! Deny invariance under the declared purpose: a purpose is the caller's
//! own declaration, so declaring none, one or another can never lift a
//! deny. Over a purpose-bound twin of the simulated world, every decision
//! is taken for no purpose and for each of two, through the complete and
//! the early-exit paths, and the decisions an explicit deny settles must be
//! the same for all three.
//!
//! Sensitivity: the twin binds every deny to one of the two purposes and
//! never leaves one unbound, so each explicit deny decided for no purpose
//! is one an authorizer letting the purpose filter denies would have lifted
//! (an audience acting for no purpose matches no bound grant). [`check`]
//! counts those witnesses, and the simulation requires some per seed.

use dst_court::Rng;
use worth_authz::{
    Ability, Audience, Authorizer, Decision, DenialReason, FactReader, Grant, GrantEffect,
    GrantParts, PurposeId,
};

use super::facts::{at, principal, row, Honest, World, ENTITIES, PRINCIPALS};
use super::restriction::{purpose, PURPOSES};
use super::{rights, Sim, BRANCH};

const ACTING: [Option<PurposeId>; 3] = [None, Some(PURPOSES[0]), Some(PURPOSES[1])];

/// Checks every principal's row and branch decisions in the purpose-bound
/// twin of `sim`'s world; returns how many explicit denies were decided for
/// no purpose.
pub fn check(sim: &Sim, rng: &mut Rng) -> usize {
    let twin = purpose_bound(&sim.world, rng);
    let honest = Honest(&twin);
    let readers: [(&str, &dyn FactReader); 2] = [("complete", &twin), ("early-exit", &honest)];
    let policy = sim.policy();
    let mut witnesses = 0;
    for p in 0..PRINCIPALS {
        let who = principal(p);
        for (name, reader) in readers {
            let authorizer = Authorizer::new(reader, &policy);
            let accesses = ACTING.map(|acting| {
                authorizer.access(Audience::new(who, BRANCH, at(sim.now)).with_purpose(acting))
            });
            let [Ok(none), Ok(first), Ok(second)] = &accesses else {
                let refusals = accesses.each_ref().map(|access| access.as_ref().err());
                assert!(
                    refusals.iter().all(|refusal| *refusal == refusals[0]),
                    "{name}: the purpose changed whether {who:?} has access: {refusals:?}"
                );
                continue;
            };
            for e in 0..ENTITIES {
                let (r, needed) = (row(e), rights(rng));
                let decided = [none, first, second].map(|access| access.decide(r, needed));
                witnesses += same_denies(&decided, || {
                    format!("{name}: {who:?} on {r:?} needing {needed:?}")
                });
            }
            for ability in [Ability::Read, Ability::Write] {
                let decided =
                    [none, first, second].map(|access| Ok(access.check_branch(ability, BRANCH)));
                same_denies(&decided, || {
                    format!("{name}: {who:?} {ability:?} on the branch")
                });
            }
        }
    }
    witnesses
}

/// Asserts that when an explicit deny settles one of the three decisions
/// (for no purpose, then each purpose), it settles every other one that is
/// decided at all; returns 1 when it settles the decision for no purpose.
///
/// A traversal-budget refusal fails closed and may differ by purpose on the
/// early-exit path, where an allow bound to the declared purpose can end
/// the walk before the budget runs out; that path is taken only when no
/// subject holds a live deny, so it never meets one.
fn same_denies(
    decided: &[Result<Decision, worth_authz::Error>; 3],
    what: impl Fn() -> String,
) -> usize {
    let denied = |decision: &Result<Decision, _>| {
        matches!(decision, Ok(Decision::Denied(DenialReason::ExplicitDeny)))
    };
    let settled = decided.iter().any(denied);
    assert!(
        !settled
            || decided
                .iter()
                .all(|decision| denied(decision) || decision.is_err()),
        "{}: the declared purpose lifted an explicit deny: {decided:?} for {ACTING:?}",
        what()
    );
    usize::from(denied(&decided[0]))
}

/// `world` with every deny bound to one of [`PURPOSES`] and every allow
/// bound to one or to none.
fn purpose_bound(world: &World, rng: &mut Rng) -> World {
    let mut twin = world.clone();
    for grant in twin.grants.values_mut() {
        let parts = grant.parts();
        let bound = match parts.effect {
            GrantEffect::Deny => Some(PURPOSES[rng.index(PURPOSES.len())]),
            GrantEffect::Allow => purpose(rng),
        };
        *grant = Grant::from_parts(GrantParts {
            purpose: bound,
            ..parts
        });
    }
    twin
}
