//! Restoring an identity home to a point before its families ended: the
//! records rewind, but a restore that applies later revocations keeps
//! every ending, and one that was not told what to do refuses.
use super::fixture::*;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};
use worth_query_host::{Error as HostError, Home, HomeId};
use worth_query_open::{
    CursorKey, DirectoryMode, HomeConfig, IsolatedHome, LaterAuthority, ManualClock, RecoveryLimits,
};
use worth_query_ops::{
    ArchiveEnd, ArchivePlan, BackupArchive, BackupReceipt, BackupRequest, RangeReceipt,
};
use worth_sso::*;

const CLERK: u8 = 1;
const DEPLOYMENT: [u8; 32] = [3; 32];
const CHILD: HomeId = HomeId::from_bytes([71; 16]);

fn plan() -> ArchivePlan {
    ArchivePlan {
        archive_id: [12; 32],
        request: BackupRequest {
            attempt: [2; 32],
            deployment: DEPLOYMENT,
            limits: RecoveryLimits::default(),
        },
        hold_bytes_cap: 1 << 24,
        max_frames_per_range: 64,
    }
}

/// Runs `test` in a directory of its own, removed after.
pub(super) fn in_directory(name: &str, test: impl FnOnce(&Path) -> Test) -> Test {
    let parent =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("sso-{name}-{}", std::process::id()));
    fs::create_dir_all(&parent)?;
    // Archive custody rejects symlink ancestors, including macOS /tmp.
    let outcome = test(&parent.canonicalize()?.join("home"));
    fs::remove_dir_all(parent)?;
    outcome
}

/// An identity home in directory `path`, on `clock`.
pub(super) fn directory_home(path: &Path, clock: &Arc<ManualClock>) -> Test<Home<Identity>> {
    let config = HomeConfig::new(HOME, clock.clone(), CursorKey::new([3; 32]));
    let custody = Arc::new(Custody::new()?).key_custody();
    Ok(
        worth_query_open::HomeBuilder::directory(path, DirectoryMode::CreateOnly, config)
            .provide(custody)
            .open()?
            .0,
    )
}

/// An archive of a home, begun at a point every later commit follows.
pub(super) struct Archiving {
    path: PathBuf,
    dst: BackupArchive,
    base: BackupReceipt,
}

impl Archiving {
    /// The home as it stands now is the point.
    pub(super) fn begin(home: &Home<Identity>, path: &Path) -> Test<Self> {
        let path = path.with_extension("archive");
        fs::create_dir(&path)?;
        let mut dst = BackupArchive::create(&path)?;
        let base = worth_query_ops::OpsHome::new(home).start_archive(&mut dst, plan())?;
        worth_query_ops::OpsHome::new(home).activate_archive(&base)?;
        Ok(Self { path, dst, base })
    }

    /// Takes in every commit since the point and ends the archive.
    pub(super) fn end(mut self, home: &Home<Identity>) -> Test<Archived> {
        let storage = &home;
        let mut tip = None;
        for _ in 0..64 {
            let status = worth_query_ops::OpsHome::new(storage).archive_step(&mut self.dst, 64)?;
            tip = status.acknowledged.or(tip);
            if status.held_bytes == 0 && tip.is_some() {
                break;
            }
        }
        worth_query_ops::OpsHome::new(storage).end_archive(plan().archive_id, ArchiveEnd::Drain)?;
        Ok(Archived {
            tip: tip.ok_or("the archive acknowledged nothing")?,
            through: self.base.cut.through,
            path: self.path,
        })
    }
}

/// An ended archive, whose point a restore brings back.
pub(super) struct Archived {
    path: PathBuf,
    tip: RangeReceipt,
    through: u64,
}

impl Archived {
    /// Restores the point into a new child named `name`, deciding later
    /// revocations as `later` says.
    pub(super) fn restore(
        &self,
        name: &str,
        clock: &Arc<ManualClock>,
        later: LaterAuthority,
    ) -> Result<IsolatedHome<Identity>, HostError> {
        let dst = BackupArchive::open(&self.path)?;
        let coverage = dst.coverage(self.tip, RecoveryLimits::default())?;
        let point = coverage.at_lsn(self.through)?;
        let config = HomeConfig::new(CHILD, clock.clone(), CursorKey::new([3; 32]));
        let child = worth_query_open::HomeBuilder::<Identity>::directory(
            self.path.with_extension(name),
            DirectoryMode::CreateOnly,
            config,
        );
        let restored = child
            .recovery_source(worth_query_open::RecoveryOptions::new(HOME, DEPLOYMENT))
            .later_authority(later)
            .restore_through(coverage.select(point)?)?;
        Ok(restored.0)
    }
}

#[test]
fn a_restore_applying_later_revocations_keeps_every_family_that_ended_after_its_point() -> Test {
    in_directory("restore", |path| {
        let clock = Arc::new(ManualClock::new(NOW));
        let home = directory_home(path, &clock)?;
        let custody = Arc::new(Custody::new()?);
        let idp = IdentityHome::open(home.clone(), custody.key_custody())?;
        idp.register_subject(subject(CLERK))?;
        let sign_in = || idp.issue_session(auth(subject(CLERK)));
        let (signed_out, reused, standing) = (sign_in()?, sign_in()?, sign_in()?);
        let retired = idp.rotate_signing_key()?;
        let archiving = Archiving::begin(&home, path)?;

        // After the point: one sign-out, one reuse, one retirement.
        idp.logout(signed_out.family_id)?;
        idp.rotate_refresh(&reused.refresh, AUDIENCE)?;
        assert_refused!(
            idp.rotate_refresh(&reused.refresh, AUDIENCE),
            Error::TokenReuseDetected
        );
        idp.retire_signing_key(retired)?;
        let epoch = idp.revocation_epoch()?;
        assert_eq!(epoch, 2);
        let archived = archiving.end(&home)?;
        let service = idp.service_principal();
        drop((idp, home));

        let undecided = archived.restore("undecided", &clock, LaterAuthority::Refuse);
        let Err(refused) = undecided else {
            return Err("later endings came back unasked".into());
        };
        use worth_query_open::OpenErrorExt;
        let later = Box::new(
            *refused
                .revoked_later()
                .ok_or("later endings came back unasked")?,
        );
        assert!(later.later_revocations.spent_nonces > 0);

        let restored = archived.restore("applied", &clock, LaterAuthority::Apply)?;
        let mut identity = RestoredIdentity::new(&restored, service);
        assert!(!identity.is_family_standing(signed_out.family_id)?);
        assert!(!identity.is_family_standing(reused.family_id)?);
        assert!(identity.is_family_standing(standing.family_id)?);
        assert!(!identity.is_family_standing([0; 16])?);
        assert!(identity.is_key_retired(retired)?);
        assert_eq!(identity.revocation_epoch()?, epoch);
        restored.close()?;

        // The records alone rewound: an operator who acknowledges the later
        // revocations gets the point's sign-ins back as they stood.
        let acknowledged =
            archived.restore("acknowledged", &clock, LaterAuthority::Acknowledge(later))?;
        let mut identity = RestoredIdentity::new(&acknowledged, service);
        assert!(identity.is_family_standing(signed_out.family_id)?);
        assert!(identity.is_family_standing(reused.family_id)?);
        assert!(!identity.is_key_retired(retired)?);
        assert_eq!(identity.revocation_epoch()?, 0);
        acknowledged.close()?;
        Ok(())
    })
}
