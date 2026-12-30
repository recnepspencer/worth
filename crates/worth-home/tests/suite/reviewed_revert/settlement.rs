use super::super::fixture::{open, LENGTH, ROUND};
use super::{clock, seed, AspectDecl, FieldPolicy, Schema, Value, LABEL, MAIN, NODE, NOTE, WHO};
use std::{
    num::NonZeroU64,
    sync::{Arc, Mutex},
};
use worth_exec::ExecutionBudget;
use worth_relational::{DerivedDecl, DerivedOutput, Error, SPILL_THRESHOLD_BYTES};
use worth_store::RamDisk;

fn exercise(unrelated: usize) -> u64 {
    let disk = RamDisk::new();
    let visits = Arc::new(Mutex::new(Vec::new()));
    let seen = visits.clone();
    let schema = Schema::builder()
        .program_name("settled")
        .table(NODE)
        .aspect(AspectDecl::field(LABEL, NODE, FieldPolicy::Open))
        .aspect(AspectDecl::field(NOTE, NODE, FieldPolicy::Open))
        .aspect(AspectDecl::field(ROUND, NODE, FieldPolicy::Open))
        .aspect(AspectDecl::field(LENGTH, NODE, FieldPolicy::Open))
        .derived(DerivedDecl::new(
            ROUND,
            &[LABEL, NOTE],
            move |row, inputs| {
                seen.lock().unwrap().push(row);
                let [Some([Value::Int(x)]), Some([Value::Int(y)])] = inputs else {
                    return Ok(DerivedOutput::Absent);
                };
                if (*x, *y) == (2, 8) {
                    return Err(crate::suite::fixture::refused("invalid pair"));
                }
                Ok(DerivedOutput::Inline(vec![Value::Int(x + y)]))
            },
        ))
        .derived(DerivedDecl::new(LENGTH, &[ROUND], |_, inputs| {
            let Some([Value::Int(n)]) = inputs[0] else {
                return Ok(DerivedOutput::Absent);
            };
            Ok(DerivedOutput::Inline(vec![Value::text(
                n.to_string().repeat(SPILL_THRESHOLD_BYTES),
            )]))
        }))
        .build()
        .unwrap();
    let reopen = || open(&disk, schema.clone(), &clock());
    let home = reopen();
    let row = seed(&home);
    home.act(MAIN, |tx| {
        for _ in 0..unrelated {
            let extra = tx.create(NODE, 0, worth_id::ScopeKey::DEFAULT)?;
            tx.put(extra, LABEL, vec![Value::Int(7)])?;
        }
        Ok(())
    })
    .unwrap();
    let put = |key, n| {
        home.act(MAIN, |tx| tx.put(row, key, vec![Value::Int(n)]))
            .unwrap()
            .1
            .commit()
            .unwrap()
    };
    let selected = put(LABEL, 3);
    put(NOTE, 8);
    let review = || home.review_revert(MAIN, selected, WHO.into()).unwrap();
    let start = home.last_lsn();
    let refused = review().inspect(&home, None).err().unwrap();
    assert!(crate::suite::fixture::refused_for(&refused, "invalid pair"));
    assert_eq!(home.last_lsn(), start);
    put(NOTE, 9);
    let plan = review();
    let start = home.last_lsn();
    let media = home.media_counters();
    let attempt = |units: u64| {
        visits.lock().unwrap().clear();
        plan.inspect(
            &home,
            Some(&mut |tx| {
                tx.set_budget(ExecutionBudget::bounded(
                    NonZeroU64::new(units).unwrap(),
                    NonZeroU64::MAX,
                ));
                Ok(())
            }),
        )
    };
    let (needed, shown) = (1..=128)
        .find_map(|units| match attempt(units) {
            Ok(shown) => Some((units, shown)),
            Err(Error::Exec(worth_exec::Error::WorkCeilingReached { .. })) => None,
            other => panic!("unexpected settlement at {units}: {other:?}"),
        })
        .unwrap();
    assert!(needed > 1);
    assert_eq!(*visits.lock().unwrap(), [row]);
    let wide = Value::text("11".repeat(SPILL_THRESHOLD_BYTES));
    let output = shown.view(WHO).unwrap().get(row, LENGTH).unwrap().unwrap();
    assert_eq!(output.fields()[0].value(), Some(&wide));
    assert_eq!(home.last_lsn(), start);
    assert_eq!(home.media_counters().since(&media).writes, 0);
    assert!(home.land_revert(MAIN, WHO.into(), shown).unwrap().changed());
    assert_eq!(*visits.lock().unwrap(), [row]);
    // A converged inverse requires no producer work or WAL reservation.
    visits.lock().unwrap().clear();
    let at = home.last_lsn();
    let unchanged = review().inspect(&home, None).unwrap();
    assert!(!home
        .land_revert(MAIN, WHO.into(), unchanged)
        .unwrap()
        .changed());
    assert_eq!(home.last_lsn(), at);
    assert!(visits.lock().unwrap().is_empty());
    drop(home);
    assert_eq!(
        reopen()
            .begin(MAIN, None)
            .unwrap()
            .get(row, LENGTH)
            .unwrap(),
        Some(vec![wide])
    );
    needed
}

#[test]
fn coupled_refusal_and_exact_budget_leave_blobs_private_until_install() {
    assert_eq!(exercise(1), exercise(10));
}
