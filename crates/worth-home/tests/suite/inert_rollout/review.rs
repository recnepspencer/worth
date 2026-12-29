//! A disclosed review has the same answer in worlds that differ only in
//! hidden protected data. The actual movement still checks all changes.
mod placement;
use super::super::fixture::unbounded_work;
use super::super::{
    fixture::{PRIVATE, SCOPE},
    schedule_firing::spec,
};
use super::*;
use worth_home::ApprovalReadiness;

#[derive(Clone, Copy)]
enum Edit {
    Ordinary,
    Schedule,
    Secret,
    DeleteSecret,
}

fn review(edit: Edit, diverge: bool) -> (Option<usize>, ApprovalReadiness) {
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
            let entity = label(tx, "hidden", 1);
            if matches!(edit, Edit::DeleteSecret) {
                tx.put(entity, PRIVATE, private_fields(entity))?;
            }
            Ok(entity)
        })
        .unwrap();
    let fork = || {
        home.fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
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
            Edit::DeleteSecret => tx.remove(entity, PRIVATE),
        }
    })
    .unwrap();
    let source = fork();
    let plan = Default::default();
    let disclosed = || {
        home.ref_transaction(target, reader.into()).review_merge(
            source,
            &plan,
            reader,
            &Default::default(),
            &unbounded_work(),
        )
    };
    let (answer, readiness) = disclosed().unwrap();
    assert_eq!(answer.preview.fast_forward, !diverge);
    assert!(!answer.preview.up_to_date && answer.preview.conflicts.is_empty());
    let count = answer.landed.map(|l| l.rows.len() + l.edges.len());
    assert_eq!(count, Some(0));
    if matches!(edit, Edit::Secret | Edit::DeleteSecret) {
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
        home.ref_transaction(target, reader.into())
            .review_merge(MAIN, &plan, reader, &Default::default(), &unbounded_work())
            .unwrap();
    }
    let trusted = home.preview_merge(target, source, &plan, &unbounded_work());
    let publish = home.merge_branch(target, source, &Default::default(), None);
    match edit {
        Edit::Ordinary => {
            trusted.unwrap();
            publish.unwrap();
        }
        Edit::Schedule | Edit::Secret | Edit::DeleteSecret => {
            assert!(matches!(trusted, Err(Error::EffectPosture { .. })));
            assert!(matches!(publish, Err(Error::EffectPosture { .. })));
        }
    }
    (count, readiness)
}

#[test]
fn hidden_secrets_do_not_change_fast_forward_or_three_way_reviews() {
    for diverge in [false, true] {
        let unchanged = review(Edit::Ordinary, diverge);
        assert_eq!(unchanged, review(Edit::Secret, diverge));
        assert_eq!(unchanged, review(Edit::DeleteSecret, diverge));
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

// A mixed aspect forces the merge landing to project the unchanged
// secret alongside an actual edit to the open field.
fn ownership(gain: bool, inherit_read: bool, diverge: bool, production: bool) {
    use super::super::fixture::OWNS;
    use worth_authz::DisclosedField;
    use worth_value::Value;

    let home = open(&RamDisk::new(), schema(), &clock());
    let reader = principal(1);
    let ((entity, parent), _) = home
        .act(MAIN, |tx| {
            let entity = label(tx, "private", 1);
            let parent = label(tx, "owner", 2);
            tx.put(entity, PRIVATE, private_fields(entity))?;
            if !gain {
                tx.relate(OWNS, entity, parent)?;
            }
            tx.set_principal(reader, true)?;
            tx.grant(&Grant::allow(
                principal(2),
                reader,
                Rights::of(&[Ability::Enter, Ability::Approve]),
                GrantTarget::Branch(MAIN),
            ))?;
            tx.grant(&Grant::allow(
                principal(3),
                reader,
                Rights::of(&[Ability::Read, Ability::Reveal]),
                GrantTarget::Entity(parent),
            ))?;
            if !inherit_read {
                tx.grant(&Grant::allow(
                    principal(4),
                    reader,
                    Rights::of(&[Ability::Read]),
                    GrantTarget::Scope(SCOPE),
                ))?;
            }
            Ok((entity, parent))
        })
        .unwrap();
    let fork = || {
        home.fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
            .unwrap()
    };
    let target = fork();
    let source = if production { MAIN } else { fork() };
    if diverge {
        home.act(target, |tx| {
            label(tx, "target", 3);
            Ok(())
        })
        .unwrap();
    }
    home.act(source, |tx| {
        if gain {
            tx.relate(OWNS, entity, parent)?;
        } else {
            tx.unrelate(OWNS, entity, parent)?;
        }
        let mut fields = tx.get(entity, PRIVATE)?.unwrap();
        fields[0] = Value::Int(7);
        tx.put(entity, PRIVATE, fields)
    })
    .unwrap();
    let plan = Default::default();
    let trusted = home
        .preview_merge(target, source, &plan, &unbounded_work())
        .unwrap();
    assert_eq!(trusted.fast_forward, !diverge);
    assert!(trusted.conflicts.is_empty());
    let (review, _) = home
        .ref_transaction(target, reader.into())
        .review_merge(
            source,
            &plan,
            reader,
            &Default::default(),
            &unbounded_work(),
        )
        .unwrap();
    assert_eq!(review.preview.fast_forward, trusted.fast_forward);
    let landing = review.landed.unwrap();
    let row = landing
        .rows
        .iter()
        .find(|r| r.entity == entity && r.aspect == PRIVATE)
        .unwrap();
    let (visible, other) = if gain {
        (&row.after, &row.before)
    } else {
        (&row.before, &row.after)
    };
    assert!(matches!(
        visible.as_ref().unwrap().field(2),
        Some(DisclosedField::Revealable(_))
    ));
    if inherit_read {
        assert!(other.is_none());
    } else {
        assert!(matches!(
            other.as_ref().unwrap().field(2),
            Some(DisclosedField::Redacted(_) | DisclosedField::Withheld)
        ));
    }
    home.merge_branch(target, source, &Default::default(), None)
        .unwrap();
}

#[test]
fn inherited_reveal_can_appear_or_disappear_without_editing_the_secret() {
    for gain in [true, false] {
        for diverge in [false, true] {
            for production in [false, true] {
                ownership(gain, false, diverge, production);
            }
        }
    }
}

#[test]
fn inherited_read_can_show_or_hide_the_entire_unchanged_secret() {
    for gain in [true, false] {
        for diverge in [false, true] {
            ownership(gain, true, diverge, false);
        }
    }
}
