//! S8 non-interference regression proofs through the public `PinnedSnapshot` API:
//! - Blocker 1: Mixed-scope batch creations never perturb public `EntityId`s or
//!   set bit 63 of any minted entity slot.
//! - Blocker 3: Hidden-only graph changes (both traversal-budget exhaustion
//!   `A -> B -> C` and crossing the incremental-to-full-scan threshold) produce
//!   observationally identical `diff_from` / `edge_diff_from` answers and errors.

use std::sync::Arc;
use worth_query_decl::lowering::ProgramScope;
use worth_query_ops::OpsReadExt;

use worth_query_decl::lowering::{Action, Declares, Entity, Relation};
use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, EntityId, EntityRef, Hop, PathRule,
    PurposeId, RebacPolicy, Rights, ScopeKey, Timestamp, WorthAction, WorthBinaryValue,
    WorthEntity, WorthProgram, WorthQuery,
};
use worth_query_host::{
    Draft, Error, Grant, GrantTarget, Home, HomeId, InstalledAction, Session, SnapshotRead, MAIN,
};
use worth_query_open::{CursorKey, HomeConfig, ManualClock, RamDisk, RamMedia};

const HOME: HomeId = HomeId::from_bytes([0x88; 16]);
fn public_scope() -> ScopeKey {
    ScopeKey::named("s8reg.public")
}
fn private_scope() -> ScopeKey {
    ScopeKey::named("s8reg.private")
}
const SUPPLIER_PURPOSE: PurposeId = PurposeId::new(42);

#[derive(Clone, Debug, PartialEq, WorthEntity)]
#[worth(name = "s8reg.node")]
pub struct Node {
    pub label: BoundedString<64>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "s8reg.parent", from = Node, to = Node)]
pub struct Parent;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "s8reg.conflict", from = Node, to = Node)]
pub struct Conflict;

#[derive(WorthQuery)]
#[worth(name = "s8reg.all_nodes", from = Node, public, order_by(label))]
pub struct AllNodes;

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "s8reg.op")]
#[repr(u8)]
pub enum MutateOp {
    MixedBatch {
        interleave_private: bool,
    } = 1,
    SeedChainAndPair = 2,
    RelateConflict {
        from: EntityRef<Node>,
        to: EntityRef<Node>,
    } = 3,
    SeedChainAndSink = 4,
    InsertSink = 5,
    AddHiddenConflicts {
        target: EntityRef<Node>,
        count: u32,
    } = 6,
}

#[derive(WorthAction)]
#[worth(name = "s8reg.mutate", writes(Node, Parent, Conflict))]
pub struct Mutate {
    pub scope: ScopeKey,
    pub op: MutateOp,
}

impl<P> InstalledAction<P> for Mutate
where
    P: ProgramScope
        + Declares<Entity, Node>
        + Declares<Relation, Parent>
        + Declares<Relation, Conflict>,
{
    type Made = worth_query_decl::BoundedVec<EntityRef<Node>, 65536>;
    type Refusal = Error;

    fn apply(
        d: &mut Draft<'_, P, Self>,
        input: Self,
        _resources: &P::Resources,
    ) -> Result<Self::Made, Error> {
        let rows = (|| -> Result<Vec<EntityRef<Node>>, Error> {
            d.in_scope(input.scope);
            match input.op {
                MutateOp::MixedBatch { interleave_private } => {
                    let a = d.insert(node("pub-00"))?;
                    assert_eq!(a.id().slot() >> 63, 0, "bit 63 must stay cleared");
                    if interleave_private {
                        d.in_scope(private_scope());
                        for i in 0..12 {
                            let h = d.insert(node(&format!("priv-{i:02}")))?;
                            assert_eq!(h.id().slot() >> 63, 0, "bit 63 must stay cleared");
                        }
                        d.in_scope(public_scope());
                    }
                    for i in 1..16 {
                        let p = d.insert(node(&format!("pub-{i:02}")))?;
                        assert_eq!(p.id().slot() >> 63, 0, "bit 63 must stay cleared");
                    }
                    Ok(Vec::new())
                }
                MutateOp::SeedChainAndPair => {
                    let a = d.insert(node("priv-a"))?;
                    let b = d.insert(node("priv-b"))?;
                    let c = d.insert(node("priv-c"))?;
                    let x = d.insert(node("priv-x"))?;
                    let y = d.insert(node("priv-y"))?;
                    d.relate::<Parent>(a, b)?;
                    d.relate::<Parent>(b, c)?;
                    Ok(vec![a, x, y])
                }
                MutateOp::RelateConflict { from, to } => {
                    d.relate::<Conflict>(from, to)?;
                    Ok(Vec::new())
                }
                MutateOp::SeedChainAndSink => {
                    let a = d.insert(node("a"))?;
                    let b = d.insert(node("b"))?;
                    let c = d.insert(node("c"))?;
                    d.relate::<Parent>(a, b)?;
                    d.relate::<Parent>(b, c)?;
                    Ok(vec![d.insert(node("sink"))?])
                }
                MutateOp::InsertSink => Ok(vec![d.insert(node("sink"))?]),
                MutateOp::AddHiddenConflicts { target, count } => {
                    for i in 0..count {
                        let n = d.insert(node(&format!("h-{i}")))?;
                        d.relate::<Conflict>(n, target)?;
                    }
                    Ok(Vec::new())
                }
            }
        })()?;
        Ok(worth_query_decl::BoundedVec::new(rows)?)
    }
}

