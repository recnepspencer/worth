use worth_query_host::{AuditInterval, Session};
fn export<P>(session: &Session<P>, interval: AuditInterval) {
    session.export_audit(interval, &mut Vec::new());
}
fn main() {}
