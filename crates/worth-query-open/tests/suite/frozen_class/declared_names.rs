use super::*;
use worth_query_ops::OpsDraftExt;
use worth_query_ops::{OpsDraftAdvancedExt, PinnedSnapshotOpsExt};

#[test]
fn persistent_names_cannot_change_while_a_class_is_frozen() {
    let home = open(&RamDisk::new());
    let s = home.session(principal(&home, "editor", OWNER)).unwrap();
    let a = edit(&s, create).unwrap();
    let b = edit(&s, create).unwrap();
    let c = edit(&s, create).unwrap();
    let (named, parent, unnamed) = edit(&s, |w| {
        let named = w.name_entity(a.note, "catalog.notes", b"first")?.0;
        let parent = w.name_entity(a.section, "catalog.sections", b"parent")?.0;
        let unnamed = w.insert(Note {
            section: a.section,
            number: 2,
        })?;
        Ok((named, parent, unnamed))
    })
    .unwrap();
    let mut batch = NamingBatch::new();
    batch.preserve(NameInput::Existing(named), b.note.id());
    let parts = [
        (Ordinal { index: 1 }, b.section),
        (Ordinal { index: 2 }, c.section),
    ];
    state(&s, &a, ItemState::Released);
    let before = s.pin().unwrap().commit();
    frozen(edit(&s, |w| w.rename(&batch)), a.item.id());
    frozen(
        edit(&s, |w| {
            w.split_entity::<Sections, _>(parent, Role::Part, &parts)
        }),
        a.item.id(),
    );
    frozen(
        edit(&s, |w| w.name_entity(unnamed, "catalog.notes", b"second")),
        a.item.id(),
    );
    assert_eq!(s.pin().unwrap().commit(), before);
    state(&s, &a, ItemState::Draft);
    edit(&s, |w| w.rename(&batch)).unwrap();
    assert_eq!(s.pin().unwrap().name_of(b.note.id()).unwrap(), Some(named));
    edit(&s, |w| {
        w.split_entity::<Sections, _>(parent, Role::Part, &parts)
    })
    .unwrap();
    edit(&s, |w| w.name_entity(unnamed, "catalog.notes", b"second")).unwrap();
}

#[test]
fn declared_names_stay_on_their_table_and_keep_their_identity_across_branch_absorption() {
    let home = open(&RamDisk::new());
    let s = home.session(principal(&home, "editor", OWNER)).unwrap();
    let a = edit(&s, create).unwrap();
    let b = edit(&s, create).unwrap();
    let (first, second) = edit(&s, |w| {
        Ok((
            w.name_entity(a.note, "catalog.notes", b"first")?.0,
            w.name_entity(b.note, "catalog.notes", b"second")?.0,
        ))
    })
    .unwrap();
    let pick = s.pin().unwrap().named::<Notes>(a.note).unwrap();
    let mut wrong = NamingBatch::new();
    wrong.preserve(NameInput::Existing(first), a.section.id());
    let refusal = edit(&s, |w| w.rename(&wrong)).unwrap_err();
    assert!(
        matches!(worth_query_runtime::error_into_inner(refusal), worth_query_runtime::ErrorInner::Relational(inner)
        if matches!(*inner, worth_relational::Error::UnknownName(id) if id == first.id()))
    );

    let branches = s.branches();
    let feature = branches.create("absorb").unwrap();
    branches.switch(feature).unwrap();
    let mut absorb = NamingBatch::new();
    absorb.merge(
        &[NameInput::Existing(first), NameInput::Existing(second)],
        MergePosture::KeepParent(NameInput::Existing(first)),
        a.note.id(),
    );
    edit(&s, |w| w.rename(&absorb)).unwrap();
    branches.switch(MAIN).unwrap();
    edit(&s, |w| w.set(a.item, Item::REVISION, 2)).unwrap();
    branches.merge_branch(feature, None, None).unwrap();
    let pin = s.pin().unwrap();
    assert_eq!(pin.named::<Notes>(a.note).unwrap(), pick);
    assert_eq!(pin.name_of(b.note.id()).unwrap(), None);

    // Absorption consumes the occurrence even without typed split roles.
    let reuse = edit(&s, |w| w.name_entity(b.note, "catalog.notes", b"second")).unwrap_err();
    assert!(
        matches!(worth_query_runtime::error_into_inner(reuse), worth_query_runtime::ErrorInner::Relational(inner)
        if matches!(*inner, worth_relational::Error::Naming("a split or merge consumed this name")))
    );
    assert_eq!(s.pin().unwrap().commit(), pin.commit());
    assert_eq!(s.pin().unwrap().name_of(b.note.id()).unwrap(), None);
}

#[test]
fn a_name_only_change_is_checked_in_previews_and_at_landing() {
    for forward in [true, false] {
        let home = open(&RamDisk::new());
        let s = home.session(principal(&home, "editor", OWNER)).unwrap();
        let rows = edit(&s, create).unwrap();
        let branches = s.branches();
        if forward {
            state(&s, &rows, ItemState::Released);
        }
        let feature = branches.create("name").unwrap();
        branches.switch(feature).unwrap();
        if forward {
            state(&s, &rows, ItemState::Draft);
        }
        edit(&s, |w| w.name_entity(rows.note, "catalog.notes", b"new")).unwrap();
        branches.switch(MAIN).unwrap();
        if !forward {
            state(&s, &rows, ItemState::Released);
        }
        let before = s.pin().unwrap().commit();
        frozen(
            branches.review(worth_query_host::ReviewTarget::Merge(feature)),
            rows.item.id(),
        );
        frozen(branches.merge_branch(feature, None, None), rows.item.id());
        assert_eq!(s.pin().unwrap().commit(), before);
        assert_eq!(s.pin().unwrap().name_of(rows.note.id()).unwrap(), None);
    }
}
