//! `worth-authz` ReBAC against a brute-force oracle, and S8
//! non-interference over twin worlds. Each step mutates a random
//! multi-subject, multi-group, multi-parent world (cycles, diamonds, mixed
//! allow/deny, validity windows, delegation chains and cascading revokes,
//! conflict-of-interest rules, clock advances, tight traversal budgets),
//! then checks every decision path in a random call order: the complete
//! path, the early-exit path, and closure-backed authorizers. Each step
//! also checks that no declared purpose lifts a deny, and that a fork copy,
//! a delegation and an emergency elevation keep every restriction of the
//! grant they come from.

mod delegation_chain;
mod facts;
mod oracle;
mod purpose_deny;
mod restriction;
mod twins;

use dst_court::{Matrix, Rng, Trace};
use worth_authz::{
    Ability, Audience, Authorizer, ClosureIndex, FactReader, Grant, GrantTarget, PrincipalStatus,
    RebacPolicy, Rights,
};
use worth_id::{BranchId, EntityId, ScopeKey, TableId};

use super::matrix_run::run_matrix;
use facts::{
    at, entity, group, principal, row, Honest, World, CONFLICT, CONTAINS, ENTITIES, GROUPS, PARENT,
    PRINCIPALS, SCOPES,
};
use oracle::Oracle;

pub const MATRIX: Matrix = Matrix::new("authz_dst", 24, 120);
const BRANCH: BranchId = BranchId::new(0);
const ABILITIES: [Ability; 4] = [
    Ability::Read,
    Ability::ReadSensitive,
    Ability::Reveal,
    Ability::Write,
];

pub struct Sim {
    pub world: World,
    pub inheriting: Vec<worth_authz::RelationKind>,
    pub conflicts: Vec<(worth_authz::RelationKind, Rights)>,
    pub budget: usize,
    pub now: i64,
    next_grant: u64,
}

impl Sim {
    pub fn policy(&self) -> RebacPolicy {
        let mut policy = RebacPolicy::new().with_traversal_budget(self.budget);
        for relation in &self.inheriting {
            policy = policy.inherit_through(*relation);
        }
        for (relation, rights) in &self.conflicts {
            policy = policy.deny_on_relation(*relation, *rights);
        }
        policy
    }

    pub fn oracle(&self, budgeted: bool) -> Oracle<'_> {
        Oracle {
            world: &self.world,
            inheriting: self.inheriting.clone(),
            conflicts: self.conflicts.clone(),
            budget: budgeted.then_some(self.budget),
            branch: BRANCH,
            at: at(self.now),
        }
    }
}

pub fn rights(rng: &mut Rng) -> Rights {
    let picked: Vec<Ability> = ABILITIES
        .iter()
        .copied()
        .filter(|_| rng.chance(1, 2))
        .collect();
    Rights::of(&picked)
}

fn subject(rng: &mut Rng) -> EntityId {
    if rng.chance(2, 3) {
        principal(rng.below(PRINCIPALS))
    } else {
        group(rng.below(GROUPS))
    }
}

#[test]
fn authz_dst() {
    run_matrix(&MATRIX, simulate);
}

fn simulate(seed: u64, steps: usize, trace: &mut Trace) {
    let mut rng = Rng::new(seed);
    let mut sim = Sim {
        world: World::default(),
        inheriting: vec![PARENT, CONTAINS],
        conflicts: Vec::new(),
        budget: 65_536,
        now: 10,
        next_grant: 0,
    };
    for p in 0..PRINCIPALS {
        sim.world
            .status
            .insert(principal(p), PrincipalStatus::Active);
    }
    let mut restrictions = rng.split();
    let mut deny_witnesses = 0;
    for step in 0..steps {
        mutate(&mut sim, &mut rng, step, trace);
        check_decisions(&sim, &mut rng);
        if rng.chance(1, 3) {
            twins::check(&sim, &mut rng, trace);
        }
        deny_witnesses += purpose_deny::check(&sim, &mut restrictions);
        restriction::check(&mut restrictions);
        delegation_chain::check(&mut restrictions);
    }
    assert!(
        steps < 60 || deny_witnesses > 0,
        "seed {seed}: no purpose-bound deny settled a decision, so deny invariance went unexercised"
    );
}

