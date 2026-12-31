use super::*;

#[test]
fn a_produced_output_is_disclosed_like_the_fields_it_reads() {
    let (home, editor) = sheet();
    let id = insert(&editor, (3, 4));
    // Only the unit price reads cost. Area remains visible beside it.
    let viewer = principal(&home, "viewer", VIEWER);
    let seen = viewer.pin().unwrap();
    assert_eq!(seen.view(id).unwrap().cost, Disclosed::Withheld);
    let withheld = seen.output::<UnitPrice>(id).err().unwrap();
    assert!(
        withheld.withheld_field() == Some("sheet.unit_price"),
        "{withheld}"
    );
    assert_eq!(seen.output::<Area>(id).unwrap(), Some(12));
    // A stranger sees neither the row nor its output: hidden is absent.
    let stranger = principal(&home, "stranger", &[]);
    let hidden = stranger.pin().unwrap().output::<Area>(id);
    let hidden = hidden.err().unwrap();
    let absent = insert(&editor, (1, 1));
    editor
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            w.delete(absent)
        })
        .and_then(Acted::executed)
        .unwrap();
    let missing = editor.pin().unwrap().output::<Area>(absent);
    let missing = missing.err().unwrap();
    assert!(
        matches!(hidden, ref e if e.category() == worth_query_host::ErrorKind::NotFound)
            && matches!(missing, ref e if e.category() == worth_query_host::ErrorKind::NotFound)
    );
    let scrub = |err: &Error, who: EntityId| err.to_string().replace(&who.to_string(), "<id>");
    assert_eq!(
        (hidden.spec(), scrub(&hidden, id.id())),
        (missing.spec(), scrub(&missing, absent.id()))
    );
}

#[test]
fn a_producer_reading_beyond_its_subject_row_never_discloses_what_it_read() {
    // Reading another entity is refused when the home opens: its output
    // would be disclosed with the panel, under the panel's scope alone.
    let media = RamMedia::new(&RamDisk::new());
    let refused = (worth_query_open::HomeBuilder::<Priced>::new(media, config()))
        .bind_producer::<ListPrice>(|reads, id| Ok(reads.read_field(id, Panel::WIDTH)?))
        .open()
        .err()
        .unwrap();
    assert!(
        matches!(
            worth_query_runtime::error_inner(&refused),
            worth_query_runtime::ErrorInner::Unsupported {
                item: "sheet.list_price",
                ..
            }
        ),
        "{refused}"
    );
    // Reading another row of its own entity, which may live in another
    // scope, refuses the commit that would settle it.
    let neighbour = builder().bind_producer::<UnitPrice>(|reads, id| {
        let subject = id.id();
        let other = EntityId::new(subject.table(), subject.slot() ^ 1, 0);
        let other = EntityRef::<Panel>::new(other).unwrap();
        Ok(reads.read_field(other, Panel::COST)?)
    });
    let (home, _) = neighbour.open().unwrap();
    let editor = principal(&home, "editor", EDITOR);
    let refused = editor
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            w.insert(Panel {
                width: 1,
                height: 1,
                cost: 1,
            })
        })
        .and_then(Acted::executed)
        .err()
        .unwrap();
    assert!(
        matches!(
            worth_query_runtime::error_inner(&refused),
            worth_query_runtime::ErrorInner::ProducerDefect {
                defect: ProducerDefect::OutsideClass,
                ..
            }
        ),
        "{refused}"
    );
}

#[test]
fn a_producer_reading_a_secret_field_never_registers() {
    // Its output would be disclosed as merely sensitive, unsealing what
    // the secret field keeps sealed: the declaration itself refuses, so no
    // home opens it.
    let refused = ProgramDecl::of::<Lockers>().map(|_| ()).unwrap_err();
    assert!(
        matches!(&refused, DeclError::InvalidDeclaration { item, .. } if item == "sheet.locked"),
        "{refused}"
    );
    let media = RamMedia::new(&RamDisk::new());
    let opened = (worth_query_open::HomeBuilder::<Lockers>::new(media, config()))
        .bind_producer::<Locked>(|reads, id| {
            Ok(i64::from(reads.scoped::<LockerCode>().exists(id)?))
        })
        .open()
        .map(|_| ())
        .unwrap_err();
    assert!(
        matches!(worth_query_runtime::error_inner(&opened), worth_query_runtime::ErrorInner::Declaration(inner) if **inner == refused),
        "{opened}"
    );
}
