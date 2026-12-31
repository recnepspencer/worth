use super::*;

// All persisted coordinates match. Only the variant differs.
#[derive(WorthSchema)]
#[worth(entity = "catalog.item", frozen_when(STATE = ItemState::Draft))]
pub struct Changed {
    pub state: ItemState,
    pub revision: u32,
}

worth_program! {
    pub struct Original;
    name: "catalog",
    entities: [Item],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

worth_program! {
    pub struct Revised;
    name: "catalog",
    entities: [Changed],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn reopening_cannot_change_only_the_frozen_variant() {
    let disk = RamDisk::new();
    let home = Home::<Original>::open(RamMedia::new(&disk), config())
        .unwrap()
        .0;
    principal(&home, "editor", OWNER);
    home.checkpoint().unwrap();
    home.close().unwrap();
    drop(home);
    let result = Home::<Revised>::open(RamMedia::new(&disk), config());
    assert!(matches!(result, Err(Error::Relational(inner))
        if matches!(*inner, worth_relational::Error::Schema("incompatible index or derived declarations"))));
}
