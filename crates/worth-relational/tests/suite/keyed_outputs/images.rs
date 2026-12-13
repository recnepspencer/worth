//! Each field image replaces the previous one, including absent fields.

use super::*;
use worth_relational::{
    ConflictKind, DurabilityPolicy, ForkNote, MergeOptions, Resolutions, UniqueDecl,
};

const OTHER: SchemaAspectId = SchemaAspectId::new(4);
const EXTRA: SchemaAspectId = SchemaAspectId::new(5);
const FLAG: SchemaAspectId = SchemaAspectId::new(6);

fn images() -> Home {
    let writer = DerivedDecl::tracked(OUTPUT, |reads, order| {
        let switched = reads.get(order, SECOND)?.is_some();
        let aspect = if switched { OTHER } else { FIELD };
        let mut fields = vec![(aspect, vec![Value::UInt(1)])];
        if !switched {
            fields.push((EXTRA, vec![Value::UInt(7)]));
        }
        reads.emit(LINE, InlineBytes::default(), fields)?;
        Ok(DerivedOutput::Absent)
    })
    .emits(LINE);
    let schema = builder()
        .aspect(AspectDecl::field(OTHER, LINE, FieldPolicy::Open))
        .aspect(AspectDecl::field(EXTRA, LINE, FieldPolicy::Open))
        .one_of(&[FIELD, OTHER])
        .unique(UniqueDecl::new(EXTRA, 0))
        .derived(writer)
        .build()
        .unwrap();
    open(&RamDisk::new(), schema, &clock())
}

#[test]
fn switching_exclusive_fields_drops_omitted_cells_and_releases_their_claims() {
    let home = images();
    let who = principal(2);
    admit(&home, who, SCOPE, &[Ability::Read]);
    let order = home.act(MAIN, |tx| tx.create(ORDER, 4, SCOPE)).unwrap().0;
    let line = home
        .view(MAIN, who, None)
        .unwrap()
        .entities(LINE, None)
        .unwrap()[0];
    home.act(MAIN, |tx| tx.put(order, SECOND, vec![Value::UInt(2)]))
        .unwrap();
    let mut tx = home.begin(MAIN, None).unwrap();
    assert_eq!(tx.get(line, FIELD).unwrap(), None);
    assert_eq!(tx.get(line, EXTRA).unwrap(), None);
    assert_eq!(tx.get(line, OTHER).unwrap(), Some(vec![Value::UInt(1)]));
    home.act(MAIN, |tx| tx.create(ORDER, 4, SCOPE)).unwrap();
}

#[test]
fn a_law_on_a_new_line_is_disclosed_only_to_a_reader_of_its_scope() {
    let writer = DerivedDecl::tracked(OUTPUT, |reads, order| {
        if reads.get(order, SECOND)?.is_some() {
            let mut fields = vec![(FIELD, vec![Value::UInt(1)])];
            if reads.get(order, FLAG)?.is_some() {
                fields.push((OTHER, vec![Value::UInt(2)]));
            }
            reads.emit(LINE, InlineBytes::default(), fields)?;
        }
        Ok(DerivedOutput::Absent)
    })
    .emits(LINE);
    let schema = builder()
        .aspect(AspectDecl::field(OTHER, LINE, FieldPolicy::Open))
        .aspect(AspectDecl::field(FLAG, ORDER, FieldPolicy::Open))
        .one_of(&[FIELD, OTHER])
        .derived(writer)
        .build()
        .unwrap();
    let home = open(&RamDisk::new(), schema, &clock());
    let reader = principal(1);
    let blind = principal(2);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    admit(&home, blind, ScopeKey::new(33), &[Ability::Read]);
    let order = home.act(MAIN, |tx| tx.create(ORDER, 4, SCOPE)).unwrap().0;
    let source = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    home.act(source, |tx| tx.put(order, SECOND, vec![Value::UInt(1)]))
        .unwrap();
    home.act(MAIN, |tx| tx.put(order, FLAG, vec![Value::UInt(1)]))
        .unwrap();
    let review = |who: worth_id::EntityId| {
        home.review_merge((MAIN, source), &Resolutions::new(), (who.into(), who))
            .unwrap()
            .0
    };
    assert!(review(blind).preview.conflicts.is_empty());
    let shown = review(reader);
    assert_eq!(
        shown
            .preview
            .conflicts
            .iter()
            .map(|c| c.kind())
            .collect::<Vec<_>>(),
        [ConflictKind::Law]
    );
    assert!(shown.landed.is_none());
    assert!(matches!(
        home.merge_branch(MAIN, source, &MergeOptions::default(), None),
        Err(Error::OneOf { .. })
    ));
}
