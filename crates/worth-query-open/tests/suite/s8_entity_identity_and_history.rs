//! S8 regression proofs for same-scope hidden creations (Blocker 1) and
//! historical head-fenced traversal bounds & hidden-chain twin worlds (Blocker 3).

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
    CommitId, Draft, Error, Grant, GrantTarget, Home, HomeId, InstalledAction, Session,
    SnapshotRead, MAIN,
};
use worth_query_open::{CursorKey, HomeConfig, ManualClock, RamDisk, RamMedia};

const HOME: HomeId = HomeId::from_bytes([0x99; 16]);
fn shared_scope() -> ScopeKey {
    ScopeKey::named("s8hist.shared")
}
fn private_scope() -> ScopeKey {
    ScopeKey::named("s8hist.private")
}
const SUPPLIER_PURPOSE: PurposeId = PurposeId::new(43);

#[derive(Clone, Debug, PartialEq, WorthEntity)]
#[worth(name = "s8hist.node")]
pub struct Node {
    pub label: BoundedString<64>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "s8hist.parent", from = Node, to = Node)]
pub struct Parent;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "s8hist.conflict", from = Node, to = Node)]
pub struct Conflict;

#[derive(WorthQuery)]
#[worth(name = "s8hist.all_nodes", from = Node, public, order_by(label))]
pub struct AllNodes;

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "s8hist.op")]
#[repr(u8)]
pub enum MutateOp {
    InsertNode {
        label: BoundedString<64>,
    } = 1,
    InsertChildrenWithOptionalHidden {
        owner: EntityRef<Node>,
        insert_hidden_owner: bool,
    } = 2,
    SeedBudgetGraph = 3,
    AddConflictAndPad {
        x: EntityRef<Node>,
        y: EntityRef<Node>,
        pad: u32,
    } = 4,
    RelateTwoParents {
        a: EntityRef<Node>,
        b2: EntityRef<Node>,
        b3: EntityRef<Node>,
    } = 5,
    AddHiddenConflicts {
        sink: EntityRef<Node>,
        count: u32,
    } = 6,
    SeedHiddenChain = 7,
    InsertChildParent {
        row: EntityRef<Node>,
        label: BoundedString<64>,
    } = 8,
    InsertEndpointLink {
        target: EntityRef<Node>,
        as_parent: bool,
    } = 9,
}

#[derive(WorthAction)]
#[worth(name = "s8hist.mutate", writes(Node, Parent, Conflict))]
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
                MutateOp::InsertNode { label } => Ok(vec![d.insert(Node { label })?]),
                MutateOp::InsertChildrenWithOptionalHidden {
                    owner,
                    insert_hidden_owner,
                } => {
                    let c1 = d.insert(node("child-1"))?;
                    d.relate::<Parent>(c1, owner)?;
                    if insert_hidden_owner {
                        let _hidden = d.insert(node("owner-hidden"))?;
                    }
                    let c2 = d.insert(node("child-2"))?;
                    d.relate::<Parent>(c2, owner)?;
                    Ok(Vec::new())
                }
                MutateOp::SeedBudgetGraph => {
                    let a = d.insert(node("priv-a"))?;
                    let b1 = d.insert(node("priv-b1"))?;
                    let b2 = d.insert(node("priv-b2"))?;
                    let b3 = d.insert(node("priv-b3"))?;
                    let x = d.insert(node("priv-x"))?;
                    let y = d.insert(node("priv-y"))?;
                    d.relate::<Parent>(a, b1)?;
                    Ok(vec![a, b1, b2, b3, x, y])
                }
                MutateOp::AddConflictAndPad { x, y, pad } => {
                    d.relate::<Conflict>(x, y)?;
                    for i in 0..pad {
                        d.insert(node(&format!("pad-{i}")))?;
                    }
                    Ok(Vec::new())
                }
                MutateOp::RelateTwoParents { a, b2, b3 } => {
                    d.relate::<Parent>(a, b2)?;
                    d.relate::<Parent>(a, b3)?;
                    Ok(Vec::new())
                }
                MutateOp::AddHiddenConflicts { sink, count } => {
                    for i in 0..count {
                        let n = d.insert(node(&format!("h-{i}")))?;
                        d.relate::<Conflict>(n, sink)?;
                    }
                    Ok(Vec::new())
                }
                MutateOp::SeedHiddenChain => {
                    let a = d.insert(node("a"))?;
                    let b1 = d.insert(node("b1"))?;
                    let b2 = d.insert(node("b2"))?;
                    let b3 = d.insert(node("b3"))?;
                    d.relate::<Parent>(a, b1)?;
                    d.relate::<Parent>(a, b2)?;
                    d.relate::<Parent>(a, b3)?;
                    Ok(Vec::new())
                }
                MutateOp::InsertChildParent { row, label } => {
                    let middle = d.insert(Node { label })?;
                    d.relate::<Parent>(row, middle)?;
                    Ok(vec![middle])
                }
                MutateOp::InsertEndpointLink { target, as_parent } => {
                    let endpoint = d.insert(node("endpoint"))?;
                    if as_parent {
                        d.relate::<Parent>(target, endpoint)?;
                    } else {
                        d.relate::<Conflict>(target, endpoint)?;
                    }
                    Ok(vec![endpoint])
                }
            }
        })()?;
        Ok(worth_query_decl::BoundedVec::new(rows)?)
    }
}