fn mutate(sim: &mut Sim, rng: &mut Rng, step: usize, trace: &mut Trace) {
    match rng.weighted(&[16, 5, 6, 8, 3, 4, 4, 3, 2]) {
        0 => {
            let id = EntityId::new(TableId::new(98), sim.next_grant, 0);
            sim.next_grant += 1;
            let target = match rng.index(4) {
                0 => GrantTarget::Scope(ScopeKey::new(rng.below(SCOPES))),
                1 => GrantTarget::Branch(BRANCH),
                _ => GrantTarget::Entity(entity(rng.below(ENTITIES))),
            };
            let who = subject(rng);
            let mut grant = if rng.chance(4, 5) {
                Grant::allow(id, who, rights(rng), target)
            } else {
                Grant::deny(id, who, rights(rng), target)
            };
            if rng.chance(1, 3) {
                grant = grant.starting_at(at(rng.range(0, 60) as i64));
            }
            if rng.chance(1, 3) {
                grant = grant.expiring_at(at(rng.range(20, 140) as i64));
            }
            if rng.chance(1, 2) {
                grant = grant.delegable();
            }
            let same_target: Vec<EntityId> =
                sim.world.grants_on_target(target).map(Grant::id).collect();
            if !same_target.is_empty() && rng.chance(1, 2) {
                grant = grant.delegated_from(
                    *rng.pick(&same_target)
                        .expect("a pick from a non-empty pool"),
                );
            } else if !sim.world.grants.is_empty() && rng.chance(1, 10) {
                let any: Vec<EntityId> = sim.world.grants.keys().copied().collect();
                grant =
                    grant.delegated_from(*rng.pick(&any).expect("a pick from a non-empty pool"));
            }
            trace.op(step, format_args!("grant {grant:?}"));
            sim.world.grants.insert(id, grant);
        }
        1 if !sim.world.grants.is_empty() => {
            let id = *sim
                .world
                .grants
                .keys()
                .nth(rng.index(sim.world.grants.len()))
                .expect("in range");
            trace.op(
                step,
                format_args!("revoke grant {id:?} (its delegations lose their rights)"),
            );
            sim.world.grants.remove(&id);
        }
        2 => {
            let (member, of) = (subject(rng), group(rng.below(GROUPS)));
            let edge = (member, of);
            trace.op(step, format_args!("toggle membership {member:?} in {of:?}"));
            if !sim.world.member_of.remove(&edge) {
                sim.world.member_of.insert(edge);
            }
        }
        3 => {
            let relation = *rng
                .pick(&[PARENT, PARENT, CONTAINS])
                .expect("a pick from a non-empty pool");
            let (from, to) = (entity(rng.below(ENTITIES)), entity(rng.below(ENTITIES)));
            trace.op(
                step,
                format_args!("toggle relation {from:?} -{relation:?}-> {to:?}"),
            );
            if !sim.world.related.remove(&(from, relation, to)) {
                sim.world.related.insert((from, relation, to));
            }
        }
        4 => {
            let (from, to) = (entity(rng.below(ENTITIES)), subject(rng));
            trace.op(
                step,
                format_args!("toggle conflict-of-interest {from:?} -> {to:?}"),
            );
            if !sim.world.related.remove(&(from, CONFLICT, to)) {
                sim.world.related.insert((from, CONFLICT, to));
            }
        }
        5 => {
            sim.budget = *rng
                .pick(&[0, 1, 2, 3, 4, 5, 6, 8, 11, 65_536])
                .expect("a pick from a non-empty pool");
            trace.op(step, format_args!("traversal budget {}", sim.budget));
        }
        6 => {
            sim.now += rng.range(1, 25) as i64;
            trace.op(step, format_args!("clock advances to {}", sim.now));
        }
        7 => {
            let p = principal(rng.below(PRINCIPALS));
            let status = *rng
                .pick(&[
                    PrincipalStatus::Active,
                    PrincipalStatus::Active,
                    PrincipalStatus::Suspended,
                    PrincipalStatus::Unknown,
                ])
                .expect("a pick from a non-empty pool");
            trace.op(step, format_args!("principal {p:?} is {status:?}"));
            sim.world.status.insert(p, status);
        }
        _ => {
            sim.inheriting = match rng.index(4) {
                0 => Vec::new(),
                1 => vec![PARENT],
                _ => vec![PARENT, CONTAINS],
            };
            sim.conflicts = if rng.chance(1, 2) {
                vec![(CONFLICT, rights(rng))]
            } else {
                Vec::new()
            };
            trace.op(
                step,
                format_args!(
                    "policy: inherit {:?}, conflicts {:?}",
                    sim.inheriting, sim.conflicts
                ),
            );
        }
    }
}

