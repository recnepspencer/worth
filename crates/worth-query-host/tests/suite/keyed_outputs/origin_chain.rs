//! A nonempty path has a required first hop and a bounded suffix. A weak
//! substitution exercises origin admission independently of membership.
use super::*;
use crate::suite::fixture::OWNER;
use std::collections::BTreeSet;
use worth_query_decl::lowering::WorthKey;
use worth_query_decl::{BoundedVec, WorthGroup, WorthKey};
use worth_query_host::SnapshotRead;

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
#[derive(WorthAction)]
#[worth(name = "route.edit", writes(Book, Generator))]
pub struct Edit {}
#[derive(WorthQuery)]
#[worth(name="route.items",from=Item,public,order_by(number))]
pub struct Items;
worth_program! {
    pub struct Routes;
    name:"route.core",

    declare: [Book,Generator,Item, Build, Edit, Items],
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
    let home = Home::<Routes>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce_rows::<Build>(|r, g, rows| {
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
    let ((book, mut ids, foreign), _) = s
        .act(Run::fresh(who, Edit {}), |d, _| {
            let book = d.insert(Book { number: 1 })?;
            let other = d.insert(Book { number: 2 })?;
            let foreign = d.insert(generator(other, 0))?;
            let mut hop = |n| d.insert(generator(book, n));
            Ok((book, [hop(1)?, hop(2)?, hop(3)?], foreign))
        })
        .and_then(Acted::executed)
        .unwrap();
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
        let refused = s
            .act(Run::fresh(who, Edit {}), |d, _| {
                d.set(*id, Generator::SUBSTITUTE, Some(foreign))
            })
            .and_then(Acted::executed);
        assert!(
            matches!(
                refused,
                Err(Error::ProducerDefect {
                    defect: ProducerDefect::OutsideClass,
                    ..
                })
            ),
            "{refused:?}"
        );
        assert_eq!(before, s.pin().unwrap().commit());
        s.act(Run::fresh(who, Edit {}), |d, _| d.delete(*id))
            .and_then(Acted::executed)
            .unwrap();
        assert!(items().is_empty());
        let retired = *id;
        *id = s
            .act(Run::fresh(who, Edit {}), |d, _| {
                d.insert(generator(book, i as u32 + 1))
            })
            .and_then(Acted::executed)
            .unwrap()
            .0;
        assert_ne!(*id, retired);
        assert!(s.pin().unwrap().get_row(old[0]).unwrap().is_none());
        let stale = s
            .act(Run::fresh(who, Edit {}), |d, _| {
                d.set(*id, Generator::SUBSTITUTE, Some(retired))
            })
            .and_then(Acted::executed);
        assert!(
            matches!(
                stale,
                Err(Error::ProducerDefect {
                    defect: ProducerDefect::OutsideClass,
                    ..
                })
            ),
            "{stale:?}"
        );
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
