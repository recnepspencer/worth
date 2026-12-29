//! Choosing the target split still requires authority over its children.

use super::super::fixture::unbounded_work;
use super::*;
use crate::suite::fixture::lifecycle;
use crate::suite::governed::{as_principal, distinct, fork, govern_merges, grant, POLICY, REVIEW};
use worth_authz::GrantTarget;
use worth_home::{ForkNote, MergeOptions};
use worth_id::BranchId;
use worth_relational::{
    ApprovalDecl, ApprovalTouch, BranchPolicyDecl, ConflictKind, DurabilityPolicy, NameInput,
    NameSpec, NamingBatch, NamingScheme, OfRelation, Reader, RelationEdge, Resolutions, Side,
    SplitPosture,
};
use worth_value::WorthBinaryValue;

const HIDDEN: ScopeKey = ScopeKey::__from_raw_storage(2);
const EDIT: &[Ability] = &[Ability::Read, Ability::Write];

fn choose_target(home: &Home, source: BranchId) -> MergeOptions<'static> {
    let actor = principal(1);
    admit(home, actor, SCOPE, EDIT);
    grant(home, 1, &[Ability::Merge], GrantTarget::Branch(MAIN));
    home.act(MAIN, |tx| lifecycle(tx, actor, source)).unwrap();
    let preview = home
        .preview_merge(MAIN, source, &Resolutions::new(), &unbounded_work())
        .unwrap();
    assert_eq!(preview.conflicts.len(), 1);
    assert_eq!(preview.conflicts[0].kind(), ConflictKind::Naming);
    let mut options = as_principal(1);
    options
        .resolutions
        .choose(&preview.conflicts[0], Side::Target);
    options
}

#[test]
fn keeping_a_retired_split_child_requires_its_last_scope_and_approval() {
    let roles = vec![(1, u64::FINGERPRINT), (2, u64::FINGERPRINT)];
    let scheme = NamingScheme::entity("orders", "parts", 1, "roles", ORDER, roles);
    let id = scheme.id();
    let approval = ApprovalDecl::new(REVIEW, ApprovalTouch::Scope(HIDDEN), distinct(1));
    let home = open(
        &RamDisk::new(),
        builder()
            .naming(scheme)
            .branch_policy(BranchPolicyDecl::new(POLICY).approval(approval))
            .build()
            .unwrap(),
        &clock(),
    );
    let ((parent, a, hidden, b), _) = home
        .act(MAIN, |tx| {
            let root = tx.create(ORDER, 4, SCOPE)?;
            let parent = tx.name_entity(root, &NameSpec::new(id, b"root"))?.0;
            Ok((
                parent,
                tx.create(ORDER, 4, SCOPE)?,
                tx.create(ORDER, 4, HIDDEN)?,
                tx.create(ORDER, 4, SCOPE)?,
            ))
        })
        .unwrap();
    let source = fork(&home);
    let (children, _) = home
        .act(MAIN, |tx| {
            tx.split_entity(parent, id, 1, &[(&1u64, a), (&2, hidden)])
        })
        .unwrap();
    home.act(MAIN, |tx| tx.delete(hidden)).unwrap();
    assert!(!home
        .begin(MAIN, None)
        .unwrap()
        .lineage(children[1])
        .unwrap()
        .is_live());
    home.act(source, |tx| {
        tx.split_entity(parent, id, 2, &[(&1u64, a), (&2, b)])
    })
    .unwrap();

    let options = choose_target(&home, source);
    let head = home.branch(MAIN).unwrap().head();
    let result = home.merge_branch(MAIN, source, &options, None);
    assert!(matches!(result, Err(Error::Authz(_))), "{result:?}");
    assert_eq!(home.branch(MAIN).unwrap().head(), head);

    admit(&home, principal(1), HIDDEN, EDIT);
    govern_merges(&home, MAIN);
    let head = home.branch(MAIN).unwrap().head();
    let result = home.merge_branch(MAIN, source, &options, None);
    assert!(
        matches!(
            result,
            Err(Error::Authz(worth_authz::Error::QuorumUnmet {
                rule: REVIEW,
                ..
            }))
        ),
        "{result:?}"
    );
    assert_eq!(home.branch(MAIN).unwrap().head(), head);
}

#[test]
fn keeping_a_reviewed_relation_split_requires_both_endpoints_of_its_target_only_child() {
    let home = open(
        &RamDisk::new(),
        builder()
            .relation(RelationDecl::new(1, ORDER, RECEIPT).law(GraphLaw::CrossContext))
            .naming(NamingScheme::new(1).split_into(&[1, 2, 3, 4]))
            .build()
            .unwrap(),
        &clock(),
    );
    let ((order, parent, hidden), _) = home
        .act(MAIN, |tx| {
            let order = tx.create(ORDER, 4, SCOPE)?;
            let root = tx.create(RECEIPT, 4, SCOPE)?;
            tx.relate(1, order, root)?;
            let mut names = NamingBatch::<OfRelation>::new();
            names.birth(RelationEdge::new(1, order, root), NameSpec::new(1, b"root"));
            Ok((
                order,
                tx.name(&names)?[0][0],
                tx.create(RECEIPT, 4, HIDDEN)?,
            ))
        })
        .unwrap();
    let source = fork(&home);
    for (branch, first) in [(MAIN, 1), (source, 3)] {
        home.act(branch, |tx| {
            let a = tx.create(RECEIPT, 4, SCOPE)?;
            let b = if branch == MAIN {
                hidden
            } else {
                tx.create(RECEIPT, 4, SCOPE)?
            };
            tx.relate(1, order, a)?;
            tx.relate(1, order, b)?;
            let mut split = NamingBatch::<OfRelation>::new();
            split.split(
                NameInput::Existing(parent),
                SplitPosture::MintNew,
                &[
                    (first, RelationEdge::new(1, order, a)),
                    (first + 1, RelationEdge::new(1, order, b)),
                ],
            );
            tx.name(&split)
        })
        .unwrap();
    }

    let mut options = choose_target(&home, source);
    let actor = principal(1);
    let (review, _) = home
        .ref_transaction(MAIN, Reader::new(actor))
        .review_merge(
            source,
            &options.resolutions,
            actor,
            &Default::default(),
            &unbounded_work(),
        )
        .unwrap();
    assert!(review.preview.conflicts.is_empty());
    options.expected = Some(review.preview.proposal.digest());
    let head = home.branch(MAIN).unwrap().head();
    let result = home.merge_branch(MAIN, source, &options, None);
    assert!(matches!(result, Err(Error::Authz(_))), "{result:?}");
    assert_eq!(home.branch(MAIN).unwrap().head(), head);

    admit(&home, actor, HIDDEN, EDIT);
    options.expected = None;
    home.merge_branch(MAIN, source, &options, None).unwrap();
}