worth_program! {
    pub struct InheritProgram;
    name: "s8hist.inherit",
    version: 1,




    declare: [Node, Mutate, AllNodes, Parent, Conflict],
    authorization: BranchAuthorization::all_from(
        RebacPolicy::new()
            .inherit_through::<Parent>()
    ),
}

worth_program! {
    pub struct BudgetThreeProgram;
    name: "s8hist.budget_three",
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
            .with_traversal_budget(3)
    ),
}

fn config() -> HomeConfig {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(6_000_000)));
    HomeConfig::new(HOME, clock, CursorKey::new([0x9a; 32]))
}

fn node(label: &str) -> Node {
    Node {
        label: BoundedString::new(label).unwrap(),
    }
}

fn setup_roles<P: WorthProgram>(home: &Home<P>, grant_shared_scope: bool) -> (EntityId, EntityId) {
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
        ("admin-shared", GrantTarget::Scope(shared_scope())),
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
    if grant_shared_scope {
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(b"sup-shared"),
                supplier,
                Rights::of(&[Ability::Read]),
                GrantTarget::Scope(shared_scope()),
            ))
        })
        .unwrap();
    }
    (admin, supplier)
}

fn run_op<P>(
    session: &Session<P>,
    scope: ScopeKey,
    op: MutateOp,
) -> (Vec<EntityRef<Node>>, CommitId)
where
    P: WorthProgram
        + Declares<Action, Mutate>
        + Declares<Entity, Node>
        + Declares<Relation, Parent>
        + Declares<Relation, Conflict>,
{
    let (val, receipt) = session
        .observe_publication(|session| session.act(Mutate { scope, op }))
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap();
    (val.to_vec(), receipt.commit().unwrap())
}

#[test]
fn same_scope_hidden_owner_between_visible_children_leaks_no_slot_correlation() {
    let run_world = |insert_hidden_owner: bool| -> Vec<(String, EntityId)> {
        let disk = RamDisk::new();
        let (home, _) =
            worth_query_open::HomeBuilder::<InheritProgram>::new(RamMedia::new(&disk), config())
                .open()
                .unwrap();
        let (admin, supplier) = setup_roles(&home, false);
        let admin_s = home.session(admin).unwrap();

        // Pre-existing owner in SHARED_SCOPE; supplier only has an entity grant on it.
        let (owners, _) = run_op(
            &admin_s,
            shared_scope(),
            MutateOp::InsertNode {
                label: BoundedString::new("owner-visible").unwrap(),
            },
        );
        let owner = owners[0];
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(b"sup-owner"),
                supplier,
                Rights::of(&[Ability::Read]),
                GrantTarget::Entity(owner.id()),
            ))
        })
        .unwrap();

        // Single transaction in SHARED_SCOPE: create visible child-1, optionally create an
        // undisclosed owner in the SAME scope, then create visible child-2.
        run_op(
            &admin_s,
            shared_scope(),
            MutateOp::InsertChildrenWithOptionalHidden {
                owner,
                insert_hidden_owner,
            },
        );

        let sup_s = home.session(supplier).unwrap();
        let pin = sup_s.pin().unwrap();
        pin.query(AllNodes)
            .unwrap()
            .rows()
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
    assert_eq!(without_hidden.len(), 3);
    assert_eq!(with_hidden.len(), 3);
    let labels_without: Vec<_> = without_hidden.iter().map(|(l, _)| l).collect();
    let labels_with: Vec<_> = with_hidden.iter().map(|(l, _)| l).collect();
    assert_eq!(labels_without, labels_with);

    for world in [&without_hidden, &with_hidden] {
        let c1 = world[0].1;
        let c2 = world[1].1;
        assert_eq!(c1.slot() >> 63, 0);
        assert_eq!(c2.slot() >> 63, 0);
        assert_ne!(
            c1.slot() >> 5,
            c2.slot() >> 5,
            "same-scope visible children must not share a chunk prefix"
        );
        assert!(
            (c1.slot() ^ c2.slot()) >= 64,
            "same-scope visible children must not leak hidden creations via XOR ordinal"
        );
    }
}

