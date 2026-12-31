use worth_query_host::{Receipt, Session};
use worth_query_open::{RecoveryLimits, VerifiedPrefix};
use worth_query_ops::{BackupArchive, Coverage};

fn unverified<P>(session: &Session<P>, archive: &BackupArchive, coverage: &Coverage<'_>, receipt: Receipt) {
    session.archive_status();
    session.archive_step(archive, 1);
    archive.coverage(receipt, RecoveryLimits::default());
    coverage.select(receipt);
    let _: VerifiedPrefix<'_> = receipt;
}

fn main() {}
