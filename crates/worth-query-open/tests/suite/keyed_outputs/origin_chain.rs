//! A nonempty path has a required first hop and a bounded suffix. A weak
//! substitution exercises origin admission independently of membership.
use super::*;
use crate::suite::fixture::OWNER;
use std::collections::BTreeSet;
use worth_query_decl::lowering::WorthKey;
use worth_query_decl::{BoundedVec, WorthGroup, WorthKey};

#[derive(WorthEntity)]
#[worth(name = "route.book")]
pub struct Book {
    pub number: u64,
}
#[derive(WorthEntity)]
#[worth(name="route.generator",disclosed_with=Book)]
pub struct Generator {
    pub book: EntityRef<Book>,
    pub path: u64,
    pub slot: u32,
    #[worth(weak_ref = "a proposed replacement may be unavailable")]
    pub substitute: Option<EntityRef<Generator>>,
}
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthKey)]
#[worth(name = "route.hop", version = 1)]
pub struct Hop(EntityRef<Generator>, u32);
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthKey)]
#[worth(name = "route.chain", version = 1)]
pub struct Chain(Hop, BoundedVec<Hop, 2>, Option<Hop>);
#[derive(WorthEntity)]
#[worth(name="route.item",disclosed_with=Book,via=book,emitted_key=Chain)]
pub struct Item {
    pub book: EntityRef<Book>,
    pub number: u64,
}
#[derive(WorthGroup)]
#[worth(name="route.path",groups(Generator by (Generator::PATH)))]
pub struct Path;
#[derive(WorthProducer)]
#[worth(name="route.build",subject=Path,output=u64,emits(Item),reads(Generator::{SLOT,SUBSTITUTE}))]
pub struct Build;
#[derive(Clone, Debug, Eq, PartialEq, worth_query_decl::WorthBinaryValue)]
#[worth(name = "route.op")]
#[repr(u8)]
pub enum RouteOp {
    Seed = 1,
    DeleteGenerator {
        generator: EntityRef<Generator>,
    } = 2,
    InsertGenerator {
        book: EntityRef<Book>,
        slot: u32,
    } = 3,
    ReplaceAndRetire {
        book: EntityRef<Book>,
        slot: u32,
        origin: EntityRef<Generator>,
    } = 4,
}

#[derive(Debug, Default, Clone, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.route_out",version=1,life=owner)]
pub struct RouteOut {
    pub book: Option<EntityRef<Book>>,
    pub gens: worth_query_decl::BoundedVec<EntityRef<Generator>, 4096>,
    pub foreign: Option<EntityRef<Generator>>,
}

#[worth_query_host::action(name = "route.edit", writes(Book, Generator))]
pub fn edit(
    d: &mut worth_query_host::Draft<'_, Routes, Edit>,
    op: RouteOp,
) -> Result<RouteOut, Error> {
    let mut out = RouteOut::default();
    match op {
        RouteOp::Seed => {
            let book = d.insert(Book { number: 1 })?;
            let other = d.insert(Book { number: 2 })?;
            let foreign = d.insert(generator(other, 0))?;
            out.book = Some(book);
            out.foreign = Some(foreign);
            for n in 1..=3 {
                out.gens.try_push(d.insert(generator(book, n))?)?;
            }
        }
        RouteOp::DeleteGenerator { generator } => d.delete(generator)?,
        RouteOp::InsertGenerator { book, slot } => {
            out.gens.try_push(d.insert(generator(book, slot))?)?;
        }
        RouteOp::ReplaceAndRetire { book, slot, origin } => {
            let mut replacement = generator(book, slot);
            replacement.substitute = Some(origin);
            d.insert(replacement)?;
            d.delete(origin)?;
        }
    }
    Ok(out)
}
#[worth_query_decl::listing(name="route.items",from=Item,public,order_by(number))]
pub struct Items;
#[worth_query_host::action(
    name = "route.core.set_generator_substitute",
    writes(Generator::SUBSTITUTE)
)]
pub fn set_generator_substitute(
    d: &mut worth_query_host::Draft<'_, Routes, SetGeneratorSubstitute>,
    row: worth_query_decl::EntityRef<Generator>,
    value: Option<EntityRef<Generator>>,
) -> Result<(), worth_query_host::Error> {
    d.set(row, Generator::SUBSTITUTE, value)
}

