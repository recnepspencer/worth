//! Which rows a draft's writer sees when its committed head lacks them.
use super::super::fixture::{self, labelled, ACTOR, NODE, SCOPE};
use super::*;

#[test]
fn a_merge_draft_sees_the_rows_its_source_created() {
    let w = World::new();
    let mut born = None;
    act_as(&w.home, (w.source, 84), |tx| {
        born = Some(tx.create(NODE, 0, worth_id::ScopeKey::DEFAULT)?);
        Ok(())
    })
    .unwrap();
    let (row, absent) = (born.unwrap(), EntityId::new(NODE, u64::MAX >> 8, 0));
    let _plan = w.plan_with(1, |tx| {
        assert!(tx.field_reader()?.visible(row)?);
        assert!(!tx.field_reader()?.visible(absent)?);
        tx.put(row, NOTE, vec![Value::Int(7)])
    });
}

#[test]
fn a_row_the_head_lacks_is_judged_by_the_scope_it_is_placed_in() {
    for (rights, seen) in [
        (&[Ability::Write][..], false),
        (&[Ability::Write, Ability::Read][..], true),
    ] {
        let home = fixture::home();
        fixture::admit(&home, principal(ACTOR), SCOPE, rights);
        let committed = labelled(&home, "committed", 1);
        let mut tx = home.begin(MAIN, Some(principal(ACTOR).into())).unwrap();
        let row = tx.create(NODE, 0, SCOPE).unwrap();
        for id in [row, committed] {
            assert_eq!(tx.field_reader().unwrap().visible(id).unwrap(), seen);
        }
    }
}

#[test]
fn signed_landing_rebuilds_emitted_rows_from_the_authorized_owner() {
    use fixture::{OTHER, ROUND, SQUARE};
    use worth_authz::FieldPolicy;
    use worth_relational::{AspectDecl, DerivedDecl, DerivedOutput, Schema};

    let producer = DerivedDecl::tracked(ROUND, |reads, row| {
        if let Some(label) = reads.get(row, LABEL)? {
            reads.emit_witnessed(
                OTHER,
                Default::default(),
                vec![(SQUARE, label.to_vec())],
                Default::default(),
            )?;
        }
        Ok(DerivedOutput::Absent)
    })
    .emits(OTHER)
    .witnessed_rows();
    let schema = Schema::builder()
        .program_name("signed.emissions")
        .table(NODE)
        .table(OTHER)
        .aspect(AspectDecl::field(LABEL, NODE, FieldPolicy::Open))
        .aspect(AspectDecl::field(NOTE, NODE, FieldPolicy::Open))
        .aspect(AspectDecl::field(ROUND, NODE, FieldPolicy::Open))
        .aspect(AspectDecl::field(SQUARE, OTHER, FieldPolicy::Open))
        .derived(producer)
        .build()
        .unwrap();
    let disk = RamDisk::new();
    let w = World::on(open(&disk, schema, &clock()), disk);
    let output = |branch| {
        let view = w.home.view(branch, WHO, None).unwrap();
        let rows = view.entities(OTHER, None).unwrap();
        assert_eq!(rows.len(), 1);
        view.get(rows[0], SQUARE).unwrap().unwrap().fields()[0]
            .value()
            .cloned()
    };
    assert_eq!(output(MAIN), Some(Value::Int(2)));
    assert_eq!(output(w.source), Some(Value::Int(4)));
    let plan = w.plan(1);
    let SignedLookup::Available(claim) = w.claim(1, &plan) else {
        panic!("missing claim")
    };
    let refusal = plan
        .prepare(&w.home, claim, None, |_| Ok::<_, Error>(None))
        .err();
    assert!(
        matches!(
            refusal,
            Some(Error::Authz(worth_authz::Error::QuorumUnmet { .. }))
        ),
        "{refusal:?}"
    );
    w.vote(&plan);
    w.publish(w.stage(1, &plan)).unwrap();
    assert_eq!(output(MAIN), Some(Value::Int(4)));
}
