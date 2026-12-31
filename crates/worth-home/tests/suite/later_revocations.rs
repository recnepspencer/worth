//! Restoring an earlier point never quietly returns access the archive
//! shows was withdrawn after it.

use std::sync::Arc;

use worth_authz::{
    Ability, AbilityId, Grant, GrantTarget, IntentDigest, RebacPolicy, RelationKind, Rights,
};
use worth_home::{
    inspect_prefix, ForkNote, Home, HomeConfig, LaterAuthority, LaterRevocations, PrefixReport,
    Restored,
};
use worth_id::{EntityId, HomeId, TableId};
use worth_relational::{DurabilityPolicy, Error, Tx, MAIN};
use worth_store::{
    ArchivePlan, BackupArchive, BackupReceipt, BackupRequest, DirectoryMode, RamDisk, RamMedia,
    RecoveryLimits, Store, StoreSource, VerifiedChain,
};
use worth_value::ManualClock;

use super::disclosed_reads::secrets::{proven, spend, ONCE};
use super::fixture::{self, admit, home, labelled, principal, LABEL, OWNS, SCOPE};

mod applied_withdrawals;
mod forked_branches;
mod least_access;
mod restored_access;

const DEPLOYMENT: [u8; 32] = [2; 32];
const RELEASE: [u8; 32] = [3; 32];

/// `home`'s archive, opened at its present state.
struct Archived {
    archive: BackupArchive,
    base: BackupReceipt,
    /// The rules the archive is read and restored under: the home's own.
    policy: RebacPolicy,
}

impl Archived {
    fn start(home: &Home) -> Self {
        Self::under(
            home,
            RebacPolicy::new().inherit_through(RelationKind::new(OWNS)),
        )
    }

    fn under(home: &Home, policy: RebacPolicy) -> Self {
        let media = Arc::new(RamMedia::new(&RamDisk::new()));
        let mut archive = BackupArchive::on_media(media, DirectoryMode::CreateOnly).unwrap();
        let plan = ArchivePlan {
            archive_id: [4; 32],
            hold_bytes_cap: 1 << 20,
            max_frames_per_range: 64,
            request: BackupRequest {
                attempt: [5; 32],
                deployment: DEPLOYMENT,
                limits: RecoveryLimits::default(),
            },
        };
        let base = home.start_archive(&mut archive, plan, RELEASE).unwrap();
        Store::activate_archive(home.archive_control(), &base).unwrap();
        Self {
            archive,
            base,
            policy,
        }
    }

    /// Everything `home` has recorded so far.
    fn through_now(&mut self, home: &Home) -> VerifiedChain {
        let status = home.archive_step(&mut self.archive, 64).unwrap();
        let tip = status.acknowledged.unwrap();
        (self.archive)
            .verify_chain(tip, RecoveryLimits::default())
            .unwrap()
    }

    fn inspect(&self, chain: &VerifiedChain, lsn: u64) -> PrefixReport {
        inspect_prefix(
            chain,
            chain.point(lsn).unwrap(),
            self.base.cut.home,
            (DEPLOYMENT, RELEASE),
            &fixture::schema_under(self.policy.clone()),
            RecoveryLimits::default(),
        )
        .unwrap()
    }

    fn restore(&self, chain: &VerifiedChain, disk: &RamDisk, later: LaterAuthority) -> Restored {
        let point = self.base.cut.through;
        self.restore_at((chain, point), disk, &fixture::clock(), later)
    }

    fn restore_at(
        &self,
        (chain, lsn): (&VerifiedChain, u64),
        disk: &RamDisk,
        clock: &Arc<ManualClock>,
        later: LaterAuthority,
    ) -> Restored {
        Home::restore(
            StoreSource::Shared(Arc::new(RamMedia::new(disk))),
            fixture::schema_under(self.policy.clone()),
            HomeConfig::new(HomeId::from_bytes([53; 16]), clock.clone()),
            (self.base.cut.home, DEPLOYMENT, RELEASE),
            (chain, chain.point(lsn).unwrap(), RecoveryLimits::default()),
            later,
        )
        .unwrap()
    }
}

fn change(home: &Home, write: impl Fn(&mut Tx) -> Result<(), Error>) {
    home.act(MAIN, |tx| write(tx)).unwrap();
}

