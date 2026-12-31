use worth_query_host::Session;
use worth_query_ops::AuditInterval;
fn export<P>(session: &Session<P>, interval: AuditInterval) {
    session.export_audit(interval, &mut Vec::new());
}
fn main() {}
