use worth_query_host::{AnchorRequest, AuditInterval, Coverage, Error};
fn export(custody: &Coverage<'_>, interval: AuditInterval) -> Result<AnchorRequest, Error> {
    custody.export_audit(interval, &mut Vec::new())
}
fn main() {}
