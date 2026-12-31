//! A step of a path is told of by every row on the way to it, so its failure
//! is told only to a reader of them all.
use super::*;
use worth_query_open::{Below, Reached};

#[derive(WorthEntity)]
#[worth(name = "kit.crate")]
pub struct Crate {
    pub size: u64,
}

#[derive(WorthEntity)]
#[worth(name = "kit.order")]
pub struct Order {
    #[worth(weak_ref = "what is ordered")]
    pub holds: EntityRef<Crate>,
}

#[derive(WorthEntity)]
#[worth(name = "kit.item")]
pub struct Item {
    #[worth(weak_ref = "membership")]
    pub within: EntityRef<Crate>,
    /// The length of the note an unpacked item refuses with.
    pub missing: u64,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "kit.inner", from = Item, to = Crate, max_out = 1, cross_context)]
pub struct Inner {}

#[derive(WorthIndex)]
#[worth(name = "kit.items", on = Item, ordered(within))]
pub struct Items;

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "kit.unpacked")]
pub enum Unpacked {
    #[worth(say = "the item is missing: {note}")]
    Missing { note: Note },
}

#[derive(WorthSettledRow)]
#[worth(name = "kit.packed", key(order), witnessed_by(path))]
pub struct Packed {
    pub order: EntityRef<Order>,
    pub depth: u64,
}

#[derive(WorthPathProducer)]
#[worth(
    name = "kit.pack", refusal = Unpacked, root = Order, start = Order::HOLDS,
    inward = Inner, steps = Items, row = Packed, max_depth = 8, reads(Item::MISSING)
)]
pub struct Pack;

#[worth_query_host::action(name = "kit.seed_crate_and_item", writes(Crate, Item))]
pub fn seed_crate_and_item(
    d: &mut Draft<'_, Kit, SeedCrateAndItem>,
    scope: ScopeKey,
    missing: u64,
) -> Result<EntityRef<Crate>, Error> {
    let within = d.in_scope(SCOPE).insert(Crate { size: 1 })?;
    d.in_scope(scope).insert(Item { within, missing })?;
    Ok(within)
}

#[worth_query_host::action(name = "kit.program.insert_order", writes(Order))]
pub fn insert_order(
    d: &mut Draft<'_, Kit, InsertOrder>,
    scope: Option<u64>,
    holds: EntityRef<Crate>,
) -> Result<EntityRef<Order>, Error> {
    match scope {
        Some(s) => d
            .in_scope(ScopeKey::__from_raw_storage(s))
            .insert(Order { holds }),
        None => d.insert(Order { holds }),
    }
}

worth_program! {
    pub struct Kit;
    name: "kit.program",


    declare: [Items, Crate, Order, Item, Packed, SeedCrateAndItem, Pack, Inner, InsertOrder],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// What a clerk and a packer are refused with for ordering a crate that
/// holds one item in `scope`, missing with a note this long.
fn ordered(scope: ScopeKey, missing: u64) -> [Error; 2] {
    let home = worth_query_open::HomeBuilder::<Kit>::new(RamMedia::new(&RamDisk::new()), config())
        .bind_path_producer::<Pack>(
            |reads, at| match reads.read_field(at.step, Item::MISSING)? {
                0 => Ok(Some(Reached {
                    row: PackedOpen { depth: 1 },
                    below: Below::Declared,
                })),
                missing => Err(Unpacked::Missing {
                    note: note(missing),
                }
                .into()),
            },
        )
        .open()
        .unwrap()
        .0;
    let packer = principal(&home, "packer", OWNER);
    let elsewhere = GrantTarget::Scope(EDITED_ELSEWHERE[0]);
    grant(&home, ("packer elsewhere", packer), OWNER, elsewhere);
    let clerk = principal(&home, "clerk", CLERK);
    let packer = home.session(packer).unwrap();
    let (within, _) = packer
        .act(Run::fresh(SeedCrateAndItem { scope, missing }))
        .and_then(Acted::executed)
        .unwrap();
    [home.session(clerk).unwrap(), packer].map(|session| {
        session
            .act(Run::fresh(InsertOrder {
                scope: Some((SCOPE).get()),
                holds: within,
            }))
            .map(drop)
            .unwrap_err()
    })
}

#[test]
fn a_path_through_a_hidden_step_never_says_that_its_note_was_too_long() {
    let hidden = [5000, 6000].map(|missing| {
        let [clerk, packer] = ordered(EDITED_ELSEWHERE[0], missing);
        assert!(
            matches!(packer, ref e if e.code() == "HOST_PRODUCER_DEFECT"),
            "{packer:?}"
        );
        clerk
    });
    for told in &hidden {
        assert!(
            matches!(told, e if e.code() == "HOST_RELEASE_UNAVAILABLE"),
            "{told:?}"
        );
    }
    let [clerk, _] = ordered(SCOPE, 5000);
    assert!(
        matches!(
            worth_query_runtime::error_inner(&clerk),
            worth_query_runtime::ErrorInner::ProducerDefect {
                producer: "kit.pack",
                defect: ProducerDefect::RefusalTooLarge { .. },
                ..
            }
        ),
        "{clerk:?}"
    );
}
