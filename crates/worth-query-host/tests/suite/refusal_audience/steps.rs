//! A step of a path is told of by every row on the way to it, so its failure
//! is told only to a reader of them all.
use super::*;
use worth_query_host::{Below, Reached};

#[derive(WorthSchema)]
#[worth(entity = "kit.crate")]
pub struct Crate {
    pub size: u64,
}

#[derive(WorthSchema)]
#[worth(entity = "kit.order")]
pub struct Order {
    #[worth(weak_ref = "what is ordered")]
    pub holds: EntityRef<Crate>,
}

#[derive(WorthSchema)]
#[worth(entity = "kit.item")]
pub struct Item {
    #[worth(weak_ref = "membership")]
    pub within: EntityRef<Crate>,
    /// The length of the note an unpacked item refuses with.
    pub missing: u64,
}

#[derive(WorthSchema)]
#[worth(relation = "kit.inner", from = Item, to = Crate, max_out = 1, cross_context)]
pub struct Inner {}

#[derive(WorthManagedIndex)]
#[worth(index = "kit.items", on = Item, ordered(within))]
pub struct Items;

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(namespace = "kit.unpacked")]
pub enum Unpacked {
    #[worth(say = "the item is missing: {note}")]
    Missing { note: Note },
}

#[derive(WorthSettledRow)]
#[worth(settled = "kit.packed", key(order), witnessed_by(path))]
pub struct Packed {
    pub order: EntityRef<Order>,
    pub depth: u64,
}

#[derive(WorthPathProducer)]
#[worth(
    paths = "kit.pack", refusal = Unpacked, root = Order, start = Order::HOLDS,
    inward = Inner, steps = Items, row = Packed, max_depth = 8, reads(Item::MISSING)
)]
pub struct Pack;

#[derive(WorthAction)]
#[worth(action = "kit.fill", writes(Crate, Order, Item, Inner))]
pub struct Fill {}

worth_program! {
    pub struct Kit;
    name: "kit.program", entities: [Crate, Order, Item], relations: [Inner], indexes: [Items],
    settled: [Packed], path_producers: [Pack], actions: [Fill],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// What a clerk and a packer are refused with for ordering a crate that
/// holds one item in `scope`, missing with a note this long.
fn ordered(scope: ScopeKey, missing: u64) -> [Error; 2] {
    let home = Home::<Kit>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce_paths::<Pack>(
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
        .act(Run::fresh(packer.principal(), Fill {}), |d, _| {
            let within = d.in_scope(SCOPE).insert(Crate { size: 1 })?;
            d.in_scope(scope).insert(Item { within, missing })?;
            Ok(within)
        })
        .and_then(Acted::executed)
        .unwrap();
    [home.session(clerk).unwrap(), packer].map(|session| {
        session
            .act(Run::fresh(session.principal(), Fill {}), |d, _| {
                d.in_scope(SCOPE).insert(Order { holds: within })
            })
            .map(drop)
            .unwrap_err()
    })
}

#[test]
fn a_path_through_a_hidden_step_never_says_that_its_note_was_too_long() {
    let hidden = [5000, 6000].map(|missing| {
        let [clerk, packer] = ordered(EDITED_ELSEWHERE[0], missing);
        assert!(matches!(packer, Error::ProducerDefect { .. }), "{packer:?}");
        clerk
    });
    for told in &hidden {
        assert!(matches!(told, Error::ReleaseUnavailable), "{told:?}");
    }
    let [clerk, _] = ordered(SCOPE, 5000);
    assert!(
        matches!(
            clerk,
            Error::ProducerDefect {
                producer: "kit.pack",
                defect: ProducerDefect::RefusalTooLarge { .. },
                ..
            }
        ),
        "{clerk:?}"
    );
}
