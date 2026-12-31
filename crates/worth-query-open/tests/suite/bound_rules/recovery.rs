//! A restored child and an installed release lower the program exactly as
//! an opened home does: each admits only a builder binding every host-bound
//! rule, and refuses before it touches the child's directory.

use std::time::Duration;

use worth_query_host::HomeId;
use worth_query_open::DirectoryMode::{self, CreateOnly, ExistingOnly};
use worth_query_open::{CursorKey, HomeBuilder, HomeConfig, RamDisk, RamMedia, RecoveryLimits};
use worth_query_ops::{BackupArchive, BackupRequest};

use super::super::directory_open::{image, in_directory};
use super::super::fixture::{clock, HOME};
use super::{
    bound, config, item, lot, open, put, unbound, Kinds, Lots, KINDS, KIND_A, LENIENT, LOAD,
    MISSING, STRICT,
};

const CHILD: HomeId = HomeId::from_bytes([5; 16]);

#[test]
fn recovery_doors_admit_only_a_home_binding_every_rule() {
    in_directory("bound-recovery", |path| {
        let limits = RecoveryLimits::default();
        let request = BackupRequest {
            attempt: [3; 32],
            deployment: [1; 32],
            limits,
        };
        let mut archive = BackupArchive::create(path).unwrap();
        let receipt = {
            let (home, session) = open(&RamDisk::new(), STRICT);
            put(&session, lot(&session), item(1, KIND_A, 10)).unwrap();
            worth_query_ops::OpsHome::new(&home)
                .backup(&mut archive, request)
                .unwrap()
        };
        let verified = || archive.verify(receipt.id, limits).unwrap();
        let source =
            || worth_query_open::HomeBuilder::<Lots>::new(RamMedia::new(&RamDisk::new()), config());
        unbound(
            source().installed_release(request.deployment),
            KINDS,
            MISSING,
        );
        let half = source().bind_changes::<Kinds>(|_| Ok(()));
        unbound(half.installed_release(request.deployment), LOAD, MISSING);
        let release = bound(source(), LENIENT)
            .installed_release(request.deployment)
            .unwrap();
        verified().inspect(&release, limits).unwrap();

        let child = path.with_extension("child");
        let builder = |mode: DirectoryMode| -> HomeBuilder<Lots> {
            let later = clock();
            later.advance(Duration::from_secs(30)).unwrap();
            let config = HomeConfig::new(CHILD, later, CursorKey::new([9; 32]));
            worth_query_open::HomeBuilder::<Lots>::directory(&child, mode, config).recovery_source(
                worth_query_open::RecoveryOptions::new(HOME, request.deployment),
            )
        };
        unbound(
            builder(CreateOnly).restore_isolated(verified()),
            KINDS,
            MISSING,
        );
        assert!(image(&child).is_empty(), "nothing was restored");
        let (restored, report) = bound(builder(CreateOnly), LENIENT)
            .restore_isolated(verified())
            .unwrap();
        assert_eq!(report.destination, CHILD);
        restored.close().unwrap();
        let written = image(&child);
        unbound(builder(ExistingOnly).open_isolated(), KINDS, MISSING);
        assert_eq!(image(&child), written, "nothing was opened");
        bound(builder(ExistingOnly), STRICT)
            .open_isolated()
            .unwrap()
            .close()
            .unwrap();
    });
}
