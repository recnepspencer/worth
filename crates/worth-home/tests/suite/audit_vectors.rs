//! The audit projection Lean model's conformance vector, replayed against
//! production. One home does every kind of thing a home can publish while an
//! archive follows it: each publication the archive exports says what it was,
//! who answered for it, and what it asked to send, as `AuditProjection.lean`
//! says, and holds exactly the labels its step wrote.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use worth_authz::{Ability, BranchProtection, GrantTarget};
use worth_home::{
    audit_publications, AuditEffect, AuditEvent, AuditPublication, BreakGlassReason,
    BreakGlassRequest, DeleteNote, Home, RecordedAccount, ReplayActor,
};
use worth_id::{BranchId, EntityId};
use worth_relational::{
    DriverOutcome, EffectIntent, EffectPayload, EffectRetry, ReconcileOutcome, RowKey, Scope,
    Sharing, SystemCluster, MAIN,
};
use worth_store::{
    ArchivePlan, BackupArchive, BackupRequest, DirectoryMode, RamDisk, RamMedia, RecoveryLimits,
};
use worth_value::{decode_admitted, BlobRef, DecodeBudget, Value};

use super::actuator_recovery::{advance, Adapter};
use super::effect_ledger::intent;
use super::field_merge_vectors::lean_vector;
use super::fixture::{clock, config, label, principal, schema, text, LABEL, SCOPE};
use super::governed::{act_as, as_principal, fork, grant};

const LEAN: &str = include_str!("../../../../proofs/lean/HostSoundness/AuditProjection.lean");
const ACTOR: u64 = 40;
const RESPONDER: u64 = 70;
/// The operation of the effect whose probes run out before the archive
/// begins. It sends nothing the vector counts.
const LOST: u64 = 90;

const LIFECYCLE: [Ability; 3] = [Ability::Enter, Ability::Commit, Ability::Merge];

type Labels = BTreeSet<(EntityId, Option<i64>)>;

/// One publication: the labels it wrote or deleted, and the home rows that
/// are the only sign of what it did.
struct Step {
    labels: Labels,
    cluster: Option<SystemCluster>,
}

fn wrote(labels: &[(EntityId, Option<i64>)]) -> Step {
    Step {
        labels: labels.iter().copied().collect(),
        cluster: None,
    }
}

fn recorded_in(cluster: SystemCluster) -> Step {
    Step {
        labels: Labels::new(),
        cluster: Some(cluster),
    }
}

fn labelled_by(home: &Home, at: (BranchId, u64), rank: i64) -> EntityId {
    let mut node = None;
    act_as(home, at, |tx| {
        node = Some(label(tx, &format!("rank {rank}"), rank));
        Ok(())
    })
    .unwrap();
    node.unwrap()
}

fn labelled_on(home: &Home, branch: BranchId, rank: i64) -> EntityId {
    home.act(branch, |tx| Ok(label(tx, &format!("rank {rank}"), rank)))
        .unwrap()
        .0
}

/// An effect whose payload is a blob, which only the home itself may send.
fn stored(home: &Home) -> EffectIntent {
    let payload = home.blobs().put(b"ledger").unwrap().to_bytes();
    EffectIntent {
        payload: EffectPayload::Blob(BlobRef::new(payload, payload, 6)),
        ..intent(3)
    }
}

fn glass() -> BreakGlassRequest {
    BreakGlassRequest {
        principal: principal(RESPONDER),
        branch: MAIN,
        target: GrantTarget::Scope(SCOPE),
        rights: worth_authz::Rights::of(&[Ability::Read]),
        purpose: None,
        ttl: Duration::from_secs(60),
        reason: BreakGlassReason::new("pager: incident 42").unwrap(),
    }
}

