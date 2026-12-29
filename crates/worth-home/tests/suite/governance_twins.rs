//! Twin worlds (S8): two homes alike in all a requester reads, differing
//! only in what the source changed in a partition it may not read. Every
//! answer a merge gives that requester — its refusal, its preview, its
//! readiness — is the same in both, so none tells a hidden row apart.

use std::sync::{Arc, OnceLock};

use worth_authz::{Ability, Grant, GrantTarget, Hop, PathRule, RebacPolicy, RelationKind, Rights};
use worth_home::{ApprovalReadiness, Home, MergeLanding};
use worth_id::{BranchId, EntityId, TableId};
use worth_relational::{
    ApprovalDecl, ApprovalTouch, BranchPolicyDecl, ConflictKind, Error, GateDecl, GateReadiness,
    ManualField, NameSpec, NamingScheme, RelationDecl, Resolutions, Schema, Tx, UniqueDecl, MAIN,
};
use worth_value::Value;

use super::fixture::unbounded_work;
use super::fixture::{principal, NODE, SCOPE};
use super::governed::{
    as_principal, builder, distinct, fork, govern_merges, grant, home, item, item_in,
    no_bad_in_scope, no_bad_row, schema, ALICE, HIDDEN, NAME, NO_BAD, POLICY, PRICE, REVIEW,
};

/// The naming scheme of the suite's persistent names.
const NAMES: u32 = 1;
/// Node -> node: flags a row, withholding it from every reader it flags.
const FLAGS: u32 = 9;

const FEATURE: BranchId = BranchId::new(1);

/// What the source does in the partition the requester may not read.
#[derive(Clone, Copy)]
enum Secret {
    Untouched,
    Repriced(i64),
    /// Renamed on both sides, differently: a row conflict.
    Conflicted,
    /// The label Alice reads moved into the hidden partition, repriced.
    MovedAway(i64),
    /// A hidden row created and deleted again, in two commits.
    Transient,
    /// Renamed on the source alone: its unique claim moves.
    Renamed,
    /// Given a persistent name: a lineage row keyed by no entity.
    Named,
}

/// Whether `MAIN` moves on after the fork, so the merge is three-way.
#[derive(Clone, Copy, PartialEq)]
enum Main {
    Still,
    Moved,
}

/// The price merges by hand only when the source cuts it.
fn cut() -> ManualField {
    ManualField::new().when(|sides| match (sides.base, sides.theirs) {
        (Some(Value::Int(base)), Some(Value::Int(theirs))) => theirs < base,
        _ => false,
    })
}

/// A home under `policy` holding a label Alice reads and a secret one
/// she may not, `FEATURE` renaming the label she reads and treating the
/// secret as `secret` says. Alice merges into `MAIN` and reads the
/// suite's partition, never `HIDDEN`.
fn world(policy: BranchPolicyDecl, secret: Secret, main: Main) -> (Home, EntityId) {
    world_on(schema(policy, Some(cut())), secret, (main, true))
}

/// [`world`] under `schema`, `FEATURE` renaming the label Alice reads
/// only when `renamed`.
fn world_on(schema: Schema, secret: Secret, (main, renamed): (Main, bool)) -> (Home, EntityId) {
    let home = home(schema);
    let merger = [Ability::Enter, Ability::Commit, Ability::Merge];
    grant(&home, ALICE, &merger, GrantTarget::Branch(MAIN));
    let rows = [Ability::Read, Ability::Write];
    grant(&home, ALICE, &rows, GrantTarget::Scope(SCOPE));
    let ((shown, hidden), _) = home
        .act(MAIN, |tx| {
            Ok((item(tx, "good", 10)?, item_in(tx, HIDDEN, "secret", 10)?))
        })
        .unwrap();
    assert_eq!(fork(&home), FEATURE);
    let transient = home
        .act(FEATURE, |tx| {
            if renamed {
                rename(tx, shown, "fine")?;
            }
            match secret {
                Secret::Untouched => {}
                Secret::Repriced(price) => tx.put(hidden, PRICE, vec![Value::Int(price)])?,
                Secret::Conflicted => rename(tx, hidden, "theirs")?,
                Secret::MovedAway(price) => {
                    tx.delete(shown)?;
                    tx.insert(shown, 0, HIDDEN)?;
                    rename(tx, shown, "good")?;
                    tx.put(shown, PRICE, vec![Value::Int(price)])?;
                }
                Secret::Transient => return Ok(Some(item_in(tx, HIDDEN, "fleeting", 3)?)),
                Secret::Renamed => rename(tx, hidden, "classified")?,
                Secret::Named => drop(tx.name_entity(hidden, &NameSpec::new(NAMES, b"secret"))?),
            }
            Ok(None)
        })
        .unwrap()
        .0;
    if let Some(fleeting) = transient {
        home.act(FEATURE, |tx| tx.delete(fleeting)).unwrap();
    }
    home.act(MAIN, |tx| {
        if main == Main::Moved {
            item(tx, "main", 1)?;
        }
        match secret {
            Secret::Conflicted => rename(tx, hidden, "ours"),
            _ => Ok(()),
        }
    })
    .unwrap();
    govern_merges(&home, MAIN);
    (home, shown)
}

