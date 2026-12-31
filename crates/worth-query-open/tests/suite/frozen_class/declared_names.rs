use super::*;
use worth_query_ops::PinnedSnapshotOpsExt;

#[test]
fn persistent_names_cannot_change_while_a_class_is_frozen() {
    let home = open(&RamDisk::new());
    let s = home.session(principal(&home, "editor", OWNER)).unwrap();
    let a = create(&s).unwrap();
    let b = create(&s).unwrap();
    let c = create(&s).unwrap();
    let (named, _parent, unnamed) = act(
        &s,
        SetupNames {
            note: a.note,
            section: a.section,
        },
    )
    .unwrap();
    state(&s, a.item, ItemState::Released);
    let before = s.pin().unwrap().commit();
    frozen(
        act(
            &s,
            PreserveName {
                slot: 1,
                target_bytes: worth_query_decl::InlineBytes::new(b.note.id().to_le_bytes())
                    .unwrap(),
            },
        ),
        a.item.id(),
    );
    frozen(
        act(
            &s,
            SplitSections {
                parent_slot: 2,
                first_section: b.section,
                second_section: c.section,
            },
        ),
        a.item.id(),
    );
    frozen(
        act(
            &s,
            NameNote {
                note: unnamed,
                label: BoundedString::new("second").unwrap(),
            },
        ),
        a.item.id(),
    );
    assert_eq!(s.pin().unwrap().commit(), before);
    state(&s, a.item, ItemState::Draft);
    act(
        &s,
        PreserveName {
            slot: 1,
            target_bytes: worth_query_decl::InlineBytes::new(b.note.id().to_le_bytes()).unwrap(),
        },
    )
    .unwrap();
    assert_eq!(s.pin().unwrap().name_of(b.note.id()).unwrap(), Some(named));
    act(
        &s,
        SplitSections {
            parent_slot: 2,
            first_section: b.section,
            second_section: c.section,
        },
    )
    .unwrap();
    act(
        &s,
        NameNote {
            note: unnamed,
            label: BoundedString::new("second").unwrap(),
        },
    )
    .unwrap();
}

#[test]
fn declared_names_stay_on_their_table_and_keep_their_identity_across_branch_absorption() {
    let home = open(&RamDisk::new());
    let s = home.session(principal(&home, "editor", OWNER)).unwrap();
    let a = create(&s).unwrap();
    let b = create(&s).unwrap();
    let (first, _second) = act(
        &s,
        NameTwoNotes {
            first_note: a.note,
            second_note: b.note,
        },
    )
    .unwrap();
    let pick = s.pin().unwrap().named::<Notes>(a.note).unwrap();
    let refusal = act(
        &s,
        PreserveName {
            slot: 10,
            target_bytes: worth_query_decl::InlineBytes::new(a.section.id().to_le_bytes()).unwrap(),
        },
    )
    .unwrap_err();
    assert!(
        matches!(worth_query_runtime::error_into_inner(refusal), worth_query_runtime::ErrorInner::Relational(inner)
        if matches!(*inner, worth_relational::Error::UnknownName(id) if id == first.id()))
    );

    let branches = s.branches();
    let feature = branches.create("absorb").unwrap();
    branches.switch(feature).unwrap();
    act(
        &s,
        AbsorbNames {
            first_slot: 10,
            second_slot: 11,
            target: a.note,
        },
    )
    .unwrap();
    branches.switch(MAIN).unwrap();
    act(
        &s,
        SetItemRevision {
            item: a.item,
            revision: 2,
        },
    )
    .unwrap();
    branches.merge_branch(feature, None, None).unwrap();
    let pin = s.pin().unwrap();
    assert_eq!(pin.named::<Notes>(a.note).unwrap(), pick);
    assert_eq!(pin.name_of(b.note.id()).unwrap(), None);

    // Absorption consumes the occurrence even without typed split roles.
    let reuse = act(
        &s,
        NameNote {
            note: b.note,
            label: BoundedString::new("second").unwrap(),
        },
    )
    .unwrap_err();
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
        let rows = create(&s).unwrap();
        let branches = s.branches();
        if forward {
            state(&s, rows.item, ItemState::Released);
        }
        let feature = branches.create("name").unwrap();
        branches.switch(feature).unwrap();
        if forward {
            state(&s, rows.item, ItemState::Draft);
        }
        act(
            &s,
            NameNote {
                note: rows.note,
                label: BoundedString::new("new").unwrap(),
            },
        )
        .unwrap();
        branches.switch(MAIN).unwrap();
        if !forward {
            state(&s, rows.item, ItemState::Released);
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