/// What the home does while the archive follows it, as the model's `story`
/// orders it. Reopening the home is the last of them.
fn story(home: &Home, lost: u64) -> Vec<Step> {
    let mut steps = Vec::new();
    let mut first = None;
    act_as(home, (MAIN, ACTOR), |tx| {
        first = Some(label(tx, "rank 1", 1));
        tx.enqueue_effect(intent(1));
        tx.enqueue_effect(intent(2));
        Ok(())
    })
    .unwrap();
    let first = first.unwrap();
    steps.push(wrote(&[(first, Some(1))]));
    home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
    steps.push(recorded_in(SystemCluster::Effects));
    home.expected_head(MAIN)
        .and_then(|head| home.redo(&head, &head, None))
        .unwrap();
    steps.push(wrote(&[]));
    let fifth = home.act(MAIN, |tx| {
        tx.enqueue_effect(stored(home));
        Ok(label(tx, "rank 5", 5))
    });
    steps.push(wrote(&[(fifth.unwrap().0, Some(5))]));

    let side = fork(home);
    steps.push(wrote(&[]));
    grant(home, ACTOR, &LIFECYCLE, GrantTarget::Branch(side));
    steps.push(recorded_in(SystemCluster::HomeGrants));
    steps.push(wrote(&[(labelled_on(home, side, 2), Some(2))]));
    home.merge_branch(MAIN, side, &as_principal(ACTOR), None)
        .unwrap();
    steps.push(wrote(&[]));
    let third = labelled_on(home, side, 3);
    steps.push(wrote(&[(third, Some(3))]));
    act_as(home, (MAIN, ACTOR), |tx| tx.delete(first).map(drop)).unwrap();
    steps.push(wrote(&[(first, None)]));
    home.merge_branch(MAIN, side, &as_principal(ACTOR), None)
        .unwrap();
    steps.push(wrote(&[(third, Some(3))]));
    home.delete_branch(side, None, DeleteNote::None).unwrap();
    steps.push(wrote(&[]));
    let open = Sharing::Shared(BranchProtection::open());
    home.set_sharing(MAIN, open, None).unwrap();
    steps.push(recorded_in(SystemCluster::BranchProtections));

    let gesture = home.begin_gesture(MAIN, None).unwrap();
    steps.push(wrote(&[]));
    grant(home, ACTOR, &LIFECYCLE, GrantTarget::Branch(gesture));
    steps.push(recorded_in(SystemCluster::HomeGrants));
    let fourth = labelled_by(home, (gesture, ACTOR), 4);
    steps.push(wrote(&[(fourth, Some(4))]));
    home.adopt_gesture(
        gesture,
        ReplayActor::Principal(principal(ACTOR).into()),
        None,
    )
    .unwrap();
    steps.push(wrote(&[(fourth, Some(4))]));

    home.activate_break_glass(&glass()).unwrap();
    steps.push(recorded_in(SystemCluster::HomeGrants));
    home.resume_probe(lost, 1).unwrap();
    steps.push(recorded_in(SystemCluster::Effects));
    steps.push(wrote(&[]));
    steps
}

fn event_code(event: AuditEvent) -> u64 {
    match event {
        AuditEvent::Commit => 0,
        AuditEvent::Merge => 1,
        AuditEvent::Adopt => 2,
        AuditEvent::FastForward => 3,
        AuditEvent::Undo => 4,
        AuditEvent::Redo => 5,
        AuditEvent::Share => 6,
        AuditEvent::Fork => 7,
        AuditEvent::Delete => 8,
        AuditEvent::Home => 9,
        AuditEvent::GestureLink(_) => 10,
        AuditEvent::Incarnation(number) => 100 + number,
    }
}

fn account_code(account: &RecordedAccount) -> u64 {
    match account {
        RecordedAccount::Unattributed => 0,
        RecordedAccount::Recorded(meta) => 100 + meta.actor.slot(),
        RecordedAccount::Elevated(who) => 200 + who.slot(),
    }
}

fn effect_code(effect: &AuditEffect) -> u64 {
    match effect {
        AuditEffect::Outbound(intent) => match &intent.payload {
            EffectPayload::Inline(_) | EffectPayload::WithInputs(_, _) => 1,
            EffectPayload::Blob(_) => 2,
        },
        AuditEffect::Elevated(_) => 3,
        AuditEffect::ProbeResumed(_) => 4,
    }
}

/// `code` in the model: event, whether a source is named, account, and the
/// effects, padded to two.
fn code(publication: &AuditPublication) -> Vec<u64> {
    let mut code = vec![
        event_code(publication.event),
        u64::from(publication.source_head.is_some()),
        account_code(&publication.account),
    ];
    code.extend(publication.effects.iter().map(effect_code));
    code.resize(code.len().max(5), 0);
    code
}

fn keyed(publication: &AuditPublication) -> Vec<(RowKey, Option<&[Value]>)> {
    let key = |bytes: &[u8]| decode_admitted::<RowKey>(bytes, DecodeBudget::STORED).unwrap();
    (publication.writes.iter())
        .map(|write| {
            let key = key(&write.key);
            assert_eq!(write.home, key.scope() == Scope::Home);
            (key, write.after.as_deref())
        })
        .collect()
}

