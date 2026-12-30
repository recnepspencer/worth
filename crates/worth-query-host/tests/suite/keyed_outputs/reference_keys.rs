use crate::suite::lean_vectors::{definition, numbers};
use std::collections::BTreeSet;
use worth_query_decl::WorthKey;
use worth_value::InlineBytes;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthKey)]
#[worth(key="x.y",version=258,life=owner)]
struct Digit(u8);

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthKey)]
#[worth(key="x.compound",version=1,life=owner)]
struct Compound(Option<Digit>, [Option<u8>; 2], bool);

#[test]
fn small_keys_are_distinct() {
    let values = [None, Some(0), Some(1), Some(255)];
    let mut seen = BTreeSet::new();
    for a in values {
        for b in values {
            for c in values {
                for sign in [false, true] {
                    let key = Compound(a.map(Digit), [b, c], sign);
                    let bytes = key.encode_key().unwrap();
                    assert_eq!(Compound::decode_key(&bytes).unwrap(), key);
                    assert!(seen.insert(bytes));
                }
            }
        }
    }
    assert_eq!(seen.len(), 128);
}

#[test]
fn layout_vector_matches_the_admitted_key_and_rejects_corruption() {
    let lean = include_str!("../../../../../proofs/lean/relational/ReferenceAdmission.lean");
    let bytes = Digit(7).encode_key().unwrap();
    let wire = bytes.as_bytes();
    assert_eq!(
        wire.iter().copied().map(u64::from).collect::<Vec<_>>(),
        numbers(definition(lean, "layoutVector"))
    );
    for offset in 0..wire.len() - 1 {
        let mut broken = wire.to_vec();
        broken[offset] ^= 1;
        assert!(Digit::decode_key(&InlineBytes::try_new(broken).unwrap()).is_err());
        assert!(Digit::decode_key(&InlineBytes::try_new(&wire[..offset]).unwrap()).is_err());
    }
    let mut extra = wire.to_vec();
    extra.push(0);
    assert!(Digit::decode_key(&InlineBytes::try_new(extra).unwrap()).is_err());
}
