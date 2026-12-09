//! Persistent names are minted deterministically from a parent, a typed role
//! and a canonical discriminator, and change when any of them changes.

use worth_query_decl::{NameKey, PersistentNameId, WorthNameDiscriminator, WorthNameRole};

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(namespace = "outline.parts")]
#[repr(u16)]
pub enum Part {
    Heading = 1,
    Paragraph = 2,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthNameDiscriminator)]
#[worth(namespace = "outline.ordinal", role = Part)]
pub struct Ordinal {
    pub index: u32,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthNameDiscriminator)]
#[worth(namespace = "outline.position", role = Part)]
pub struct Position {
    pub index: u32,
}

fn key(part: Part, index: u32) -> NameKey {
    NameKey::new(part, &Ordinal { index }).expect("an ordinal encodes")
}

fn hex(name: PersistentNameId) -> String {
    name.to_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Names are persisted, so these vectors pin the minting construction: any
/// change to it renames every stored part.
#[test]
fn persistent_names_are_deterministic_across_runs_and_machines() {
    let root = key(Part::Heading, 3).name_under(None);
    assert_eq!(root, key(Part::Heading, 3).name_under(None));
    assert_eq!(
        hex(root),
        "35a617660cf03fb434a0fdabe0dcbe8a8801babdac929db8e7dee6c825429c67"
    );
    let child = key(Part::Paragraph, 0).name_under(Some(root));
    assert_eq!(
        hex(child),
        "a9a20fd50d8644df559c15218ff00561eb56684b20a5f71f74fb6f20d96a973f"
    );
    assert_eq!(key(Part::Paragraph, 0).role_tag(), 2);
}

#[test]
fn persistent_names_change_with_parent_role_and_discriminator() {
    let parent = key(Part::Heading, 1).name_under(None);
    let other_parent = key(Part::Heading, 2).name_under(None);
    let base = key(Part::Paragraph, 4);
    let names = [
        base.name_under(None),
        base.name_under(Some(parent)),
        base.name_under(Some(other_parent)),
        key(Part::Heading, 4).name_under(Some(parent)),
        key(Part::Paragraph, 5).name_under(Some(parent)),
        NameKey::new(Part::Paragraph, &Position { index: 4 })
            .expect("a position encodes")
            .name_under(Some(parent)),
    ];
    for (index, name) in names.iter().enumerate() {
        assert!(
            names[index + 1..].iter().all(|other| other != name),
            "name {index} collides"
        );
    }
}

#[test]
fn persistent_name_roles_keep_their_explicit_tags() {
    assert_eq!(Part::NAMESPACE, "outline.parts");
    assert_eq!(Part::ROLES, [(1, "Heading"), (2, "Paragraph")]);
    assert_eq!(Part::from_tag(2), Some(Part::Paragraph));
    assert_eq!(Part::from_tag(3), None);
    assert!(key(Part::Heading, 1) < key(Part::Paragraph, 0));
}
