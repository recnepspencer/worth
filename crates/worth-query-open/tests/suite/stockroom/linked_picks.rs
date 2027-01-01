//! An order's pick shows only where its supplier does, in a fold as in a row.
use crate::suite::fixture::{budget, config, grant, principal, OWNER, VIEWER};
use worth_query_decl::lowering::encode_column;
use worth_query_decl::lowering::{
    BranchGateDecl, BranchPolicyDecl, FoldLaw, Whole, WorthBranchPolicy,
};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, NameStanding, NamedRef, RebacPolicy, ScopeKey,
    WorthBinaryValue, WorthEntity, WorthFold, WorthNameRole, WorthNamingScheme, WorthReferenceGate,
    WorthSummary,
};
use worth_query_decl::{ReductionLeaf, WorthReduction};
use worth_query_host::{Acted, Draft, Error, Frame, GrantTarget, Run, Session};
use worth_query_host::{Disclosed, SnapshotRead};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::CancellationSource;
use worth_query_ops::{OpsDraftAdvancedExt, OpsSessionExt, PinnedSnapshotOpsExt};

#[derive(WorthEntity)]
#[worth(name = "picks.supplier")]
pub struct Supplier {
    pub revision: u64,
}

#[derive(WorthEntity)]
#[worth(name = "picks.buyer")]
pub struct Buyer {
    pub revision: u64,
}

#[derive(WorthEntity)]
#[worth(name = "picks.component", disclosed_with = Supplier)]
pub struct Component {
    pub supplier: EntityRef<Supplier>,
    #[worth(public_projection)]
    pub size: u64,
}

#[derive(Clone, Copy, Eq, PartialEq, WorthNameRole)]
#[worth(name = "picks.role")]
pub enum Role {
    Side = 1,
}

#[derive(WorthNamingScheme)]
#[worth(name = "picks.names", entity = Component, role = Role)]
pub struct Names;

#[derive(WorthEntity)]
#[worth(name = "picks.carrier")]
pub struct Carrier {
    pub route: u64,
}

#[derive(WorthEntity)]
#[worth(name = "picks.order", disclosed_with = Buyer, via = buyer)]
pub struct Order {
    pub buyer: EntityRef<Buyer>,
    #[worth(weak_ref = "orders keep their routing history after the carrier retires")]
    pub carrier: EntityRef<Carrier>,
    #[worth(link = Supplies)]
    pub supplier: EntityRef<Supplier>,
    #[worth(within = supplier, on_broken = ask, standing = state)]
    pub item: NamedRef<Names>,
    pub state: NameStanding,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "picks.supplies", from = Order, to = Supplier, max_out = 1, on_delete = block, target_ability = Read, cross_context)]
pub struct Supplies;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "picks.bundles", from = Order, to = Order, acyclic, cross_context)]
pub struct Bundles;

/// A pick that asks when broken needs a gate to ask at.
#[derive(WorthReferenceGate)]
#[worth(name = "picks.references")]
pub struct References;
pub struct Release;
impl ::worth_query_decl::__macro::WorthDeclaration for Release {
    type Kind = ::worth_query_decl::lowering::Policy;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Policy(
            <Self as ::worth_query_decl::lowering::WorthBranchPolicy>::POLICY,
        );
}
impl WorthBranchPolicy for Release {
    const POLICY: BranchPolicyDecl = BranchPolicyDecl::new(
        "picks.release",
        &[BranchGateDecl::reference::<References>()],
        &[],
    );
}

#[derive(Clone, Debug, worth_query_decl::WorthBinaryValue)]
#[worth(name = "picks.op")]
#[repr(u8)]
pub enum PickOp {
    InsertSupplierComponent {
        scope: ScopeKey,
        tag: u8,
    } = 1,
    InsertOrder {
        supplier: EntityRef<Supplier>,
        item: NamedRef<Names>,
    } = 2,
    RelateBundle {
        from: EntityRef<Order>,
        to: EntityRef<Order>,
    } = 3,
}

#[derive(Debug, Default)]
pub struct PickOut {
    pub supplier: Option<EntityRef<Supplier>>,
    pub component: Option<EntityRef<Component>>,
    pub order: Option<EntityRef<Order>>,
    pub carrier: Option<EntityRef<Carrier>>,
}