fn grant_id(slot: u64) -> EntityId {
    EntityId::new(TableId::new(95), slot, 0)
}

fn read(slot: u64, to: EntityId, target: GrantTarget) -> Grant {
    Grant::allow(grant_id(slot), to, Rights::of(&[Ability::Read]), target)
}

fn deny(slot: u64, to: EntityId, target: GrantTarget) -> Grant {
    Grant::deny(grant_id(slot), to, Rights::of(&[Ability::Read]), target)
}

#[test]
fn an_inspection_counts_what_the_archives_end_has_withdrawn_since_the_point() {
    let home = home();
    let scope = GrantTarget::Scope(SCOPE);
    let [suspended, returned, member, group] = [1, 2, 3, 4].map(principal);
    change(&home, |tx| {
        for who in [suspended, returned, member] {
            tx.set_principal(who, true)?;
        }
        tx.add_member(member, group)?;
        tx.grant(&read(1, group, scope))?;
        tx.grant(&read(2, member, GrantTarget::Branch(MAIN)))?;
        tx.grant(&read(3, member, scope))
    });
    let mut archived = Archived::start(&home);
    change(&home, |tx| {
        tx.set_principal(suspended, false)?;
        tx.set_principal(returned, false)?;
        tx.remove_member(member, group)?;
        tx.revoke(scope, grant_id(1))?;
        tx.revoke(GrantTarget::Branch(MAIN), grant_id(2))?;
        // A wider allow withdraws nothing held before; a denial does.
        tx.grant(&read(4, returned, scope))?;
        tx.grant(&deny(5, returned, scope))
    });
    change(&home, |tx| tx.set_principal(returned, true));
    let by = (member, IntentDigest::new([1; 32]));
    spend(&home, by, proven(&home, by, (6, ONCE))).unwrap();
    // Grants on a branch the point lacks say nothing about its access.
    let fork = (home.fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)).unwrap();
    change(&home, |tx| {
        tx.grant(&deny(7, member, GrantTarget::Branch(fork)))
    });

    let chain = archived.through_now(&home);
    let through = chain.records().last().unwrap().lsn().get();
    let at = |lsn| archived.inspect(&chain, lsn).later_revocations;
    assert_eq!(
        at(archived.base.cut.through),
        LaterRevocations {
            through,
            principals: 1,
            memberships: 1,
            grants: 3,
            spent_nonces: 1,
            inapplicable: 0,
        }
    );
    // Cut between the suspensions and the return: only the spend is later.
    let between = at(archived.base.cut.through + 2);
    assert_eq!(
        between,
        LaterRevocations {
            through,
            spent_nonces: 1,
            ..LaterRevocations::default()
        }
    );
    assert!(!between.is_empty());
    assert!(at(through).is_empty());
}

#[test]
fn joining_a_group_counts_as_a_withdrawal_only_where_something_is_denied() {
    for denied in [false, true] {
        let home = home();
        let (who, group) = (principal(1), principal(4));
        admit(&home, who, SCOPE, &[Ability::Read]);
        let node = labelled(&home, "kept", 1);
        let scope = GrantTarget::Scope(SCOPE);
        if denied {
            change(&home, |tx| tx.grant(&deny(1, group, scope)));
        }
        let mut archived = Archived::start(&home);
        change(&home, |tx| tx.add_member(who, group));
        let reads = |home: &Home| {
            let view = home.view(MAIN, who, None).unwrap();
            view.get(node, LABEL).unwrap().is_some()
        };
        assert_eq!(reads(&home), !denied);
        let chain = archived.through_now(&home);
        match archived.restore(&chain, &RamDisk::new(), LaterAuthority::Refuse) {
            Restored::Child(child, report) => {
                assert!(!denied && report.later_revocations.is_empty());
                assert!(reads(&child));
            }
            Restored::RevokedLater(found) => {
                assert!(denied);
                assert_eq!(found.later_revocations.memberships, 1);
            }
        }
    }
}