#[test]
fn historical_head_traversal_budget_is_identical_across_incremental_fallback_threshold() {
    // S0 and S1 each have <= 2 edges (under budget 3), while their common later
    // head adds 3 private Parent edges leaving A. Adding 0 vs 300 unrelated
    // private rows in S1 must not switch S1.diff_from(S0) between Ok and Err.
    let run_world = |extra_private_rows: usize| -> (bool, bool) {
        let disk = RamDisk::new();
        let (home, _) = worth_query_open::HomeBuilder::<BudgetThreeProgram>::new(
            RamMedia::new(&disk),
            config(),
        )
        .open()
        .unwrap();
        let (admin, supplier) = setup_roles(&home, true);
        let admin_s = home.session(admin).unwrap();

        let (seeded, s0) = run_op(&admin_s, private_scope(), MutateOp::SeedBudgetGraph);
        let (a, b2, b3, x, y) = (seeded[0], seeded[2], seeded[3], seeded[4], seeded[5]);

        // S1: 1 policy edge (Conflict(x, y)) plus 0 or 300 unrelated private rows (<= 2 edges total).
        let (_, s1) = run_op(
            &admin_s,
            private_scope(),
            MutateOp::AddConflictAndPad {
                x,
                y,
                pad: extra_private_rows as u32,
            },
        );

        // Later shared head: adds 2 more private Parent edges leaving A (3 total > budget 3).
        run_op(
            &admin_s,
            private_scope(),
            MutateOp::RelateTwoParents { a, b2, b3 },
        );

        let sup_s = home
            .session(supplier)
            .unwrap()
            .with_purpose(Some(SUPPLIER_PURPOSE));
        let pin_s0 = sup_s
            .pin_at(worth_query_host::PinTarget::Commit(s0))
            .unwrap();
        let pin_s1 = sup_s
            .pin_at(worth_query_host::PinTarget::Commit(s1))
            .unwrap();
        (
            pin_s1.diff_from(&pin_s0).is_err(),
            pin_s1.edge_diff_from(&pin_s0).is_err(),
        )
    };

    let below_cap = run_world(0);
    let above_cap = run_world(300);
    assert_eq!(
        below_cap, above_cap,
        "historical diff under shared head must not diverge across cap_for threshold"
    );
    assert_eq!(below_cap, (true, true));
}

#[test]
fn hidden_chain_present_vs_absent_matches_full_scan_and_public_diff_twins() {
    // 1. Hidden chain absent on BudgetThreeProgram: 0 vs 300 hidden Conflict edges both Ok([]).
    let run_absent = |hidden_edges: usize| -> (usize, usize) {
        let disk = RamDisk::new();
        let (home, _) = worth_query_open::HomeBuilder::<BudgetThreeProgram>::new(
            RamMedia::new(&disk),
            config(),
        )
        .open()
        .unwrap();
        let (admin, supplier) = setup_roles(&home, true);
        let admin_s = home.session(admin).unwrap();
        let (sinks, _) = run_op(
            &admin_s,
            private_scope(),
            MutateOp::InsertNode {
                label: BoundedString::new("sink").unwrap(),
            },
        );
        let sink = sinks[0];
        let sup_s = home
            .session(supplier)
            .unwrap()
            .with_purpose(Some(SUPPLIER_PURPOSE));
        let before = sup_s.pin().unwrap();
        run_op(
            &admin_s,
            private_scope(),
            MutateOp::AddHiddenConflicts {
                sink,
                count: hidden_edges as u32,
            },
        );
        let after = sup_s.pin().unwrap();
        (
            after.diff_from(&before).unwrap().len(),
            after.edge_diff_from(&before).unwrap().len(),
        )
    };
    assert_eq!(run_absent(1), (0, 0));
    assert_eq!(run_absent(300), (0, 0));

    // 2. Public-only write with hidden chain present vs absent produces identical Ok diff.
    let run_public_edit = |with_hidden_chain: bool| -> usize {
        let disk = RamDisk::new();
        let (home, _) = worth_query_open::HomeBuilder::<BudgetThreeProgram>::new(
            RamMedia::new(&disk),
            config(),
        )
        .open()
        .unwrap();
        let (admin, supplier) = setup_roles(&home, true);
        let admin_s = home.session(admin).unwrap();
        if with_hidden_chain {
            run_op(&admin_s, private_scope(), MutateOp::SeedHiddenChain);
        }
        let sup_s = home
            .session(supplier)
            .unwrap()
            .with_purpose(Some(SUPPLIER_PURPOSE));
        let before = sup_s.pin().unwrap();
        run_op(
            &admin_s,
            shared_scope(),
            MutateOp::InsertNode {
                label: BoundedString::new("pub-new").unwrap(),
            },
        );
        let after = sup_s.pin().unwrap();
        after.diff_from(&before).unwrap().len()
    };
    assert_eq!(run_public_edit(false), run_public_edit(true));
    assert!(run_public_edit(true) > 0);
}

mod deciding_edges;
