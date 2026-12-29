//! A trusted preview of a merge from a pending source is judged as the
//! merge itself is: every rule over the whole branch it would land, rows
//! outside the merge's own diff included.

use worth_authz::FieldPolicy;
use worth_home::{ForkNote, Home, MergeOptions};
use worth_id::BranchId;
use worth_relational::{
    AspectDecl, DurabilityPolicy, Error, InvariantDecl, InvariantRefusal, InvariantScope,
    Resolutions, RolloutPosture, Schema, ScopedRow, MAIN,
};
use worth_store::{RamDisk, RamMedia};
use worth_value::Value;

use super::fixture::unbounded_work;
use super::fixture::{clock, config, label, LABEL, NODE};

/// `LABEL` rows `[name, rank]`; `capped` adds the rule "rank below ten".
fn program(capped: bool) -> Schema {
    let open = FieldPolicy::Open;
    let builder =
        Schema::builder()
            .table(NODE)
            .aspect(AspectDecl::fields(LABEL, NODE, &[open, open]));
    let high = |row: &ScopedRow| {
        let rank = row.aspects[0].as_deref().and_then(|fields| fields.get(1));
        matches!(rank, Some(Value::Int(rank)) if *rank >= 10)
    };
    let builder = match capped {
        false => builder,
        true => builder.invariant(InvariantDecl::new(
            ("rank below ten", NODE),
            &[LABEL],
            |changed| Ok(InvariantScope::Row(changed.entity)),
            move |_, rows, _| match rows.iter().any(high) {
                true => Err(InvariantRefusal("a rank of ten or more".into())),
                false => Ok(()),
            },
        )),
    };
    builder.build().unwrap()
}

fn broken<T>(outcome: &Result<T, Error>) -> bool {
    matches!(
        outcome,
        Err(Error::RuleViolated {
            rule: "rank below ten",
            ..
        })
    )
}

fn fork(home: &Home, name: &str) -> BranchId {
    let branch = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    home.act(branch, |tx| Ok(label(tx, name, 1))).unwrap();
    branch
}

#[test]
fn a_preview_of_a_pending_source_is_refused_by_a_row_outside_its_diff_as_its_merge_is() {
    let (disk, clock) = (RamDisk::new(), clock());
    let old = Home::open(RamMedia::new(&disk), program(false), config(&clock))
        .unwrap()
        .0;
    // Written before the rule, on the base both sources fork from.
    old.act(MAIN, |tx| Ok(label(tx, "high", 50))).unwrap();
    let (fast, three_way) = (fork(&old, "fast"), fork(&old, "three-way"));
    old.close().unwrap();
    drop(old);
    let config = config(&clock).rollout(RolloutPosture::Ratchet);
    let home = Home::open(RamMedia::new(&disk), program(true), config)
        .unwrap()
        .0;
    for source in [fast, three_way] {
        if source == three_way {
            home.act(MAIN, |tx| Ok(label(tx, "main", 2))).unwrap();
        }
        let merged = home.merge_branch(MAIN, source, &MergeOptions::default(), None);
        assert!(broken(&merged), "{merged:?}");
        let previewed = home.preview_merge(MAIN, source, &Resolutions::new(), &unbounded_work());
        assert!(broken(&previewed), "{previewed:?}");
    }
}
