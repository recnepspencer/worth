//! Feed one bucket to the same discriminator used on claim and lookup.
//! No test hash function is installed in the production directory.
#[path = "../../../src/constraints/unique/bucket.rs"]
mod bucket;

use worth_id::{EntityId, TableId};
use worth_relational::Error;
use worth_value::InlineBytes;

#[test]
fn equal_digest_candidates_are_separated_by_the_complete_address() {
    let table = TableId::new(2);
    let owner = EntityId::new(TableId::new(1), 1, 1);
    let next = EntityId::new(owner.table(), 1, 2);
    let a = EntityId::new(table, 1, 1);
    let b = EntityId::new(table, 2, 1);
    let c = EntityId::new(table, 3, 1);
    let prefix = InlineBytes::try_new(*b"abc").unwrap();
    let longer = InlineBytes::try_new(*b"abc\0").unwrap();
    let address = |id| {
        if id == a {
            Ok((owner, prefix.clone()))
        } else if id == b {
            Ok((owner, longer.clone()))
        } else if id == c {
            Ok((next, prefix.clone()))
        } else {
            Err(Error::Corrupt("missing ownership"))
        }
    };
    for mut ids in [vec![a, b, c], vec![c, b, a]] {
        for id in [a, b, c] {
            let (root, key) = address(id).unwrap();
            let mut candidates = ids.clone();
            bucket::retain(&mut candidates, table, root, &key, address).unwrap();
            assert_eq!(candidates, [id]);
        }
        let mut missing = ids.clone();
        bucket::retain(&mut missing, table, next, &longer, address).unwrap();
        assert!(missing.is_empty());
        ids.push(EntityId::new(table, 4, 1));
        assert!(matches!(
            bucket::retain(&mut ids, table, owner, &prefix, address),
            Err(Error::Corrupt(_))
        ));
    }
}
