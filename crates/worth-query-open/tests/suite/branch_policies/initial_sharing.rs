use super::{clock, member, Ability, CursorKey, HomeConfig, RamDisk, RamMedia, Shop, HOME, MAIN};
use worth_query_ops::OpsRefTransactionExt;
#[test]
fn reopening_keeps_an_administrators_private_main() {
    let disk = RamDisk::new();
    let open = || {
        worth_query_open::HomeBuilder::<Shop>::new(
            RamMedia::new(&disk),
            HomeConfig::new(HOME, clock(), CursorKey::new([7; 32])),
        )
        .open()
        .unwrap()
        .0
    };
    let home = open();
    let private = worth_query_decl::BranchProtection::open();
    assert_ne!(
        worth_query_ops::OpsHome::new(&home)
            .governance()
            .protection(MAIN)
            .unwrap(),
        private
    );
    // Remove the approval rule before the administrator changes sharing.
    worth_query_ops::OpsHome::new(&home)
        .governance()
        .protect(MAIN, private)
        .unwrap();
    let admin = member(&home, "admin", &[], &[Ability::Read, Ability::Protect]);
    admin
        .branches()
        .ref_transaction()
        .unwrap()
        .set_sharing(MAIN, worth_query_ops::Sharing::Private)
        .publish(None)
        .unwrap();
    drop(admin);
    home.close().unwrap();
    drop(home);
    assert_eq!(
        worth_query_ops::OpsHome::new(&open())
            .governance()
            .protection(MAIN)
            .unwrap(),
        private
    );
}
