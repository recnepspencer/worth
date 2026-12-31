use super::*;

// All persisted coordinates match. Only the variant differs.
#[derive(WorthEntity)]
#[worth(name = "catalog.item", frozen_when(STATE = ItemState::Draft))]
pub struct Changed {
    pub state: ItemState,
    pub revision: u32,
}

worth_program! {
    pub struct Original;
    name: "catalog",


    declare: [Item],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

worth_program! {
    pub struct Revised;
    name: "catalog",


    declare: [Changed],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn reopening_cannot_change_only_the_frozen_variant() {
    let disk = RamDisk::new();
    let home = worth_query_open::HomeBuilder::<Original>::new(RamMedia::new(&disk), config())
        .open()
        .unwrap()
        .0;
    principal(&home, "editor", OWNER);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    home.close().unwrap();
    drop(home);
    let result =
        worth_query_open::HomeBuilder::<Revised>::new(RamMedia::new(&disk), config()).open();
    assert!(
        matches!(result, Err(ref __e) if __e.code() == "REL_SCHEMA" && __e.to_string().contains("incompatible index or derived declarations"))
    );
}
