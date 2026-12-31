use std::fs;
use worth_query_open::OpenErrorExt;

use worth_query_host::{Error, HomeId, PrincipalStatus};
use worth_query_open::DirectoryMode::{CreateOnly, ExistingOnly};

use super::{in_directory, open};
use crate::suite::fixture::HOME;

#[test]
fn foreign_home_refusal_reports_stored_home_id_without_parsing() {
    in_directory("foreign-home", |path| {
        let missing = open(path, ExistingOnly, HOME).err().expect("must refuse");
        assert_eq!(missing.spec().code, "STORE_NOT_FOUND");
        assert_eq!(missing.foreign_home(), None);

        let (home, _) = open(path, CreateOnly, HOME).unwrap();
        home.govern(|tx| tx.set_principal(b"owner", true)).unwrap();
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();

        let locked = open(path, ExistingOnly, HomeId::from_bytes([0; 16]))
            .err()
            .expect("lock must refuse before foreign-home");
        assert_eq!(locked.spec().code, "STORE_WRITER_LOCKED");
        assert_eq!(locked.foreign_home(), None);
        drop(home);

        let moved = path.with_file_name("moved-home");
        fs::rename(path, &moved).unwrap();

        let probe = HomeId::from_bytes([0; 16]);
        let refused = open(&moved, ExistingOnly, probe)
            .err()
            .expect("must refuse");
        assert_eq!(refused.spec().code, "STORE_FOREIGN_HOME");
        assert_eq!(refused.foreign_home(), Some(HOME));

        let found = refused.foreign_home().unwrap();
        let (reopened, report) = open(&moved, ExistingOnly, found).unwrap();
        assert!(!report.created && report.from_checkpoint);
        assert_eq!(
            worth_query_ops::OpsHome::new(&reopened)
                .governance()
                .find_principal(b"owner")
                .unwrap()
                .1,
            PrincipalStatus::Active
        );
        drop(reopened);

        let direct_store = Error::from(worth_store::Error::ForeignHome {
            expected: probe,
            found: HOME,
        });
        assert_eq!(direct_store.foreign_home(), Some(HOME));
        assert_eq!(
            worth_query_open::OpenErrorExt::foreign_home(&Error::foreign_view()),
            None
        );
    });
}
