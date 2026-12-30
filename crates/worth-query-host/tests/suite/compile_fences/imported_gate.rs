//! Compile names.rs as the library `parts` and this file as its consumer.
use parts::{Face, Imported, Names, Part};
use worth_query_decl::*;

#[derive(WorthReferenceGate)]
#[worth(gate = "release.references")]
struct ReleaseReferences;

#[test]
fn imported_ask_is_discovered_without_a_field_list() {
    const POLICY: BranchPolicyDecl = BranchPolicyDecl::new(
        "release.policy",
        &[BranchGateDecl::reference::<ReleaseReferences>()],
        &[],
    );
    let parts = ProgramParts::new()
        .entities(&[Part::ENTITY, Face::ENTITY, Imported::ENTITY])
        .naming(&[Names::SCHEME])
        .policies(&[POLICY]);
    let program = ProgramDecl::assemble("pick", 1, &parts).unwrap();
    assert_eq!(
        program.reference_fields(ReleaseReferences::NAME),
        Some([(Imported::ENTITY.table(), Imported::FACE.index())].as_slice())
    );
}
