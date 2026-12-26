use super::*;

fn refused(new_part: bool, pick: bool, diverge: bool) {
    let w = apart(false, &OWNERS[..2]);
    let supplier = user(&w, "supplier", &[], EDITOR);
    let designer = user(&w, "designer", EDITOR, VIEWER);
    // Start the feature at a retirement so the base lacks both rows.
    let existing = (!new_part).then(|| {
        let row = publish(&w, &designer, 7).unwrap();
        edit(&supplier, |d| d.delete(w.parts[1]));
        row
    });
    let source = branch(&w);
    for (label, session) in [("supplier", &supplier), ("designer", &designer)] {
        grant(
            &w.home,
            (&format!("{label} source"), session.principal()),
            OWNER,
            GrantTarget::Branch(source),
        );
        session.branches().switch(source).unwrap();
    }
    let subject = w.parts[0].id();
    let (part, row) = if let Some(row) = existing {
        supplier
            .branches()
            .revert_commit(supplier.pin().unwrap().commit())
            .unwrap();
        designer
            .act::<Edit, _>(Run::Fresh, subject, None, |d| d.set(row, Chunk::GAP, 21))
            .unwrap();
        (w.parts[1], row)
    } else {
        let part = edit(&supplier, |d| {
            d.in_scope(OWNERS[1]).insert(Part {
                gap: 9,
                spot: None,
                against: None,
            })
        });
        let row = designer
            .act::<Edit, _>(Run::Fresh, subject, None, |d| {
                d.insert_witnessed(
                    b"new",
                    Chunk {
                        gap: 21,
                        data: None,
                    },
                    &[part.id()],
                )
            })
            .and_then(Acted::executed)
            .unwrap()
            .0;
        (part, row)
    };
    edit(&supplier, |d| d.delete(part));
    assert!(!w.author.pin().unwrap().exists(row).unwrap());
    supplier
        .branches()
        .revert_commit(supplier.pin().unwrap().commit())
        .unwrap();
    assert_eq!(w.author.pin().unwrap().get(row).unwrap().unwrap().gap, 21);
    let restored = supplier.pin().unwrap().commit();
    w.author.branches().switch(MAIN).unwrap();
    if diverge {
        edit(&w.author, |d| d.set(w.parts[2], Part::GAP, 18));
    }
    let branches = supplier.branches();
    branches.switch(MAIN).unwrap();
    let before = w.author.pin().unwrap().commit();
    let result = if pick {
        branches.cherry_pick(restored).map(|_| ())
    } else {
        branches.merge_branch(source, None, None, None).map(|_| ())
    };
    assert!(matches!(result, Err(Error::Authz(_))), "{result:?}");
    assert_eq!(w.author.pin().unwrap().commit(), before);
    assert!(!w.author.pin().unwrap().exists(row).unwrap());
}

#[test]
fn restoring_a_witness_cannot_land_an_edit_without_subject_authority() {
    for diverge in [false, true] {
        refused(false, false, diverge);
    }
}

#[test]
fn restoring_a_new_witness_cannot_land_a_new_dependent_without_subject_authority() {
    refused(true, false, true);
}

#[test]
fn picking_a_restoration_cannot_import_an_edit_without_subject_authority() {
    refused(false, true, false);
}

#[test]
fn picking_the_targets_own_retired_row_restores_its_blob() {
    let w = apart(false, &OWNERS[..2]);
    let supplier = user(&w, "supplier", &[], EDITOR);
    let row = publish(&w, &w.author, 7).unwrap();
    edit(&supplier, |d| d.delete(w.parts[1]));
    let source = branch(&w);
    grant(
        &w.home,
        ("supplier source", supplier.principal()),
        OWNER,
        GrantTarget::Branch(source),
    );
    let branches = supplier.branches();
    branches.switch(source).unwrap();
    branches
        .revert_commit(supplier.pin().unwrap().commit())
        .unwrap();
    let restored = supplier.pin().unwrap().commit();
    branches.switch(MAIN).unwrap();
    branches.cherry_pick(restored).unwrap();
    assert_eq!(bytes(&w.pin(), row).unwrap(), 7u64.to_le_bytes());
}