pub type Edit = EditPicks;
#[worth_query_host::action(
    name = "picks.edit",
    writes(Supplier, Buyer, Carrier, Component, Order, Supplies, Bundles)
)]
pub fn edit_picks(
    d: &mut Draft<'_, Picks, Edit>,
    ops: worth_query_decl::BoundedVec<PickOp, 4096>,
) -> Result<PickOut, Error> {
    let mut out = PickOut::default();
    for op in ops.as_slice().iter().cloned() {
        match op {
            PickOp::InsertSupplierComponent { scope, tag } => {
                let d = d.in_scope(scope);
                let supplier = d.insert(Supplier { revision: 0 })?;
                let component = d.insert(Component { supplier, size: 1 })?;
                let mut name = supplier.id().to_le_bytes().to_vec();
                name.push(tag);
                d.name_entity(component, "picks.names", &name)?;
                out.supplier = Some(supplier);
                out.component = Some(component);
            }
            PickOp::InsertOrder { supplier, item } => {
                let buyer = d.insert(Buyer { revision: 0 })?;
                let carrier = d.insert(Carrier { route: 1 })?;
                out.carrier = Some(carrier);
                out.order = Some(
                    d.insert(
                        NewOrder {
                            buyer,
                            carrier,
                            supplier,
                            item,
                        }
                        .build()?,
                    )?,
                );
            }
            PickOp::RelateBundle { from, to } => d.relate::<Bundles>(from, to)?,
        }
    }
    Ok(out)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "picks.count")]
pub struct Count(u64);
impl WorthSummary for Count {
    const MAX_WIRE_BYTES: usize = 8;
    fn empty() -> Self {
        Self(0)
    }
    fn combine(&self, r: &Self) -> Self {
        Self(self.0.saturating_add(r.0))
    }
    fn samples() -> Vec<Self> {
        vec![Self(0), Self(1), Self(u64::MAX)]
    }
}

#[derive(WorthFold)]
#[worth(name = "picks.picked", along = Bundles, node(Order::ITEM), summary = Count, custom_law)]
pub struct Picked;
impl FoldLaw for Picked {
    fn node(_: PickedNode) -> Count {
        Count(1)
    }
}

#[derive(WorthFold)]
#[worth(name = "picks.booked", along = Bundles, node(Order::ITEM), summary = Count, custom_law, releases = "carriers book by the number of picks")]
pub struct Booked;
impl FoldLaw for Booked {
    fn node(_: BookedNode) -> Count {
        Count(1)
    }
}

// A single member carries the first eight bytes of its pick into the result.
impl ReductionLeaf<NamedRef<Names>> for Count {
    fn leaf(item: NamedRef<Names>) -> Self {
        Self(u64::from_le_bytes(
            item.id().to_bytes()[..8].try_into().unwrap(),
        ))
    }
}

#[derive(WorthReduction)]
#[worth(name = "picks.shipment", on = Order, by = carrier, leaf(item), summary = Count)]
pub struct Shipment;

