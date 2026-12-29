//! Compare the same sealed value and entity identity across two branches.
//! The only extra fact in one world is an edge on the hidden side.
use super::super::super::fixture::unbounded_work;
use super::super::super::fixture::OWNS;
use super::*;
use worth_authz::DisclosedField;
use worth_id::ScopeKey;

fn movement(entering: bool, diverge: bool) {
    let home = open(&RamDisk::new(), schema(), &clock());
    let reader = principal(1);
    // Both scopes use cluster zero. Only the directory and edges change.
    let visible = ScopeKey::DEFAULT;
    let hidden = ScopeKey::__from_raw_storage(u64::MAX - 64);
    let (start, end) = if entering {
        (hidden, visible)
    } else {
        (visible, hidden)
    };
    let ((entity, parent), _) = home
        .act(MAIN, |tx| {
            let entity = label(tx, "private", 1);
            let parent = label(tx, "denied", 2);
            tx.move_scope(entity, start)?;
            tx.move_scope(parent, hidden)?;
            tx.put(entity, PRIVATE, private_fields(entity))?;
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
                GrantTarget::Scope(visible),
            ))?;
            tx.grant(&Grant::deny(
                principal(4),
                reader,
                Rights::of(&[Ability::Read]),
                GrantTarget::Entity(parent),
            ))?;
            Ok((entity, parent))
        })
        .unwrap();
    let fork = |branch| {
        home.fork(branch, DurabilityPolicy::PowerLossDurable, ForkNote::None)
            .unwrap()
    };
    let world = |edge| {
        let target = fork(MAIN);
        if entering && edge {
            home.act(target, |tx| tx.relate(OWNS, entity, parent))
                .unwrap();
        }
        let source = fork(target);
        if diverge {
            home.act(target, |tx| {
                label(tx, "target", 3);
                Ok(())
            })
            .unwrap();
        }
        home.act(source, |tx| {
            if edge && entering {
                tx.unrelate(OWNS, entity, parent)?;
            }
            tx.move_scope(entity, end)?;
            if edge && !entering {
                tx.relate(OWNS, entity, parent)?;
            }
            Ok(())
        })
        .unwrap();
        let plan = Default::default();
        let (review, readiness) = home
            .ref_transaction(target, reader.into())
            .review_merge(
                source,
                &plan,
                reader,
                &Default::default(),
                &unbounded_work(),
            )
            .unwrap();
        assert_eq!(review.preview.fast_forward, !diverge);
        assert!(review.preview.conflicts.is_empty());
        let landing = review.landed.unwrap();
        assert!(landing.edges.is_empty());
        let row = landing
            .rows
            .iter()
            .find(|r| r.entity == entity && r.aspect == PRIVATE)
            .unwrap();
        assert_eq!(row.source, row.after);
        let (shown, missing) = if entering {
            (&row.after, &row.before)
        } else {
            (&row.before, &row.after)
        };
        assert!(missing.is_none());
        assert!(matches!(
            shown.as_ref().unwrap().field(2),
            Some(DisclosedField::Revealable(_))
        ));
        home.merge_branch(target, source, &Default::default(), None)
            .unwrap();
        (landing, readiness)
    };
    assert_eq!(world(true), world(false));
}

#[test]
fn a_hidden_inherited_deny_cannot_distinguish_scope_arrivals_or_departures() {
    for entering in [true, false] {
        for diverge in [false, true] {
            movement(entering, diverge);
        }
    }
}

#[test]
fn a_new_entity_has_no_comparable_secret_but_publication_still_refuses() {
    let home = open(&RamDisk::new(), schema(), &clock());
    let reader = principal(1);
    home.act(MAIN, |tx| {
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
            GrantTarget::Scope(SCOPE),
        ))
    })
    .unwrap();
    let fork = || {
        home.fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
            .unwrap()
    };
    let target = fork();
    home.act(MAIN, |tx| {
        let entity = label(tx, "new", 1);
        tx.put(entity, PRIVATE, private_fields(entity))
    })
    .unwrap();
    let source = fork();
    let plan = Default::default();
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
    assert!(review
        .landed
        .unwrap()
        .rows
        .iter()
        .any(|row| row.aspect == PRIVATE && row.before.is_none() && row.after.is_some()));
    assert!(matches!(
        home.preview_merge(target, source, &plan, &unbounded_work()),
        Err(Error::EffectPosture { .. })
    ));
    assert!(matches!(
        home.merge_branch(target, source, &Default::default(), None),
        Err(Error::EffectPosture { .. })
    ));
}