fn rename(tx: &mut Tx, node: EntityId, name: &str) -> Result<(), Error> {
    tx.put(node, NAME, vec![Value::text(name)])
}

/// What reviewing the merge tells Alice, but the plan digest: it seals
/// the source head, which differs between twins by construction.
fn reviewed(home: &Home) -> (String, Option<String>, ApprovalReadiness) {
    let resolutions = Resolutions::new();
    let (landing, readiness) = home
        .ref_transaction(MAIN, principal(ALICE).into())
        .review_merge(
            FEATURE,
            &resolutions,
            principal(ALICE),
            &Default::default(),
            &unbounded_work(),
        )
        .unwrap();
    let MergeLanding {
        preview, landed, ..
    } = landing;
    let shown = format!(
        "conflicts {:?} fast-forward {} up-to-date {}",
        preview.conflicts, preview.fast_forward, preview.up_to_date
    );
    (shown, landed.map(|landed| format!("{landed:?}")), readiness)
}

#[test]
fn an_actor_merge_is_refused_alike_whether_a_hidden_manual_field_escalates_or_not() {
    let refusal = |price| {
        let (home, _) = world(
            BranchPolicyDecl::new(POLICY),
            Secret::Repriced(price),
            Main::Moved,
        );
        let result = home.merge_branch(MAIN, FEATURE, &as_principal(ALICE), None);
        assert!(matches!(result, Err(Error::Authz(_))), "{result:?}");
        format!("{:?}", result.err())
    };
    // Cutting the hidden price escalates it; raising it does not.
    assert_eq!(refusal(5), refusal(15));
}

#[test]
fn a_preview_is_alike_whether_the_source_touched_a_hidden_manual_field() {
    let policy = || BranchPolicyDecl::new(POLICY);
    let untouched = reviewed(&world(policy(), Secret::Untouched, Main::Still).0);
    let cut = reviewed(&world(policy(), Secret::Repriced(5), Main::Still).0);
    assert_eq!(untouched, cut);
    assert!(untouched.0.contains("fast-forward true"), "{}", untouched.0);
}

#[test]
fn readiness_is_alike_whether_a_hidden_row_conflicts() {
    let policy = || BranchPolicyDecl::new(POLICY).gate(no_bad_in_scope());
    let untouched = reviewed(&world(policy(), Secret::Untouched, Main::Moved).0);
    let conflicted = reviewed(&world(policy(), Secret::Conflicted, Main::Moved).0);
    assert_eq!(untouched, conflicted);
    assert_eq!(untouched.2.gates, vec![(NO_BAD, GateReadiness::Pass)]);
    assert!(untouched.1.is_some(), "the merge lands what Alice reads");
}

#[test]
fn a_rule_only_hidden_changes_trigger_is_reported_alike_as_untriggered() {
    let hidden = ApprovalDecl::new(REVIEW, ApprovalTouch::Scope(HIDDEN), distinct(1));
    let policy = || BranchPolicyDecl::new(POLICY).approval(hidden);
    let untouched = reviewed(&world(policy(), Secret::Untouched, Main::Still).0);
    let raised = reviewed(&world(policy(), Secret::Repriced(15), Main::Still).0);
    assert_eq!(untouched, raised);
    assert_eq!(untouched.2.approvals, vec![]);
    assert!(untouched.0.contains("fast-forward true"), "{}", untouched.0);
}

#[test]
fn a_row_gate_over_a_row_the_source_moves_out_of_sight_is_unknown_alike() {
    let verdict = |name: &str| {
        let watched = Arc::new(OnceLock::new());
        let gate: GateDecl = no_bad_row(watched.clone());
        let policy = BranchPolicyDecl::new(POLICY).gate(gate);
        let (home, shown) = world(policy, Secret::Untouched, Main::Moved);
        watched.set(shown).unwrap();
        home.act(FEATURE, |tx| {
            tx.delete(shown)?;
            tx.insert(shown, 0, HIDDEN)?;
            rename(tx, shown, name)?;
            tx.put(shown, PRICE, vec![Value::Int(10)])
        })
        .unwrap();
        reviewed(&home).2.gates
    };
    let unknown = vec![(NO_BAD, GateReadiness::Unknown)];
    assert_eq!(verdict("bad"), unknown);
    assert_eq!(verdict("fine"), unknown);
}

