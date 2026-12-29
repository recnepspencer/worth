//! Twin worlds (S8) for a gate that follows its rows to parts another owner
//! keeps: an assembly using more parts than the gate's follow budget admits
//! still refuses the movement that reaches it, but only a mover who may see
//! that assembly is told of the budget. To anyone else the refusal is the one
//! any hidden assembly gives, and a merge preview is unknown alike.

use worth_authz::{Ability, FieldPolicy, GrantTarget};
use worth_home::Home;
use worth_id::{BranchId, EntityId, SchemaAspectId, ScopeKey, TableId};
use worth_relational::{
    AspectDecl, BranchPolicyDecl, CheckReads, EdgeDirection, Error, FollowHop, GateDecl,
    GateLanding, GateReadiness, GateRefusal, InvariantFollow, InvariantScope, RelationDecl,
    Resolutions, Schema, ScopedRow, MAIN, MAX_FOLLOW_NODES,
};
use worth_value::{GraphLaw, Value};

use super::fixture::unbounded_work;
use super::fixture::{principal, NODE, SCOPE};
use super::governed::{
    act_as, as_principal, builder, fork, govern, grant, home, item_in, rebac, ALICE, HIDDEN, NAME,
    NO_BAD, POLICY,
};

const PART: TableId = TableId::new(51);
/// A part's `[ready: Int]`, released to whoever uses it.
const READY: SchemaAspectId = SchemaAspectId::new(51);
/// Assembly -> part.
const USES: u32 = 51;
const FEATURE: BranchId = BranchId::new(1);

/// Parts one assembly may use within the budget, which counts the assembly.
const WITHIN: usize = MAX_FOLLOW_NODES - 1;
const BEYOND: usize = MAX_FOLLOW_NODES;

/// Refuses an assembly using a part that is not ready, naming it.
fn uses_ready_parts() -> GateDecl {
    let check = |_: &GateLanding, _: InvariantScope, rows: &[ScopedRow], _: CheckReads<'_>| {
        let ready = |part: &ScopedRow| matches!(part.aspects[0].as_deref(), Some([Value::Int(1)]));
        match rows.iter().find(|row| !row.neighbors[0].iter().all(ready)) {
            Some(row) => Err(GateRefusal {
                reason: Some("unready"),
                subject: Some(row.entity),
                ..Default::default()
            }),
            None => Ok(()),
        }
    };
    let changed = |_: &_| Ok(InvariantScope::Changed);
    GateDecl::new((NO_BAD, NODE), &[NAME], changed, check)
        .reasons(&["unready"])
        .follows(InvariantFollow {
            hops: vec![FollowHop {
                relation: USES,
                direction: EdgeDirection::Out,
                table: PART,
            }],
            reads: vec![READY],
        })
}

fn schema() -> Schema {
    let policy = BranchPolicyDecl::new(POLICY).gate(uses_ready_parts());
    builder(policy, None, &[])
        .table(PART)
        .aspect(AspectDecl::field(READY, PART, FieldPolicy::Open).public_projection(1))
        .relation(RelationDecl::new(USES, NODE, PART).law(GraphLaw::CrossContext))
        .policy(rebac())
        .build()
        .unwrap()
}

/// A governed `MAIN` and a `FEATURE` ahead of it, on which one part is no
/// longer ready. Alice edits parts and merges, and reads nothing in `HIDDEN`.
struct World {
    home: Home,
    part: EntityId,
    assemblies: Vec<EntityId>,
}

