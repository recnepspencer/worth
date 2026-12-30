use worth_query_decl::{
    FieldRef, FieldType, Read, ReadsField, WorthReadSet, WorthReads, WorthRow, WorthSchema,
};

#[derive(WorthSchema)]
#[worth(entity = "billing.account")]
struct Account {
    pin: u64,
    credit: u64,
}

#[derive(WorthReads)]
#[worth(reads(Account::CREDIT))]
struct Balance;

#[test]
fn placed_handle_selects_the_matching_permission_and_manifest_entry() {
    fn accepts<C: ReadsField<E, F>, E: WorthRow, T: FieldType, const F: u16>(_: FieldRef<E, T, F>) {
    }
    accepts::<Balance, _, _, _>(Account::CREDIT);
    assert_eq!(Balance::READS, &[Read::Field(Account::CREDIT.id())]);
}
