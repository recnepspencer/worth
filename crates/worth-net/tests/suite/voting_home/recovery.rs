use super::super::bank::{insert, SCOPE};
use super::{Bank, Keys, Test};
use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
use aws_lc_rs::signature::{UnparsedPublicKey, ED25519};
use bank_program::{Account, EntityRef, Notify, Operations, Update};
use std::{path::Path, sync::Arc};
use worth_query_host::{
    Ability, Acted, AuditInterval, AuditSigner, BackupArchive, BackupRequest, CursorKey,
    EffectIntent, EffectPayload, Grant, GrantTarget, Home, HomeBuilder, HomeConfig, HomeId,
    InlineBytes, ManualClock, PrincipalId, RamDisk, RamMedia, RangeReceipt, RecoveryLimits,
    ReplicaSite, Rights, Run, RunKey, SignedAnchor, Timestamp, VotingHome, MAIN,
};
const HOME: HomeId = HomeId::from_bytes([1; 16]);
const CLUSTER: [u8; 32] = [9; 32];
fn builder(id: HomeId) -> HomeBuilder<Bank> {
    Home::<Bank>::builder(
        RamMedia::new(&RamDisk::new()),
        HomeConfig::new(
            id,
            Arc::new(ManualClock::new(Timestamp::from_unix_micros(1))),
            CursorKey::new([2; 32]),
        ),
    )
}
pub(super) struct Drill {
    archive: BackupArchive,
    tip: RangeReceipt,
    actor: PrincipalId,
    row: EntityRef<Account>,
}
fn notify(home: &Home<Bank>, actor: PrincipalId, row: PrincipalId) -> Test<Acted<()>> {
    let intent = EffectIntent {
        destination: 7,
        operation: 3,
        payload: EffectPayload::Inline(InlineBytes::try_new(vec![2])?),
    };
    Ok(home.session(actor)?.act::<Notify, _>(
        Run::Keyed {
            key: RunKey::unbounded([4; 32]),
            request: [1; 32],
        },
        row,
        None,
        |w| w.send_effect(intent.clone()),
    )?)
}
pub(super) fn begin(home: &Home<Bank>, actor: PrincipalId, dir: &Path) -> Test<Drill> {
    let governance = home.governance();
    for (name, rights, target) in [
        (
            b"branch".as_slice(),
            Rights::of(&[Ability::Enter, Ability::Commit]),
            GrantTarget::Branch(MAIN),
        ),
        (
            b"scope",
            Rights::of(&[Ability::Read, Ability::Write]),
            GrantTarget::Scope(SCOPE),
        ),
    ] {
        governance.grant(&Grant::allow(
            governance.grant_id(name),
            actor,
            rights,
            target,
        ))?;
    }
    let row = insert(home, actor, 50)?;
    let path = dir.join("custody");
    std::fs::create_dir(&path)?;
    let mut archive = BackupArchive::create(path)?;
    let receipt = home.storage().backup(
        &mut archive,
        BackupRequest {
            attempt: [6; 32],
            deployment: CLUSTER,
            limits: RecoveryLimits::default(),
        },
    )?;
    let tip = receipt.voter_tip([5; 32])?;
    notify(home, actor, row.id())?.executed()?;
    Ok(Drill {
        archive,
        tip,
        actor,
        row,
    })
}
impl Drill {
    pub(super) fn check(mut self, node: &VotingHome<Bank>, keys: &[Keys; 3]) -> Test {
        let home = super::elected(node)?;
        assert!(matches!(
            notify(&home, self.actor, self.row.id())?,
            Acted::Replayed { .. }
        ));
        let ability = Operations::Replicate.ability();
        let site = ReplicaSite::new(
            CLUSTER,
            [7; 32],
            1,
            ability,
            [6; 32],
            (&keys[1].cert, &keys[2].cert),
        )?;
        let g = home.governance();
        g.grant(&Grant::allow(
            g.grant_id(b"copy"),
            self.actor,
            Rights::of(&[ability]),
            site.target(HOME),
        ))?;
        let disk = RamDisk::new();
        let open = || {
            Home::<Bank>::builder(
                RamMedia::new(&disk),
                HomeConfig::new(
                    HOME,
                    Arc::new(ManualClock::new(Timestamp::from_unix_micros(1))),
                    CursorKey::new([2; 32]),
                ),
            )
            .open_replica(site.clone())
        };
        let replica = open()?;
        let source = home.replica_source(site.clone())?;
        let apply = || -> Test {
            let (point, packet) = source
                .next(self.actor, &replica.resume()?)?
                .ok_or("missing publication")?;
            assert_eq!(replica.receive(&packet)?, point);
            replica.apply()?;
            assert_eq!(replica.status()?.applied, Some(point));
            Ok(())
        };
        apply()?;
        let earlier = node.status()?.store.committed;
        let archived = node.archive_step(&mut self.archive, self.tip, RecoveryLimits::default())?;
        assert_eq!(archived.prefix_digest(), earlier.digest);
        // A perfectly valid but erroneous write must survive election and
        // must be absent at the earlier inclusive restore point.
        home.session(self.actor)?
            .act::<Update, _>(Run::Fresh, self.actor, None, |w| {
                w.set(self.row, Account::BALANCE, 999)
            })?
            .executed()?;
        assert_eq!(
            home.session(self.actor)?.pin()?.view(self.row)?.balance,
            999
        );
        apply()?;
        assert!(source.next(self.actor, &replica.resume()?)?.is_none());
        let limits = RecoveryLimits::default();
        let tip = node.archive_step(&mut self.archive, archived, limits)?;
        let elected = node.status()?.store.committed;
        drop(replica);
        let replica = open()?;
        let recovered = replica.status()?.applied.ok_or("cold replica")?;
        assert_eq!(
            (recovered.lsn(), recovered.prefix_digest()),
            (elected.lsn, elected.digest)
        );
        assert_eq!(
            (tip.through(), tip.prefix_digest()),
            (elected.lsn, elected.digest)
        );
        let coverage = self.archive.coverage(tip, limits)?;
        let selected = coverage.at_lsn(earlier.lsn)?;
        let (child, before) = builder(HomeId::from_bytes([4; 16]))
            .recovery_source(HOME, CLUSTER)
            .restore_through(coverage.select(selected)?)?;
        assert_eq!(child.inspect(self.actor)?.view(self.row)?.balance, 50);
        assert_eq!(before.point().prefix_digest(), earlier.digest);
        let point = coverage.at_lsn(tip.through())?;
        let (latest, cold) = builder(HomeId::from_bytes([3; 16]))
            .recovery_source(HOME, CLUSTER)
            .restore_through(coverage.select(point)?)?;
        assert_eq!(cold.point(), point);
        assert_eq!(cold.prefix.keyed_receipts, 1);
        assert_eq!(cold.prefix.effects.completed, 1);
        assert_eq!(latest.inspect(self.actor)?.view(self.row)?.balance, 999);
        assert_ne!(before.prefix.main_head, cold.prefix.main_head);
        assert_eq!(replica.status()?.main_head, Some(cold.prefix.main_head));
        let signer = AuditSigner {
            key_id: [3; 32],
            policy_epoch: 1,
        };
        let start = coverage.anchor_request(None, self.tip.through(), signer, None)?;
        let end = coverage.anchor_request(Some(&start), tip.through(), signer, None)?;
        let expected = [start.id(), end.id()];
        let key = Ed25519KeyPair::from_seed_unchecked(&[8; 32]).map_err(|_| "key")?;
        let witness = UnparsedPublicKey::new(&ED25519, key.public_key().as_ref());
        let mut package = Vec::new();
        let mut anchors = Vec::new();
        for request in [start, end] {
            let signature = key.sign(&request.id()).as_ref().try_into()?;
            anchors.push(SignedAnchor {
                request,
                signatures: vec![signature],
            });
        }
        coverage.export_audit(
            AuditInterval {
                anchors,
                rollovers: vec![],
            },
            &mut package,
        )?;
        let offline = worth_store::AuditPackage::read(&mut package.as_slice(), limits)?;
        assert_eq!(offline.anchors().len(), expected.len());
        for (anchor, id) in offline.anchors().iter().zip(expected) {
            assert_eq!(anchor.request.id(), id);
            witness
                .verify(&id, anchor.signatures.first().ok_or("missing signature")?)
                .map_err(|_| "bad witness")?;
        }
        let history = offline.into_chain()?;
        let report = worth_query_host::inspect_audit(
            &history,
            tip.through(),
            &builder(HOME).installed_release(CLUSTER)?,
            limits,
        )?;
        // An offline package deliberately omits the sink's local namespace.
        assert_eq!(report.point.base(), point.base());
        assert_eq!(report.point.epoch(), point.epoch());
        assert_eq!(report.point.lsn(), point.lsn());
        assert_eq!(report.point.prefix_digest(), elected.digest);
        assert_eq!(report.main_head, cold.prefix.main_head);
        Ok(())
    }
}

