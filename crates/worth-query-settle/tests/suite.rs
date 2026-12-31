//! Each installed program owns a single, scoped read fence.
use worth_query_decl::{worth_program, BranchAuthorization, RebacPolicy, WorthSchema};
use worth_query_settle::{SettleError, SettlementBindings};

#[derive(WorthSchema)]
#[worth(entity = "inventory.part")]
pub struct Part {
    pub quantity: i64,
}

worth_program! {
    pub struct Inventory;
    name: "inventory",
    entities: [Part],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn a_caught_read_poisons_only_the_active_installation() -> Result<(), SettleError> {
    let install = || {
        SettlementBindings::default().finish_governed::<Inventory, SettleError>(None, |_| Ok(()))
    };
    let (_, first) = install()?;
    let (_, other) = install()?;
    let result = first.confinement().confine(std::convert::identity, || {
        assert!(other.confinement().check().is_ok());
        assert!(matches!(
            first.confinement().check(),
            Err(SettleError::UnconfinedRead)
        ));
        Ok(())
    });
    assert!(matches!(result, Err(SettleError::UnconfinedRead)));
    first.confinement().check()
}
