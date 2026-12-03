//! A path's identity is its component text sequence: equality, ordering,
//! hashing, `Debug` and both serialized forms agree with the plain
//! `Vec<String>` spelling whether the path holds one key inline or shares a
//! nested component slice.
use super::*;
use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};

fn path(fields: &[&str]) -> CanonicalFieldPath {
    CanonicalFieldPath::new(fields.iter().map(|field| FieldKey::new(*field).unwrap())).unwrap()
}

fn text(fields: &[&str]) -> Vec<String> {
    fields.iter().map(|field| field.to_string()).collect()
}

const PATHS: [&[&str]; 4] = [&["a"], &["a", "b"], &["b"], &["a", "b", "c"]];

#[test]
fn path_identity_matches_its_component_text_sequence() {
    let hasher = BuildHasherDefault::<DefaultHasher>::default();
    for left in PATHS {
        let encoded = serde_json::to_string(&path(left)).unwrap();
        assert_eq!(encoded, serde_json::to_string(&text(left)).unwrap());
        let rmp = rmp_serde::to_vec(&path(left)).unwrap();
        assert_eq!(rmp, rmp_serde::to_vec(&text(left)).unwrap());
        assert_eq!(
            rmp_serde::from_slice::<CanonicalFieldPath>(&rmp).unwrap(),
            path(left)
        );
        assert_eq!(
            serde_json::from_str::<CanonicalFieldPath>(&encoded).unwrap(),
            path(left)
        );
        assert_eq!(hasher.hash_one(path(left)), hasher.hash_one(text(left)));
        for right in PATHS {
            assert_eq!(path(left).cmp(&path(right)), text(left).cmp(&text(right)));
        }
    }
    assert_eq!(
        format!("{:?}", path(&["a", "b"])),
        r#"CanonicalFieldPath([FieldKey("a"), FieldKey("b")])"#
    );
    assert_eq!(
        CanonicalFieldPath::single(FieldKey::new("a").unwrap()),
        path(&["a"])
    );
}