use std::sync::Mutex;
use worth_query_host::{
    Dispatch, DriverOutcome, EffectDriver, FencedProvider, IdempotencyKey, Probe, ProviderFence,
    ReconcileOutcome,
};
pub(super) struct Interrupted<'a> {
    source: &'a VotingHome<Bank>,
    link: &'a super::VoterDriver,
    provider: Mutex<(u64, Vec<IdempotencyKey>)>,
}
impl<'a> Interrupted<'a> {
    pub(super) fn new(source: &'a VotingHome<Bank>, link: &'a super::VoterDriver) -> Self {
        Self {
            source,
            link,
            provider: Mutex::default(),
        }
    }
    pub(super) fn assert_once(&self) -> Test {
        let state = self.provider.lock().map_err(|_| "provider")?;
        assert_eq!(state.1.len(), 1);
        Ok(())
    }
}
impl FencedProvider for Interrupted<'_> {
    fn register(&self, f: &ProviderFence) -> bool {
        let Ok(mut state) = self.provider.lock() else {
            return false;
        };
        if f.term() < state.0 {
            return false;
        }
        state.0 = f.term();
        true
    }
}
impl EffectDriver for Interrupted<'_> {
    fn dispatch(&self, send: &Dispatch<'_>, _: &EffectIntent) -> DriverOutcome {
        assert!(self.source.synchronize().is_ok());
        if let Ok(mut state) = self.provider.lock() {
            assert_eq!(send.attempt().incarnation(), Some(state.0));
            assert!(!state.1.contains(send.key()));
            state.1.push(*send.key());
        }
        self.link.online(false);
        DriverOutcome::Completed
    }
    fn reconcile(&self, probe: &Probe<'_>) -> ReconcileOutcome {
        if self
            .provider
            .lock()
            .is_ok_and(|s| probe.attempt().incarnation() == Some(s.0) && s.1.contains(probe.key()))
        {
            ReconcileOutcome::Confirmed
        } else {
            ReconcileOutcome::StillUncertain
        }
    }
}