worth_program! {
    pub struct Routes;
    name:"route.core",

    declare: [Book,Generator,Item, Build, Edit, Items, SetGeneratorSubstitute],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn generator(book: EntityRef<Book>, slot: u32) -> Generator {
    Generator {
        book,
        path: 1,
        slot,
        substitute: None,
    }
}
#[test]
fn every_hop_controls_disclosure_retirement_and_recreation() {
    let home =
        worth_query_open::HomeBuilder::<Routes>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_row_producer::<Build>(|r, g, rows| {
                let mut hops = Vec::new();
                for id in r.members(&g)? {
                    let slot = r.read_field(id, Generator::SLOT)?;
                    let origin = r.read_field(id, Generator::SUBSTITUTE)?.unwrap_or(id);
                    hops.push(Hop(origin, slot));
                }
                hops.sort_by_key(|h| h.1);
                if let [a, b, c] = hops.as_slice() {
                    let key = Chain(
                        a.clone(),
                        BoundedVec::new(vec![b.clone(), c.clone()]).unwrap(),
                        None,
                    );
                    rows.put(key, NewItem { number: g.key().0 })?;
                }
                Ok(hops.len() as u64)
            })
            .open()
            .unwrap()
            .0;
    let who = principal(&home, "writer", OWNER);
    let s = home.session(who).unwrap();
    let seeded = s.act(Edit { op: RouteOp::Seed }).unwrap();
    let book = seeded.book.unwrap();
    let mut ids = [seeded.gens[0], seeded.gens[1], seeded.gens[2]];
    let foreign = seeded.foreign.unwrap();
    let items = || {
        s.pin()
            .unwrap()
            .query(Items)
            .unwrap()
            .rows()
            .iter()
            .map(|r| r.id().unwrap())
            .collect::<Vec<_>>()
    };
    let mut seen = BTreeSet::new();
    for (i, id) in ids.iter_mut().enumerate() {
        let before = s.pin().unwrap().commit();
        let old = items();
        assert_eq!(old.len(), 1);
        assert!(seen.insert(old[0]));
        let refused = s.act(SetGeneratorSubstitute {
            row: *id,
            value: Some(foreign),
        });
        assert!(
            matches!(
                refused,
                Err(ref __e) if __e.code() == "HOST_PRODUCER_DEFECT"),
            "{refused:?}"
        );
        assert_eq!(before, s.pin().unwrap().commit());
        // Visible at write time, retired before settlement. The producer
        // must still reject this stale origin at every position in the key.
        let stale = s
            .act(Edit {
                op: RouteOp::ReplaceAndRetire {
                    book,
                    slot: i as u32 + 1,
                    origin: *id,
                },
            })
            .unwrap_err();
        assert_eq!(stale.code(), "HOST_PRODUCER_DEFECT", "{stale:?}");
        assert_eq!(before, s.pin().unwrap().commit());
        s.act(Edit {
            op: RouteOp::DeleteGenerator { generator: *id },
        })
        .unwrap();
        assert!(items().is_empty());
        let retired = *id;
        *id = s
            .act(Edit {
                op: RouteOp::InsertGenerator {
                    book,
                    slot: i as u32 + 1,
                },
            })
            .unwrap()
            .gens[0];
        assert_ne!(*id, retired);
        assert!(s.pin().unwrap().get_row(old[0]).unwrap().is_none());
        // A fresh write naming an already retired row stops in the draft.
        let before = s.pin().unwrap().commit();
        let stale = s
            .act(SetGeneratorSubstitute {
                row: *id,
                value: Some(retired),
            })
            .unwrap_err();
        assert_eq!(stale.code(), "HOST_NOT_FOUND", "{stale:?}");
        assert_eq!(before, s.pin().unwrap().commit());
    }
    assert!(seen.insert(items()[0]));
    let [a, b, c] = ids.map(|id| Hop(id, 7));
    let mut encoded = BTreeSet::new();
    for suffix in [
        vec![],
        vec![b.clone()],
        vec![b.clone(), c.clone()],
        vec![c.clone(), b.clone()],
        vec![b.clone(), Hop(c.0, 8)],
    ] {
        for tail in [None, Some(a.clone())] {
            let key = Chain(a.clone(), BoundedVec::new(suffix.clone()).unwrap(), tail);
            let bytes = key.encode_key().unwrap();
            assert_eq!(Chain::decode_key(&bytes).unwrap(), key);
            let mut origins = Vec::new();
            key.visit_authored_origins(&mut |_, id| origins.push(id));
            assert_eq!(
                origins,
                std::iter::once(&key.0)
                    .chain(&suffix)
                    .chain(&key.2)
                    .map(|hop| hop.0.id())
                    .collect::<Vec<_>>()
            );
            assert!(encoded.insert(bytes));
        }
    }
    use worth_query_decl::lowering::{decode_admitted, encode_column, DecodeBudget};
    use worth_query_decl::WorthBinaryValue;
    let too_many = vec![a, b, c];
    assert!(BoundedVec::<Hop, 2>::new(too_many.clone()).is_err());
    // A valid list body under the bounded column tag still has to meet N.
    let mut bytes = encode_column(&too_many).unwrap().into_vec();
    bytes[..8].copy_from_slice(&BoundedVec::<Hop, 2>::FINGERPRINT.wire_tag().to_le_bytes());
    assert!(decode_admitted::<BoundedVec<Hop, 2>>(&bytes, DecodeBudget::STORED).is_err());
}