/// The assemblies `(scope, parts)`, all using the one part Alice edits.
fn world(assemblies: &[(ScopeKey, usize)]) -> World {
    let home = home(schema());
    let mover = [Ability::Enter, Ability::Commit, Ability::Merge];
    grant(&home, ALICE, &mover, GrantTarget::Branch(MAIN));
    let rows = [Ability::Read, Ability::Write];
    grant(&home, ALICE, &rows, GrantTarget::Scope(SCOPE));
    let ((part, assemblies), _) = home
        .act(MAIN, |tx| {
            let mut parts = Vec::new();
            for _ in 0..BEYOND {
                let part = tx.create(PART, 0, SCOPE)?;
                tx.put(part, READY, vec![Value::Int(1)])?;
                parts.push(part);
            }
            let mut built = Vec::new();
            for &(scope, uses) in assemblies {
                let assembly = item_in(tx, scope, "assembly", 1)?;
                for part in &parts[..uses] {
                    tx.relate(USES, assembly, *part)?;
                }
                built.push(assembly);
            }
            Ok((parts[0], built))
        })
        .unwrap();
    assert_eq!(fork(&home), FEATURE);
    home.act(FEATURE, |tx| tx.put(part, READY, vec![Value::Int(0)]))
        .unwrap();
    govern(&home, MAIN);
    World {
        home,
        part,
        assemblies,
    }
}

impl World {
    /// How Alice's own commit, and her fast-forward to `FEATURE`, are refused;
    /// neither moves `MAIN`.
    fn refusals(&self) -> [Error; 2] {
        let head = || self.home.branch(MAIN).unwrap().head();
        let before = head();
        let commit = act_as(&self.home, (MAIN, ALICE), |tx| {
            tx.put(self.part, READY, vec![Value::Int(0)])
        });
        let forward = self
            .home
            .merge_branch(MAIN, FEATURE, &as_principal(ALICE), None);
        assert_eq!(head(), before);
        [commit.unwrap_err(), forward.unwrap_err()]
    }
}

fn told(refusals: &[Error; 2]) -> [String; 2] {
    refusals
        .each_ref()
        .map(|error| format!("{error:?} {error} {:?}", error.spec()))
}

#[test]
fn a_hidden_row_past_the_follow_budget_refuses_as_any_hidden_row_does() {
    let twins = [WITHIN, BEYOND].map(|uses| world(&[(HIDDEN, uses)]).refusals());
    for refusal in twins.iter().flatten() {
        let hidden = matches!(
            refusal,
            Error::Authz(worth_authz::Error::RowsOutOfReach { .. })
        );
        assert!(hidden, "{refusal:?}");
    }
    assert_eq!(told(&twins[0]), told(&twins[1]));
}

#[test]
fn a_disclosed_row_past_the_follow_budget_names_the_budget() {
    // Beside a hidden row past it or not, the mover's own row is told alike.
    for beside in [WITHIN, BEYOND] {
        let world = world(&[(SCOPE, BEYOND), (HIDDEN, beside)]);
        for refusal in world.refusals() {
            let limit = matches!(
                refusal,
                Error::FollowBudget {
                    limit: MAX_FOLLOW_NODES,
                    ..
                }
            );
            assert!(limit, "{refusal:?}");
        }
    }
}

#[test]
fn a_hidden_row_past_the_follow_budget_never_masks_a_disclosed_refusal() {
    for beside in [WITHIN, BEYOND] {
        let world = world(&[(SCOPE, 1), (HIDDEN, beside)]);
        for refusal in world.refusals() {
            let named = matches!(
                &refusal,
                Error::GateRefused { gate, reason: Some("unready"), subject: Some(row) }
                    if *gate == NO_BAD && *row == world.assemblies[0]
            );
            assert!(named, "{refusal:?}");
        }
    }
}

#[test]
fn a_merge_preview_is_unknown_whether_or_not_a_hidden_row_passes_the_follow_budget() {
    for uses in [WITHIN, BEYOND] {
        let world = world(&[(HIDDEN, uses)]);
        let reviewed = world
            .home
            .ref_transaction(MAIN, principal(ALICE).into())
            .review_merge(
                FEATURE,
                &Resolutions::new(),
                principal(ALICE),
                &Default::default(),
                &unbounded_work(),
            );
        let (_, readiness) = reviewed.unwrap();
        assert_eq!(readiness.gates, [(NO_BAD, GateReadiness::Unknown)]);
    }
}