worth_program! {
    pub struct SmallBudgetProgram;
    name: "s8reg.small_budget",
    version: 1,




    declare: [Node, Mutate, AllNodes, Parent, Conflict],
    authorization: BranchAuthorization::all_from(
        RebacPolicy::new()
            .path(
                PathRule::allow(Rights::of(&[Ability::Read]))
                    .for_purpose(SUPPLIER_PURPOSE)
                    .hop(Hop::out::<Parent>())
                    .hop(Hop::out::<Parent>()),
            )
            .deny_on_relation::<Conflict>(Rights::of(&[Ability::Read]))
            .with_traversal_budget(2)
    ),
}

worth_program! {
    pub struct NormalBudgetProgram;
    name: "s8reg.normal_budget",
    version: 1,




    declare: [Node, Mutate, AllNodes, Parent, Conflict],
    authorization: BranchAuthorization::all_from(
        RebacPolicy::new()
            .inherit_through::<Parent>()
            .deny_on_relation::<Conflict>(Rights::of(&[Ability::Read]))
    ),
}

fn config() -> HomeConfig {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(5_000_000)));
    HomeConfig::new(HOME, clock, CursorKey::new([0x89; 32]))
        .birth_key(crate::suite::fixture::paired_key())
}

fn setup_roles<P: WorthProgram>(home: &Home<P>) -> (EntityId, EntityId) {
    let admin = home
        .govern(|tx| tx.set_principal(b"admin", true))
        .unwrap()
        .0;
    let supplier = home
        .govern(|tx| tx.set_principal(b"supplier", true))
        .unwrap()
        .0;
    let all = Rights::of(&[
        Ability::Read,
        Ability::ReadSensitive,
        Ability::Write,
        Ability::Delete,
        Ability::Enter,
        Ability::Commit,
    ]);
    for (tag, target) in [
        ("admin-main", GrantTarget::Branch(MAIN)),
        ("admin-pub", GrantTarget::Scope(public_scope())),
        ("admin-priv", GrantTarget::Scope(private_scope())),
    ] {
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(tag.as_bytes()),
                admin,
                all,
                target,
            ))
        })
        .unwrap();
    }
    home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"sup-main"),
            supplier,
            Rights::of(&[Ability::Enter]),
            GrantTarget::Branch(MAIN),
        ))
    })
    .unwrap();
    home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"sup-pub"),
            supplier,
            Rights::of(&[Ability::Read]),
            GrantTarget::Scope(public_scope()),
        ))
    })
    .unwrap();
    (admin, supplier)
}

fn run_op<P>(session: &Session<P>, scope: ScopeKey, op: MutateOp) -> Vec<EntityRef<Node>>
where
    P: WorthProgram
        + Declares<Action, Mutate>
        + Declares<Entity, Node>
        + Declares<Relation, Parent>
        + Declares<Relation, Conflict>,
{
    session.act(Mutate { scope, op }).unwrap().to_vec()
}

fn node(label: &str) -> Node {
    Node {
        label: BoundedString::new(label).unwrap(),
    }
}

#[test]
fn mixed_scope_batch_creations_keep_uncorrelated_ids_with_cleared_top_bit() {
    let run_world = |interleave_private: bool| -> Vec<(String, EntityId)> {
        let disk = RamDisk::new();
        let (home, _) = worth_query_open::HomeBuilder::<NormalBudgetProgram>::new(
            RamMedia::new(&disk),
            config(),
        )
        .open()
        .unwrap();
        let (admin, supplier) = setup_roles(&home);
        let admin_s = home.session(admin).unwrap();

        // Single transaction creating public A, optional private H_0..H_11, then public B..P.
        run_op(
            &admin_s,
            public_scope(),
            MutateOp::MixedBatch { interleave_private },
        );

        let sup_s = home.session(supplier).unwrap();
        let pin = sup_s.pin().unwrap();
        let rows = pin.query(AllNodes).unwrap();
        rows.rows()
            .iter()
            .map(|r| {
                (
                    format!("{:?}", r.field(Node::LABEL).unwrap()),
                    r.id().unwrap().id(),
                )
            })
            .collect()
    };

    let without_hidden = run_world(false);
    let with_hidden = run_world(true);
    assert_eq!(without_hidden.len(), 16);
    assert_eq!(
        without_hidden, with_hidden,
        "hidden births moved public IDs"
    );
    for world in [&without_hidden, &with_hidden] {
        for (_, id) in world {
            assert_eq!(id.slot() >> 63, 0, "public entity slot bit 63 must be 0");
        }
        for pair in world.windows(2) {
            let (s0, s1) = (pair[0].1.slot(), pair[1].1.slot());
            assert_ne!(
                s0 >> 5,
                s1 >> 5,
                "adjacent slots must not share a batch prefix"
            );
            assert!(
                (s0 ^ s1) >= 64,
                "adjacent slots must not encode small XOR ordinals"
            );
        }
    }
}