#[test]
fn keeping_a_criss_cross_relation_split_requires_its_hidden_child_in_either_base_order() {
    let mut saw_target_base_first = false;
    let mut saw_source_base_first = false;
    for salt in 1u64..32 {
        if saw_target_base_first && saw_source_base_first {
            break;
        }
        let home = open(
            &RamDisk::new(),
            builder()
                .relation(RelationDecl::new(1, ORDER, RECEIPT).law(GraphLaw::CrossContext))
                .naming(NamingScheme::new(1).split_into(&[1, 2, 3, 4]))
                .build()
                .unwrap(),
            &clock(),
        );
        let ((order, parent, r_a, r_b, r_c, hidden), _) = home
            .act(MAIN, |tx| {
                let order = tx.create(ORDER, 4, SCOPE)?;
                let root = tx.create(RECEIPT, 4, SCOPE)?;
                tx.relate(1, order, root)?;
                let mut names = NamingBatch::<OfRelation>::new();
                names.birth(RelationEdge::new(1, order, root), NameSpec::new(1, b"root"));
                Ok((
                    order,
                    tx.name(&names)?[0][0],
                    tx.create(RECEIPT, 4, SCOPE)?,
                    tx.create(RECEIPT, 4, SCOPE)?,
                    tx.create(RECEIPT, 4, SCOPE)?,
                    tx.create(RECEIPT, 4, HIDDEN)?,
                ))
            })
            .unwrap();
        let source = fork(&home);
        let b0 = home
            .act(MAIN, |tx| tx.put(order, SECOND, vec![Value::UInt(salt)]))
            .unwrap()
            .1
            .commit();
        let b1 = home
            .act(source, |tx| {
                tx.relate(1, order, r_a)?;
                tx.relate(1, order, r_b)?;
                let mut split = NamingBatch::<OfRelation>::new();
                split.split(
                    NameInput::Existing(parent),
                    SplitPosture::KeepParent { keep: 0 },
                    &[
                        (1, RelationEdge::new(1, order, r_a)),
                        (2, RelationEdge::new(1, order, r_b)),
                    ],
                );
                tx.name(&split)
            })
            .unwrap()
            .1
            .commit();
        let target_base_first = b0 < b1;
        if (target_base_first && saw_target_base_first)
            || (!target_base_first && saw_source_base_first)
        {
            continue;
        }
        let snapshot_b0 = fork(&home);
        let snapshot_b1 = home
            .fork(source, DurabilityPolicy::PowerLossDurable, ForkNote::None)
            .unwrap();
        let plain = MergeOptions::default();
        home.merge_branch(MAIN, snapshot_b1, &plain, None).unwrap();
        home.merge_branch(source, snapshot_b0, &plain, None)
            .unwrap();
        let b1_branch = source;
        home.act(MAIN, |tx| {
            tx.relate(1, order, r_c)?;
            tx.relate(1, order, hidden)?;
            let mut split = NamingBatch::<OfRelation>::new();
            split.split(
                NameInput::Existing(parent),
                SplitPosture::MintNew,
                &[
                    (3, RelationEdge::new(1, order, r_c)),
                    (4, RelationEdge::new(1, order, hidden)),
                ],
            );
            tx.name(&split)
        })
        .unwrap();

        let preview = home
            .preview_merge(MAIN, b1_branch, &Resolutions::new(), &unbounded_work())
            .unwrap();
        assert_eq!(preview.conflicts.len(), 1);
        assert_eq!(preview.conflicts[0].kind(), ConflictKind::BasesDisagree);
        let actor = principal(1);
        admit(&home, actor, SCOPE, EDIT);
        grant(&home, 1, &[Ability::Merge], GrantTarget::Branch(MAIN));
        home.act(MAIN, |tx| lifecycle(tx, actor, b1_branch))
            .unwrap();
        let mut options = as_principal(1);
        options
            .resolutions
            .choose(&preview.conflicts[0], Side::Target);

        let head = home.branch(MAIN).unwrap().head();
        let result = home.merge_branch(MAIN, b1_branch, &options, None);
        assert!(matches!(result, Err(Error::Authz(_))), "{result:?}");
        assert_eq!(home.branch(MAIN).unwrap().head(), head);

        admit(&home, actor, HIDDEN, EDIT);
        home.merge_branch(MAIN, b1_branch, &options, None).unwrap();
        if target_base_first {
            saw_target_base_first = true;
        } else {
            saw_source_base_first = true;
        }
    }
    assert!(saw_target_base_first && saw_source_base_first);
}
