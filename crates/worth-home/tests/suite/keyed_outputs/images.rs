//! Each field image replaces the previous one, including absent fields.

use super::super::fixture::unbounded_work;
use super::*;
use worth_home::{ForkNote, MergeOptions};
use worth_relational::{ConflictKind, DurabilityPolicy, Resolutions, UniqueDecl};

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

fn exclusive_lines(broken: bool) -> (Home, worth_id::BranchId) {
    let writer = DerivedDecl::tracked(OUTPUT, |reads, order| {
        if reads.get(order, SECOND)?.is_some() {
            let mut fields = vec![(FIELD, vec![Value::UInt(1)])];
            if reads.get(order, FLAG)?.as_deref() == Some(&[Value::UInt(1)]) {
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
    admit(
        &home,
        blind,
        ScopeKey::__from_raw_storage(33),
        &[Ability::Read],
    );
    let order = home.act(MAIN, |tx| tx.create(ORDER, 4, SCOPE)).unwrap().0;
    let source = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    home.act(source, |tx| tx.put(order, SECOND, vec![Value::UInt(1)]))
        .unwrap();
    home.act(MAIN, |tx| {
        tx.put(order, FLAG, vec![Value::UInt(u64::from(broken))])
    })
    .unwrap();
    (home, source)
}

#[test]
fn a_law_on_a_new_line_is_disclosed_only_to_a_reader_of_its_scope() {
    let reader = principal(1);
    let blind = principal(2);
    let review = |home: &Home, source, who: worth_id::EntityId| {
        home.ref_transaction(MAIN, who.into())
            .review_merge(
                source,
                &Resolutions::new(),
                who,
                &Default::default(),
                &unbounded_work(),
            )
            .unwrap()
    };
    let (clean, other) = exclusive_lines(false);
    let (home, source) = exclusive_lines(true);
    let (good, ready) = review(&clean, other, blind);
    let (hidden, verdict) = review(&home, source, blind);
    assert!(hidden.landed.is_some());
    assert_eq!(hidden.landed, good.landed);
    assert_eq!(hidden.preview.conflicts, good.preview.conflicts);
    assert_eq!(ready, verdict);
    let shown = review(&home, source, reader).0;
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

#[test]
fn an_earlier_hidden_breach_cannot_mask_a_visible_breach() {
    const LEFT: SchemaAspectId = SchemaAspectId::new(7);
    const RIGHT: SchemaAspectId = SchemaAspectId::new(8);
    let writer = DerivedDecl::tracked(OUTPUT, |reads, order| {
        if reads.get(order, SECOND)?.is_some() {
            let (table, first, second) = if reads.get(order, EXTRA)?.is_some() {
                (RECEIPT, LEFT, RIGHT)
            } else {
                (LINE, FIELD, OTHER)
            };
            let mut fields = vec![(first, vec![Value::UInt(1)])];
            if reads.get(order, FLAG)?.is_some() {
                fields.push((second, vec![Value::UInt(2)]));
            }
            reads.emit(table, InlineBytes::default(), fields)?;
        }
        Ok(DerivedOutput::Absent)
    })
    .emits(LINE)
    .emits(RECEIPT);
    let schema = builder()
        .aspect(AspectDecl::field(OTHER, LINE, FieldPolicy::Open))
        .aspect(AspectDecl::field(LEFT, RECEIPT, FieldPolicy::Open))
        .aspect(AspectDecl::field(RIGHT, RECEIPT, FieldPolicy::Open))
        .aspect(AspectDecl::field(EXTRA, ORDER, FieldPolicy::Open))
        .aspect(AspectDecl::field(FLAG, ORDER, FieldPolicy::Open))
        .one_of(&[FIELD, OTHER])
        .one_of(&[LEFT, RIGHT])
        .derived(writer)
        .build()
        .unwrap();
    let home = open(&RamDisk::new(), schema, &clock());
    let who = principal(1);
    admit(&home, who, SCOPE, &[Ability::Read]);
    let (orders, _) = home
        .act(MAIN, |tx| {
            let hidden = tx.create(ORDER, 4, ScopeKey::__from_raw_storage(44))?;
            let visible = tx.create(ORDER, 5, SCOPE)?;
            tx.put(visible, EXTRA, vec![Value::UInt(1)])?;
            Ok([hidden, visible])
        })
        .unwrap();
    let source = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    for (branch, aspect) in [(source, SECOND), (MAIN, FLAG)] {
        home.act(branch, |tx| {
            orders
                .iter()
                .try_for_each(|&id| tx.put(id, aspect, vec![Value::UInt(1)]))
        })
        .unwrap();
    }
    let choices = Resolutions::new();
    let trusted = home
        .preview_merge(MAIN, source, &choices, &unbounded_work())
        .unwrap();
    assert_eq!(trusted.conflicts[0].entity().table(), LINE);
    let (shown, _) = home
        .ref_transaction(MAIN, who.into())
        .review_merge(
            source,
            &choices,
            who,
            &Default::default(),
            &unbounded_work(),
        )
        .unwrap();
    assert_eq!(shown.preview.conflicts.len(), 1);
    let conflict = shown.preview.conflicts[0];
    assert_eq!(
        (conflict.kind(), conflict.entity().table()),
        (ConflictKind::Law, RECEIPT)
    );
    assert!(shown.landed.is_none());
}
