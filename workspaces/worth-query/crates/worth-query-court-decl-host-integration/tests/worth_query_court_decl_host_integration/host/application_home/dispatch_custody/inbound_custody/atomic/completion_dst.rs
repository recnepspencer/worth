//! Seeded duplicate order across the canonical callback completion and Directory reopen.

use super::*;
use worth_dst::{DstRunner, Seed, Spec, Trace};

#[test]
fn inbound_completion_dst_preserves_one_canonical_domain_effect() {
    let spec = Spec::new(Seed::new(1106), 0, 1);
    let trace = DstRunner::run(&spec, |_, runner| {
        let first = runner.rng().pick(&[91, 92]);
        let duplicate = if first == 91 { 92 } else { 91 };
        let balance = runner.rng().pick(&[455, 1024, 1234]);
        let owners = Owners::new();
        let lease = checkpoint_capture::lease(128 << 20);
        let execution = worth_execution::ExecutionRequest::leased(&lease);
        let (home, rail) = owners.open(execution, true, &[Outcome::Acknowledged]);
        let (_, scope) = pending_support::scope();
        let verifier = Arc::new(PinnedVerifier::new("atomic-callback-audience"));
        let route = install_atomic_route(&home, verifier.clone(), 46, signed_balance);
        let effect = emit_notice(&home, AtomicNoticeIntent(balance), balance, &scope);
        let initial_handlers = owners.handlers.load(Ordering::SeqCst);
        let effects = || owners.handlers.load(Ordering::SeqCst) - initial_handlers;
        let terminal_seen = |home: &Home, route: &Route| {
            home.inbound()
                .observe_terminal(&route.handle, effect.token)
                .is_some()
        };
        let original = route.message(&owners, &effect, first);
        let other = route.message(&owners, &effect, duplicate);
        assert!(!terminal_seen(&home, &route));
        let before = home.committed_basis_version();
        assert_eq!(receive(&home, &route, &original), Ok(Posture::Performed));
        assert!(home.committed_basis_version().changed_since(before));
        let canonical = terminal(&home, &route, &effect);
        completion_row(
            runner.trace(),
            "Complete",
            terminal_seen(&home, &route),
            effects(),
        )?;

        let after = home.committed_basis_version();
        for body in [&original, &other] {
            assert_eq!(receive(&home, &route, body), Ok(Posture::AlreadyCompleted));
            assert_eq!(terminal(&home, &route, &effect), canonical);
            assert!(!home.committed_basis_version().changed_since(after));
            completion_row(
                runner.trace(),
                "Duplicate",
                terminal_seen(&home, &route),
                effects(),
            )?;
        }
        assert_eq!(
            rail.contacts()
                .iter()
                .filter(|contact| contact.effect == effect.token)
                .count(),
            1,
        );
        close(home, &execution);

        let (home, rail) = owners.open(execution, false, &[]);
        let route = install_atomic_route(&home, verifier, 46, |_| {
            panic!("recovered completion must bypass the callback")
        });
        assert_eq!(terminal(&home, &route, &effect), canonical);
        completion_row(
            runner.trace(),
            "ReopenInbound",
            terminal_seen(&home, &route),
            effects(),
        )?;
        let reopened = home.committed_basis_version();
        assert_eq!(
            receive(&home, &route, &other),
            Ok(Posture::AlreadyCompleted)
        );
        assert_eq!(terminal(&home, &route, &effect), canonical);
        assert!(!home.committed_basis_version().changed_since(reopened));
        assert!(rail.contacts().is_empty());
        completion_row(
            runner.trace(),
            "Duplicate",
            terminal_seen(&home, &route),
            effects(),
        )?;
        close(home, &execution);
        std::fs::remove_dir_all(&owners.location).unwrap();
        Ok::<_, std::io::Error>(())
    })
    .unwrap();
    if let Some(dir) = std::env::var_os("WORTH_DST_TRACE_DIR") {
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("inbound-completion.ndjson"), trace.as_bytes()).unwrap();
    }
}

fn completion_row(
    trace: &mut Trace,
    action: &str,
    terminal: bool,
    effects: usize,
) -> std::io::Result<()> {
    assert!(terminal);
    assert_eq!(effects, 1);
    trace.push_json(&format!(
        r#"{{"action":"{action}","terminal":{terminal},"effects":{effects}}}"#
    ))
}