worth_program! {
    pub struct Picks;
    name: "picks.world",


    declare: [Release, Supplier, Buyer, Carrier, Shipment, Component, Order, Edit, Names, Picked, Booked, Supplies, Bundles],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn edit(s: &Session<Picks>, ops: impl Into<Vec<PickOp>>) -> PickOut {
    s.act(Run::fresh(Edit {
        ops: worth_query_decl::BoundedVec::new(ops.into()).unwrap(),
    }))
    .and_then(Acted::executed)
    .unwrap()
    .0
}

/// An order visible to every reader, picking from a supplier in `scope`.
fn order(s: &Session<Picks>, scope: ScopeKey) -> EntityRef<Order> {
    let out = edit(s, [PickOp::InsertSupplierComponent { scope, tag: 0 }]);
    let (supplier, component) = (out.supplier.unwrap(), out.component.unwrap());
    let item = s.pin().unwrap().named::<Names>(component).unwrap();
    edit(s, [PickOp::InsertOrder { supplier, item }])
        .order
        .unwrap()
}

#[test]
fn linked_pick_reduction_withholds_the_hidden_supplier_in_both_worlds() {
    let world = |tag| {
        let home =
            worth_query_open::HomeBuilder::<Picks>::new(RamMedia::new(&RamDisk::new()), config())
                .bind_released_fold::<Booked>()
                .open()
                .unwrap()
                .0;
        let owner = home.session(principal(&home, "keeper", OWNER)).unwrap();
        let reader = home.session(principal(&home, "clerk", VIEWER)).unwrap();
        let scope = ScopeKey::named("private");
        grant(
            &home,
            ("supplier", owner.principal()),
            OWNER,
            GrantTarget::Scope(scope),
        );
        let out = edit(&owner, [PickOp::InsertSupplierComponent { scope, tag }]);
        let supplier = out.supplier.unwrap();
        let item = owner
            .pin()
            .unwrap()
            .named::<Names>(out.component.unwrap())
            .unwrap();
        let order = edit(&owner, [PickOp::InsertOrder { supplier, item }]);
        let carrier = order.carrier.unwrap();
        let known = owner.pin().unwrap().reduction::<Shipment>(carrier).unwrap();
        assert_eq!(known, Whole::Known(Count::leaf(item)));
        let pin = reader.pin().unwrap();
        assert!(pin.exists(order.order.unwrap()).unwrap());
        assert!(pin.exists(carrier).unwrap());
        assert!(!pin.exists(supplier).unwrap());
        assert_eq!(
            pin.field(order.order.unwrap(), Order::ITEM).unwrap(),
            Disclosed::Withheld
        );
        let answer = pin.reduction::<Shipment>(carrier).unwrap();
        assert_eq!(answer, Whole::Undisclosed);
        (known, encode_column(&answer).unwrap().into_vec())
    };
    let (left, first) = world(1);
    let (right, second) = world(2);
    assert_ne!(left, right);
    assert_eq!(first, second);
}

#[test]
fn hidden_linked_pick_owner_returns_undisclosed_on_fold() {
    let home =
        worth_query_open::HomeBuilder::<Picks>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_released_fold::<Booked>()
            .open()
            .unwrap()
            .0;
    let owner = home.session(principal(&home, "keeper", OWNER)).unwrap();
    let reader = home.session(principal(&home, "clerk", VIEWER)).unwrap();
    let private = ScopeKey::named("private");
    grant(
        &home,
        ("supplier", owner.principal()),
        OWNER,
        GrantTarget::Scope(private),
    );
    let open = order(&owner, ScopeKey::DEFAULT);
    let sealed = order(&owner, private);
    let bundle = order(&owner, ScopeKey::DEFAULT);
    edit(
        &owner,
        [
            PickOp::RelateBundle {
                from: bundle,
                to: open,
            },
            PickOp::RelateBundle {
                from: bundle,
                to: sealed,
            },
        ],
    );
    let folds = |s: &Session<Picks>, root| {
        let pin = s.pin().unwrap();
        let mut live = s.live_fold::<Picked>(root).unwrap();
        let job = pin
            .compute_job(
                budget(100_000, 10_000_000),
                CancellationSource::new().token(),
            )
            .unwrap();
        let read = job.run(|j| j.fold::<Picked>(root));
        let writer = worth_query_ops::OpsHome::new(&home).memo_writer();
        let saved = job.run(|j| writer.persist_fold::<Picked>(j, root));
        let polled = job.run(|j| live.poll(j.work()));
        let polled = polled.map(|(frame, _)| {
            let Frame::Reset(answer) = frame else {
                panic!("{frame:?}")
            };
            answer
        });
        [read.map(|r| r.0), saved.map(|r| r.0), polled].map(|r| r.map_err(|e| e.to_string()))
    };
    let every = |answer: Whole<Count>| [(); 3].map(|()| Ok(answer));
    // The owner goes first, so its saved answers are there to leak.
    for (root, picks) in [(open, 1), (sealed, 1), (bundle, 3)] {
        assert_eq!(folds(&owner, root), every(Whole::Known(Count(picks))));
    }
    assert_eq!(folds(&reader, open), every(Whole::Known(Count(1))));
    for root in [sealed, bundle] {
        assert_eq!(folds(&reader, root), every(Whole::Undisclosed));
        // The declared release shows its count, and nothing else, to both.
        let shown = |s: &Session<Picks>| s.pin().unwrap().released_fold::<Booked>(root).unwrap();
        assert!(shown(&owner).is_some());
        assert_eq!(shown(&reader), shown(&owner));
    }
}
