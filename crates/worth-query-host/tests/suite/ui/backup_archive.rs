use worth_query_host::{BackupArchive, Coverage, Receipt, RecoveryLimits, Session, VerifiedPrefix};

fn unverified<P>(session: &Session<P>, archive: &BackupArchive, coverage: &Coverage<'_>, receipt: Receipt) {
    session.archive_status();
    session.archive_step(archive, 1);
    archive.coverage(receipt, RecoveryLimits::default());
    coverage.select(receipt);
    let _: VerifiedPrefix<'_> = receipt;
}

fn main() {}
