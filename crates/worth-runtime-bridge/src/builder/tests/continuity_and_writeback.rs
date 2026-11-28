use super::support::*;
use crate::builder::RuntimeBridgeBuilder;

#[test]
fn build_accepts_optional_writeback_authority() {
    let runtime = RuntimeBridgeBuilder::new()
        .with_relational_source(TestSource)
        .with_signal_sink(TestSink)
        .with_writeback_authority(TestWritebackAuthority)
        .register_mapping(exact_registration("user-profile-name"))
        .build()
        .expect("builder should accept optional writeback authority");

    assert!(runtime.writeback_authority().is_some());
}
