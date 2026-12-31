//! A historical pin is fenced row by row by the head's rights, so a lot
//! deleted since stays visible on its earlier side while the entry that
//! owned it has inherited a denial. The lot's change then names its owner
//! `Undisclosed`, as `ClassOwnerProjection.lean`'s `withheld_owner_vector`
//! proves, and never the withheld entry.

use worth_query_decl::{Ability, EntityId, Rights};
use worth_query_host::{Acted, ChangeKind, Grant, GrantTarget, Run, SnapshotRead};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::ClassOwner;
use worth_query_ops::OpsReadExt;
use worth_query_ops::PinnedSnapshotOpsExt;

use super::{Catalog, Edit, Entry, Lot, Parent};
use crate::suite::fixture::{config, principal, EDITOR, VIEWER};
use crate::suite::lean_vectors::{items, vector};

const LEAN: &str =
    include_str!("../../../../../proofs/lean/HostSoundness/ClassOwnerProjection.lean");

fn entry(sku: i64) -> Entry {
    Entry {
        sku,
        active: true,
        price: 3,
        cost: 1,
    }
}

/// An owner as the Lean vector writes it, `rows` being its rows 0 and 1.
fn lean(owner: Option<ClassOwner>, rows: [EntityId; 2]) -> String {
    let id = |of| {
        rows.iter()
            .position(|&row| row == of)
            .map_or("?".to_owned(), |at| at.to_string())
    };
    match owner {
        None => "none".to_owned(),
        Some(ClassOwner::Root(of)) => format!("some (.root {})", id(of)),
        Some(ClassOwner::OwnedBy(of)) => format!("some (.ownedBy {})", id(of)),
        Some(ClassOwner::Unclassed) => "some .unclassed".to_owned(),
        Some(ClassOwner::Undisclosed) => "some .undisclosed".to_owned(),
    }
}

#[test]
fn a_deleted_lot_whose_entry_inherited_a_denial_names_no_owner() {
    let home =
        worth_query_open::HomeBuilder::<Catalog>::new(RamMedia::new(&RamDisk::new()), config())
            .open()
            .unwrap()
            .0;
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let who = editor.principal();
    let ((owner, supplier, lot), _) = editor
        .act(Run::fresh(who, Edit {}), |w, _| {
            let owner = w.insert(entry(0))?;
            let supplier = w.insert(entry(1))?;
            let lot = w.insert(Lot {
                parent: owner,
                units: 2,
                value: 0,
            })?;
            Ok((owner, supplier, lot))
        })
        .and_then(Acted::executed)
        .unwrap();
    let reader = principal(&home, "viewer", VIEWER);
    home.govern(|tx| {
        tx.grant(&Grant::deny(
            worth_query_host::grant_named(b"supplier"),
            reader,
            Rights::of(&[Ability::Read]),
            GrantTarget::Entity(supplier.id()),
        ))
    })
    .unwrap();
    let reader = home.session(reader).unwrap();
    let before = reader.pin().unwrap();
    assert_eq!(
        before.class_owner(lot.id()).unwrap(),
        ClassOwner::OwnedBy(owner.id())
    );

    editor
        .act(Run::fresh(who, Edit {}), |w, _| {
            w.delete(lot)?;
            w.relate::<Parent>(owner, supplier)
        })
        .and_then(Acted::executed)
        .unwrap();
    let after = reader.pin().unwrap();
    assert!(
        !after.exists(owner).unwrap(),
        "the entry inherits the denial"
    );

    let changes = after.diff_from(&before).unwrap();
    let removed = changes
        .iter()
        .find(|change| change.entity == lot.id())
        .expect("the lot's deletion is disclosed");
    assert_eq!(removed.kind, ChangeKind::Removed);
    let proved = items(vector(LEAN, "withheld_owner_vector"));
    let rows = [lot.id(), owner.id()];
    let owners = [removed.before_owner, removed.after_owner];
    assert_eq!(owners.map(|side| lean(side, rows)), [proved[0], proved[1]]);
    assert!(
        changes.iter().all(|change| change.entity != owner.id()
            && change.before_owner != Some(ClassOwner::OwnedBy(owner.id()))),
        "nothing names the withheld entry: {changes:?}"
    );
}