/// The suite's schema under `policy` and `rebac`, labels unique within
/// their partition and nodes nameable and flaggable.
fn extended(policy: BranchPolicyDecl, rebac: RebacPolicy) -> Schema {
    builder(policy, Some(cut()), &[])
        .unique(UniqueDecl::new(NAME, 0))
        .naming(NamingScheme::new(NAMES))
        .relation(RelationDecl::new(FLAGS, NODE, NODE))
        .policy(rebac.with_abilities(super::governed::rebac().abilities()))
        .build()
        .unwrap()
}

#[test]
fn hidden_rows_the_source_drops_names_or_claims_never_reach_a_review() {
    // Every merge landing anything Alice sees needs an approval, and every
    // manual field a merge commit: neither may turn on a hidden row.
    let always = ApprovalDecl::new(REVIEW, ApprovalTouch::Always, distinct(1));
    let review = |secret| {
        let policy = BranchPolicyDecl::new(POLICY).approval(always);
        let schema = extended(policy, RebacPolicy::new());
        reviewed(&world_on(schema, secret, (Main::Still, false)).0)
    };
    let baseline = review(Secret::Repriced(15));
    assert_eq!(baseline.2.approvals, vec![]);
    assert!(baseline.0.contains("fast-forward true"), "{}", baseline.0);
    for secret in [Secret::Transient, Secret::Renamed, Secret::Named] {
        assert_eq!(review(secret), baseline);
    }
}

#[test]
fn a_row_moved_out_of_sight_is_reviewed_alike_kept_cut_or_raised() {
    let review = |price| {
        let policy = BranchPolicyDecl::new(POLICY);
        reviewed(&world(policy, Secret::MovedAway(price), Main::Moved).0)
    };
    // Its manual field escalates unjudged where the source holds it out of
    // sight, so whether its price moved is told to no one.
    let kept = review(10);
    assert_eq!(review(5), kept);
    assert_eq!(review(15), kept);
    let manual = format!("{:?}", ConflictKind::Manual);
    assert_eq!(kept.0.matches(&manual).count(), 0, "{}", kept.0);
}

#[test]
fn a_row_gate_over_a_row_the_source_flags_out_of_sight_is_unknown_alike() {
    // A row flagging its reader is withheld from that reader.
    let flagged =
        PathRule::deny(Rights::of(&[Ability::Read])).hop(Hop::out(RelationKind::new(FLAGS)));
    let verdict = |name: &str| {
        let watched = Arc::new(OnceLock::new());
        let policy = BranchPolicyDecl::new(POLICY).gate(no_bad_row(watched.clone()));
        let rebac = RebacPolicy::new().path(flagged.clone());
        let (home, shown) = world_on(
            extended(policy, rebac),
            Secret::Untouched,
            (Main::Moved, false),
        );
        watched.set(shown).unwrap();
        // The reader is a node the source holds, flagged by the label.
        let reader = home
            .act(FEATURE, |tx| {
                let reader = tx.create(NODE, 0, SCOPE)?;
                rename(tx, shown, name)?;
                tx.relate(FLAGS, shown, reader)?;
                Ok(reader)
            })
            .unwrap()
            .0;
        admit(&home, reader);
        let resolutions = Resolutions::new();
        let review = home.ref_transaction(MAIN, reader.into()).review_merge(
            FEATURE,
            &resolutions,
            reader,
            &Default::default(),
            &unbounded_work(),
        );
        review.unwrap().1.gates
    };
    let unknown = vec![(NO_BAD, GateReadiness::Unknown)];
    assert_eq!(verdict("bad"), unknown);
    assert_eq!(verdict("fine"), unknown);
}

/// Lets the node `reader` act as a principal entering both branches and
/// reading the suite's partition.
fn admit(home: &Home, reader: EntityId) {
    let grants = [
        (1, &[Ability::Enter][..], GrantTarget::Branch(MAIN)),
        (2, &[Ability::Enter][..], GrantTarget::Branch(FEATURE)),
        (3, &[Ability::Read][..], GrantTarget::Scope(SCOPE)),
    ];
    home.act(MAIN, |tx| {
        tx.set_principal(reader, true)?;
        for (slot, rights, target) in grants {
            let id = EntityId::new(TableId::new(93), 800_000 + slot, 0);
            tx.grant(&Grant::allow(id, reader, Rights::of(rights), target))?;
        }
        Ok(())
    })
    .unwrap();
}
