//! A disclosed review has the same answer in worlds that differ only in
//! hidden protected data. The actual movement still checks all changes.
use super::super::{
    fixture::{PRIVATE, SCOPE},
    schedule_firing::spec,
};
use super::*;
use worth_relational::MergeReadiness;

#[derive(Clone, Copy)]
enum Edit {
    Ordinary,
    Schedule,
    Secret,
}

fn review(edit: Edit, diverge: bool) -> (Option<usize>, MergeReadiness) {
    let home = open(&RamDisk::new(), schema(), &clock());
    let reader = principal(1);
    let (entity, _) = home
        .act(MAIN, |tx| {
            tx.set_principal(reader, true)?;
            tx.grant(&Grant::allow(
                principal(2),
                reader,
                Rights::of(&[Ability::Enter, Ability::Approve]),
                GrantTarget::Branch(MAIN),
            ))?;
            Ok(label(tx, "hidden", 1))
        })
        .unwrap();
    let fork = || {
        home.fork(MAIN, DurabilityPolicy::PowerLossDurable, no_note)
            .unwrap()
    };
    let target = fork();
    if diverge {
        home.act(target, |tx| {
            label(tx, "independent", 2);
            Ok(())
        })
        .unwrap();
    }
    home.act(MAIN, |tx| {
        label(tx, "ordinary", 3);
        match edit {
            Edit::Ordinary => Ok(()),
            Edit::Schedule => tx.define_schedule(spec()),
            Edit::Secret => tx.put(entity, PRIVATE, private_fields(entity)),
        }
    })
    .unwrap();
    let source = fork();
    let plan = Default::default();
    let disclosed = || home.review_merge((target, source), &plan, (reader.into(), reader));
    let (answer, readiness) = disclosed().unwrap();
    assert_eq!(answer.preview.fast_forward, !diverge);
    assert!(!answer.preview.up_to_date && answer.preview.conflicts.is_empty());
    let count = answer.landed.map(|l| l.rows.len() + l.edges.len());
    assert_eq!(count, Some(0));
    if matches!(edit, Edit::Secret) {
        let grant = |rights| {
            home.act(MAIN, |tx| {
                tx.grant(&Grant::allow(
                    principal(3),
                    reader,
                    rights,
                    GrantTarget::Scope(SCOPE),
                ))
            })
            .unwrap()
        };
        // Other visible fields on this same row must not make the
        // sealed field decisive until the reviewer can observe it.
        grant(Rights::of(&[Ability::Read]));
        assert!(!disclosed().unwrap().0.landed.unwrap().rows.is_empty());
        grant(Rights::of(&[Ability::Read, Ability::Reveal]));
        assert!(matches!(disclosed(), Err(Error::EffectPosture { .. })));
        // A production transfer stays admissible even when the target
        // discloses more of the very same value than MAIN does.
        home.act(MAIN, |tx| {
            tx.grant(&Grant::deny(
                principal(4),
                reader,
                Rights::of(&[Ability::Reveal]),
                GrantTarget::Branch(MAIN),
            ))
        })
        .unwrap();
        home.review_merge((target, MAIN), &plan, (reader.into(), reader))
            .unwrap();
    }
    let trusted = home.preview_merge(target, source, &plan);
    let publish = home.merge_branch(target, source, &Default::default(), None);
    match edit {
        Edit::Ordinary => {
            trusted.unwrap();
            publish.unwrap();
        }
        Edit::Schedule | Edit::Secret => {
            assert!(matches!(trusted, Err(Error::EffectPosture { .. })));
            assert!(matches!(publish, Err(Error::EffectPosture { .. })));
        }
    }
    (count, readiness)
}

#[test]
fn hidden_secrets_do_not_change_fast_forward_or_three_way_reviews() {
    for diverge in [false, true] {
        assert_eq!(
            review(Edit::Ordinary, diverge),
            review(Edit::Secret, diverge)
        );
    }
}

#[test]
fn hidden_schedules_do_not_change_fast_forward_or_three_way_reviews() {
    for diverge in [false, true] {
        assert_eq!(
            review(Edit::Ordinary, diverge),
            review(Edit::Schedule, diverge)
        );
    }
}