fn assert_exports(step: &Step, publication: &AuditPublication) {
    let rows = keyed(publication);
    let labels: Vec<_> = rows
        .iter()
        .filter(|(key, _)| key.scope() == Scope::Branch && key.aspect() == LABEL)
        .filter(|(key, _)| SystemCluster::of(key.cluster()).is_none())
        .map(|(key, after)| {
            let rank = after.map(|cell| match cell {
                [name, Value::Int(rank)] if *name == text(&format!("rank {rank}")) => *rank,
                other => panic!("{other:?} is no label"),
            });
            (key.entity(), rank)
        })
        .collect();
    let event = publication.event;
    assert_eq!(labels.len(), step.labels.len(), "{event:?} repeats a label");
    assert_eq!(labels.into_iter().collect::<Labels>(), step.labels);
    if let Some(cluster) = step.cluster {
        assert!(
            rows.iter()
                .any(|(key, _)| SystemCluster::of(key.cluster()) == Some(cluster)),
            "{event:?} exports no row of {cluster:?}"
        );
    }
}

/// An effect no one will answer for, its probes spent.
fn exhausted(home: &Home, clock: &worth_value::ManualClock) -> u64 {
    let receipt = home.act(MAIN, |tx| {
        tx.enqueue_effect(intent(LOST));
        Ok(())
    });
    let lost = receipt.unwrap().1.effects()[0];
    let silent = Adapter(
        |_: &worth_home::Dispatch<'_>| DriverOutcome::Uncertain,
        |_: &worth_home::Probe<'_>| ReconcileOutcome::StillUncertain,
    );
    home.drive_effects(&silent, 1).unwrap();
    advance(clock, home);
    home.drive_effects(&silent, 1).unwrap();
    lost
}

#[test]
fn an_archive_exports_every_publication_as_the_lean_model_says() {
    let (disk, clock) = (RamDisk::new(), clock());
    let sec = Duration::from_secs(1);
    let policy = EffectRetry::new(sec, sec, 1, 1, sec, sec).unwrap();
    let opened = || {
        let config = config(&clock).effect_retry(policy);
        Home::open(RamMedia::new(&disk), schema(), config)
            .unwrap()
            .0
    };
    let home = opened();
    grant(&home, ACTOR, &LIFECYCLE, GrantTarget::Branch(MAIN));
    let rows = [Ability::Read, Ability::Write];
    grant(&home, ACTOR, &rows, GrantTarget::Scope(SCOPE));
    let emergency = [Ability::Enter, Ability::BreakGlass];
    grant(&home, RESPONDER, &emergency, GrantTarget::Branch(MAIN));
    let lost = exhausted(&home, &clock);

    let limits = RecoveryLimits::default();
    let plan = ArchivePlan {
        archive_id: [4; 32],
        hold_bytes_cap: 1 << 20,
        max_frames_per_range: 4,
        request: BackupRequest {
            attempt: [5; 32],
            deployment: [2; 32],
            limits,
        },
    };
    let media = Arc::new(RamMedia::new(&RamDisk::new()));
    let mut archive = BackupArchive::on_media(media, DirectoryMode::CreateOnly).unwrap();
    let base = home.start_archive(&mut archive, plan, [3; 32]).unwrap();
    worth_store::Store::activate_archive(home.archive_control(), &base).unwrap();
    let steps = story(&home, lost);
    drop(home);
    let home = opened();
    // A clean reopen defers its incarnation. A checkpoint needs it, logs
    // it under maintenance, and is then fenced by the lagging archive.
    let deferred = home.last_lsn();
    assert!(matches!(
        home.checkpoint(),
        Err(worth_home::Error::Store(worth_store::Error::ArchiveBehind))
    ));
    assert_eq!(home.last_lsn().get(), deferred.get() + 1);
    let mut tip = None;
    for _ in 0..steps.len() {
        let status = home.archive_step(&mut archive, 4).unwrap();
        tip = status.acknowledged.or(tip);
    }
    let chain = archive.verify_chain(tip.unwrap(), limits).unwrap();

    let history = audit_publications(&chain).unwrap();
    let codes: Vec<_> = history.iter().map(code).collect();
    let vector = lean_vector(LEAN, "auditVector");
    assert_eq!(codes, vector.chunks(5).collect::<Vec<_>>());
    assert_eq!(history.len(), steps.len());
    let stamps = history.windows(2);
    assert!(stamps.into_iter().all(|two| two[0].stamp < two[1].stamp));
    for (step, publication) in steps.iter().zip(&history) {
        assert_exports(step, publication);
    }
    let sent: Vec<_> = (history.iter())
        .flat_map(|publication| &publication.effects)
        .filter_map(|effect| match effect {
            AuditEffect::Outbound(intent) => Some(intent.operation),
            AuditEffect::Elevated(_) | AuditEffect::ProbeResumed(_) => None,
        })
        .collect();
    assert_eq!(sent, [1, 2, 3], "each effect once, as it was sent");
}