#[test]
fn a_suspended_principal_returns_only_by_acknowledging_the_exact_inspection() {
    let home = home();
    let who = principal(1);
    admit(&home, who, SCOPE, &[Ability::Read]);
    let node = labelled(&home, "kept", 1);
    let mut archived = Archived::start(&home);
    change(&home, |tx| tx.set_principal(who, false));
    let chain = archived.through_now(&home);
    let point = archived.base.cut.through;
    let stale = archived.inspect(&chain, point);
    // The archive grows past what the operator read.
    change(&home, |tx| tx.add_member(who, principal(4)));
    let chain = archived.through_now(&home);
    let read = archived.inspect(&chain, point);
    assert_eq!(read.later_revocations.principals, 1);

    let disk = RamDisk::new();
    for undecided in [
        LaterAuthority::default(),
        LaterAuthority::Acknowledge(Box::new(stale)),
    ] {
        let Restored::RevokedLater(found) = archived.restore(&chain, &disk, undecided) else {
            panic!("a suspended principal's access came back unasked");
        };
        assert_eq!(*found, read);
        assert!(disk.contents("manifest").is_none());
    }
    let reads = |later| {
        let Restored::Child(child, report) = archived.restore(&chain, &RamDisk::new(), later)
        else {
            panic!("a decided restore publishes");
        };
        assert_eq!(report, read);
        let view = child.view(MAIN, who, None).unwrap();
        view.get(node, LABEL).unwrap().is_some()
    };
    assert!(reads(LaterAuthority::Acknowledge(Box::new(read))));
    assert!(!reads(LaterAuthority::Apply));
}

#[test]
fn a_program_nonce_spent_since_the_point_stays_spent_once_applied() {
    let home = home();
    let space = "worth.nonce.sso.family";
    change(&home, |tx| {
        tx.spend_program_nonce(space, b"before").map(drop)
    });
    let mut archived = Archived::start(&home);
    change(&home, |tx| {
        tx.spend_program_nonce(space, b"after").map(drop)
    });
    let chain = archived.through_now(&home);
    let found = archived.inspect(&chain, archived.base.cut.through);
    assert_eq!(found.later_revocations.spent_nonces, 1);
    let Restored::RevokedLater(_) =
        archived.restore(&chain, &RamDisk::new(), LaterAuthority::Refuse)
    else {
        panic!("a later spend withholds the point unless decided");
    };
    let Restored::Child(child, _) =
        archived.restore(&chain, &RamDisk::new(), LaterAuthority::Apply)
    else {
        panic!("an applied restore publishes");
    };
    let records = child.home_records().unwrap();
    assert!(records.program_nonce_spent(space, b"before").unwrap());
    assert!(
        records.program_nonce_spent(space, b"after").unwrap(),
        "the restored point accepts no digest spent after it"
    );
    assert!(!records.program_nonce_spent(space, b"never").unwrap());
}

#[test]
fn two_denials_of_one_grant_wider_than_any_one_row_are_inapplicable() {
    let home = home();
    let who = principal(1);
    let scope = GrantTarget::Scope(SCOPE);
    let wide = |namespace: &str| {
        let ids = (0..200).map(|n| Ability::Custom(AbilityId::named(namespace, &format!("a{n}"))));
        Grant::deny(
            grant_id(1),
            who,
            Rights::of(&ids.collect::<Vec<_>>()),
            scope,
        )
    };
    change(&home, |tx| tx.grant(&wide("acme.before")));
    let mut archived = Archived::start(&home);
    change(&home, |tx| tx.grant(&wide("acme.after")));
    let chain = archived.through_now(&home);
    let found = archived.inspect(&chain, archived.base.cut.through);
    assert_eq!(found.later_revocations.grants, 1);
    assert_eq!(found.later_revocations.inapplicable, 1);
    let Restored::RevokedLater(refused) =
        archived.restore(&chain, &RamDisk::new(), LaterAuthority::Refuse)
    else {
        panic!("a denial no row over the point holds withholds it");
    };
    assert_eq!(*refused, found);
}

#[test]
fn isolated_restore_preserves_the_private_writer_key() {
    let source = home();
    let mut archived = Archived::start(&source);
    let chain = archived.through_now(&source);
    let disk = RamDisk::new();
    let Restored::Child(child, _) = archived.restore(&chain, &disk, LaterAuthority::Refuse) else {
        panic!("the base has no later withdrawals");
    };
    let expected = fixture::on(&source, MAIN, "next");
    // Restores are inert. Compare the freshly allocated draft handle
    // without trying to publish an action on the isolated child.
    let mut draft = child.begin(MAIN, None).unwrap();
    assert_eq!(fixture::label(&mut draft, "next", 1), expected);
}