/// Every principal against the oracle, rows queried in a random order on
/// one memoizing `Access` per reader, plus fresh single-use ones.
fn check_decisions(sim: &Sim, rng: &mut Rng) {
    let policy = sim.policy();
    let honest = Honest(&sim.world);
    let membership = ClosureIndex::from_edges(sim.world.member_of.iter().copied());
    let inheritance = ClosureIndex::from_edges(
        sim.world
            .related
            .iter()
            .filter(|(_, r, _)| sim.inheriting.contains(r))
            .map(|(f, _, t)| (*f, *t)),
    );
    let budgeted = sim.oracle(true);
    let unbudgeted = sim.oracle(false);
    let readers: [(&str, &dyn FactReader, bool, &Oracle<'_>); 4] = [
        ("complete", &sim.world, false, &budgeted),
        ("early-exit", &honest, false, &budgeted),
        ("closure complete", &sim.world, true, &unbudgeted),
        ("closure early-exit", &honest, true, &unbudgeted),
    ];
    for p in 0..PRINCIPALS {
        let who = principal(p);
        let audience = Audience::new(who, BRANCH, at(sim.now));
        for (name, reader, closures, oracle) in readers {
            let mut authorizer = Authorizer::new(reader, &policy);
            if closures {
                authorizer = authorizer.with_closures(&membership, &inheritance);
            }
            let subjects = oracle.subjects(who);
            let access = authorizer.access(audience);
            let (access, subjects) = match (access, subjects) {
                (Ok(access), Ok(subjects)) => (access, subjects),
                (Err(found), Err(want)) => {
                    assert_eq!(found, want, "{name}: access refusal for {who:?}");
                    continue;
                }
                (found, want) => panic!(
                    "{name}: access for {who:?}: engine {:?}, oracle {want:?}",
                    found.map(|_| "granted")
                ),
            };
            let early = name.ends_with("early-exit")
                && oracle.deny_free(&subjects)
                && sim.world.status.get(&who) == Some(&PrincipalStatus::Active);
            let mut order: Vec<u64> = (0..ENTITIES).collect();
            for i in (1..order.len()).rev() {
                order.swap(i, rng.index(i + 1));
            }
            for e in order {
                let r = row(e);
                let needed = rights(rng);
                assert_eq!(
                    access.rights_on_row(r),
                    oracle.rights(who, r),
                    "{name}: rights of {who:?} on {r:?}"
                );
                let want = if early {
                    oracle.decide_early(&subjects, r, needed, closures)
                } else {
                    oracle.decide(who, r, needed)
                };
                assert_eq!(
                    access.decide(r, needed),
                    want,
                    "{name}: decide {who:?} on {r:?} needing {needed:?}"
                );
                let fresh = authorizer.access(audience).expect("granted above");
                assert_eq!(
                    fresh.decide(r, needed),
                    want,
                    "{name}: a fresh access decides the same as a memoized one"
                );
            }
        }
    }
}
