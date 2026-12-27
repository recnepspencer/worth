use super::{
    clock, member, Ability, CursorKey, Home, HomeConfig, RamDisk, RamMedia, Shop, HOME, MAIN,
};
#[test]
fn reopening_keeps_an_administrators_private_main() {
    let disk = RamDisk::new();
    let open = || {
        Home::<Shop>::open(
            RamMedia::new(&disk),
            HomeConfig::new(HOME, clock(), CursorKey::new([7; 32])),
        )
        .unwrap()
        .0
    };
    let home = open();
    let private = worth_query_host::BranchProtection::open();
    assert_ne!(home.governance().protection(MAIN).unwrap(), private);
    // Remove the approval rule before the administrator changes sharing.
    home.governance().protect(MAIN, private).unwrap();
    let admin = member(&home, "admin", &[], &[Ability::Read, Ability::Protect]);
    admin
        .branches()
        .ref_transaction()
        .unwrap()
        .set_sharing(MAIN, worth_query_host::Sharing::Private)
        .publish(None)
        .unwrap();
    drop(admin);
    home.close().unwrap();
    drop(home);
    assert_eq!(open().governance().protection(MAIN).unwrap(), private);
}
