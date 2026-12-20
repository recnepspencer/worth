//! Only the holder and links the reader may see enter a lineage.

use worth_authz::Ability;
use worth_id::{EntityId, ScopeKey};
use worth_relational::{
    MergePosture, NameInput, NameSpec, NamingBatch, OfEntity, SplitPosture, MAIN,
};

use super::fixture::{admit, home, principal, NAMES, NODE, SCOPE};

const OTHER: ScopeKey = ScopeKey::__from_raw_storage(2);

#[test]
fn an_invisible_split_successor_is_indistinguishable_from_no_split() {
    let home = home();
    let (reader, all) = (principal(1), principal(2));
    admit(&home, reader, SCOPE, &[Ability::Read]);
    admit(&home, all, OTHER, &[Ability::Read]);
    admit(&home, all, SCOPE, &[Ability::Read]);
    let ((parent, name), _) = home
        .act(MAIN, |tx| {
            let id = tx.create(NODE, 0, SCOPE)?;
            Ok((id, tx.name_entity(id, &NameSpec::new(NAMES, b"parent"))?.0))
        })
        .unwrap();
    let absent = home.view(MAIN, reader, None).unwrap();
    let part = EntityId::new(NODE, 200, 0);
    let before = absent.lineage_of(parent).unwrap().unwrap();
    assert_eq!(before.name, name);
    assert!(before.successors.is_empty());
    assert!(absent.lineage_of(part).unwrap().is_none());
    let (child, _) = home
        .act(MAIN, |tx| {
            tx.insert(part, 1, OTHER)?;
            let mut split = NamingBatch::new();
            split.split(
                NameInput::Existing(name),
                SplitPosture::KeepParent { keep: 0 },
                &[(0, parent), (1, part)],
            );
            Ok(tx.name(&split)?[0][1])
        })
        .unwrap();
    let hidden = home.view(MAIN, reader, None).unwrap();
    assert_eq!(hidden.lineage_of(parent).unwrap(), Some(before));
    assert_eq!(
        hidden.lineage_of(part).unwrap(),
        absent.lineage_of(part).unwrap()
    );
    let full = home.view(MAIN, all, None).unwrap();
    assert_eq!(
        full.lineage_of(parent).unwrap().unwrap().successors,
        [child]
    );
    assert_eq!(full.lineage_of(part).unwrap().unwrap().parents, [name]);
}

#[test]
fn merging_a_hidden_peer_into_a_kept_name_leaves_the_visible_lineage_unchanged() {
    let home = home();
    let reader = principal(1);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    let ((keeper, name), _) = home
        .act(MAIN, |tx| {
            let id = tx.create(NODE, 0, SCOPE)?;
            Ok((id, tx.name_entity(id, &NameSpec::new(NAMES, b"keeper"))?.0))
        })
        .unwrap();
    let before = home
        .view(MAIN, reader, None)
        .unwrap()
        .lineage_of(keeper)
        .unwrap()
        .unwrap();
    let (secret, _) = home
        .act(MAIN, |tx| {
            let peer = tx.create(NODE, 1, OTHER)?;
            let secret = tx.name_entity(peer, &NameSpec::new(NAMES, b"peer"))?.0;
            let mut batch = NamingBatch::new();
            batch.merge(
                &[NameInput::Existing(name), NameInput::Existing(secret)],
                MergePosture::KeepParent(NameInput::Existing(name)),
                keeper,
            );
            tx.name(&batch)?;
            Ok(secret)
        })
        .unwrap();
    assert_eq!(
        home.view(MAIN, reader, None)
            .unwrap()
            .lineage_of(keeper)
            .unwrap(),
        Some(before)
    );
    admit(&home, reader, OTHER, &[Ability::Read]);
    assert_eq!(
        home.view(MAIN, reader, None)
            .unwrap()
            .resolve(secret, worth_relational::NameSelection::Exact)
            .unwrap(),
        worth_relational::ResolvedName::Exact(keeper)
    );
}

#[test]
fn a_merge_discloses_only_parents_whose_last_holders_are_visible() {
    let home = home();
    let reader = principal(1);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    let ((merged, visible, secret), _) = home
        .act(MAIN, |tx| {
            let left = tx.create(NODE, 0, SCOPE)?;
            let right = tx.create(NODE, 1, OTHER)?;
            let merged = tx.create(NODE, 0, SCOPE)?;
            let visible = tx.name_entity(left, &NameSpec::new(NAMES, b"left"))?.0;
            let secret = tx.name_entity(right, &NameSpec::new(NAMES, b"right"))?.0;
            let mut names = NamingBatch::<OfEntity>::new();
            names.merge(
                &[NameInput::Existing(visible), NameInput::Existing(secret)],
                MergePosture::MintNew,
                merged,
            );
            tx.name(&names)?;
            Ok((merged, visible, secret))
        })
        .unwrap();
    let lineage = || {
        home.view(MAIN, reader, None)
            .unwrap()
            .lineage_of(merged)
            .unwrap()
            .unwrap()
    };
    assert_eq!(lineage().parents, [visible]);
    admit(&home, reader, OTHER, &[Ability::Read]);
    let mut both = [visible, secret];
    both.sort_unstable();
    assert_eq!(lineage().parents, both);
}