#[test]
fn hidden_traversal_exhaustion_is_twin_world_identical_on_external_diff() {
    let run_world = |attach_conflict_to_a: bool| -> (bool, bool) {
        let disk = RamDisk::new();
        let (home, _) = worth_query_open::HomeBuilder::<SmallBudgetProgram>::new(
            RamMedia::new(&disk),
            config(),
        )
        .open()
        .unwrap();
        let (admin, supplier) = setup_roles(&home);
        let admin_s = home.session(admin).unwrap();

        // Private chain A -> B -> C (exceeds traversal budget 2) plus private X, Y.
        let seeded = run_op(&admin_s, private_scope(), MutateOp::SeedChainAndPair);
        let (a, x, y) = (seeded[0], seeded[1], seeded[2]);

        let sup_s = home
            .session(supplier)
            .unwrap()
            .with_purpose(Some(SUPPLIER_PURPOSE));
        let before = sup_s.pin().unwrap();

        // World A adds private Conflict(X, Y); World B adds private Conflict(A, Y).
        let src = if attach_conflict_to_a { a } else { x };
        run_op(
            &admin_s,
            private_scope(),
            MutateOp::RelateConflict { from: src, to: y },
        );

        let after = sup_s.pin().unwrap();
        let row_err = after.diff_from(&before).is_err();
        let edge_err = after.edge_diff_from(&before).is_err();
        (row_err, edge_err)
    };

    let world_a = run_world(false);
    let world_b = run_world(true);
    assert_eq!(
        world_a, world_b,
        "hidden Conflict(X,Y) vs Conflict(A,Y) must not diverge on TraversalBudgetExceeded"
    );
    assert_eq!(
        world_a,
        (true, true),
        "both worlds must fail closed identically"
    );
}

#[test]
fn crossing_incremental_fallback_threshold_via_hidden_writes_is_twin_world_identical() {
    // 1. Tight traversal budget (2) with private A -> B -> C: both below-cap and
    //    above-cap hidden edge batches must produce identical refusal.
    let run_tight = |hidden_edges: usize| -> (bool, bool) {
        let disk = RamDisk::new();
        let (home, _) = worth_query_open::HomeBuilder::<SmallBudgetProgram>::new(
            RamMedia::new(&disk),
            config(),
        )
        .open()
        .unwrap();
        let (admin, supplier) = setup_roles(&home);
        let admin_s = home.session(admin).unwrap();
        let target = run_op(&admin_s, private_scope(), MutateOp::SeedChainAndSink)[0];
        let sup_s = home
            .session(supplier)
            .unwrap()
            .with_purpose(Some(SUPPLIER_PURPOSE));
        let before = sup_s.pin().unwrap();
        run_op(
            &admin_s,
            private_scope(),
            MutateOp::AddHiddenConflicts {
                target,
                count: hidden_edges as u32,
            },
        );
        let after = sup_s.pin().unwrap();
        (
            after.diff_from(&before).is_err(),
            after.edge_diff_from(&before).is_err(),
        )
    };
    assert_eq!(run_tight(5), run_tight(300));
    assert_eq!(run_tight(5), (true, true));

    // 2. Normal traversal budget (65_536): both below-cap (incremental) and
    //    above-cap (full-scan fallback) hidden edge batches must produce Ok([]).
    let run_normal = |hidden_edges: usize| -> (usize, usize) {
        let disk = RamDisk::new();
        let (home, _) = worth_query_open::HomeBuilder::<NormalBudgetProgram>::new(
            RamMedia::new(&disk),
            config(),
        )
        .open()
        .unwrap();
        let (admin, supplier) = setup_roles(&home);
        let admin_s = home.session(admin).unwrap();
        let target = run_op(&admin_s, private_scope(), MutateOp::InsertSink)[0];
        let sup_s = home
            .session(supplier)
            .unwrap()
            .with_purpose(Some(SUPPLIER_PURPOSE));
        let before = sup_s.pin().unwrap();
        run_op(
            &admin_s,
            private_scope(),
            MutateOp::AddHiddenConflicts {
                target,
                count: hidden_edges as u32,
            },
        );
        let after = sup_s.pin().unwrap();
        (
            after.diff_from(&before).unwrap().len(),
            after.edge_diff_from(&before).unwrap().len(),
        )
    };
    assert_eq!(run_normal(5), (0, 0));
    assert_eq!(run_normal(300), (0, 0));
}
