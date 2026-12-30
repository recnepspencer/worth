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

use worth_query_decl::{
    EntityRef, FieldPolicy, ProgramDecl, ProgramParts, WorthEntity, WorthProducer,
};

#[derive(WorthSchema)]
#[worth(entity = "billing.entry", disclosed_with = Account)]
struct Entry {
    account: EntityRef<Account>,
    position: u64,
    #[worth(sensitive)]
    amount: u64,
}

#[derive(WorthReads)]
#[worth(reads(Entry::AMOUNT))]
struct Amount;

#[derive(WorthReads)]
#[worth(includes(Amount))]
struct Amounts;

#[derive(WorthProducer)]
#[worth(producer = "billing.balance", subject = Entry, rank = Entry::POSITION,
    owner = Entry::ACCOUNT, uses_earlier(Statement))]
struct Running;

#[derive(WorthProducer)]
#[worth(producer = "billing.statement", subject = Entry, rank = Entry::POSITION,
    owner = Entry::ACCOUNT, uses(Running), includes(Amounts))]
struct Statement;

#[test]
fn recursive_earlier_outputs_inherit_the_gate_of_a_nested_set_in_either_order() {
    const PARTS: ProgramParts = ProgramParts::new().entities(&[Entry::ENTITY, Account::ENTITY]);
    for parts in [
        PARTS.producers(&[Running::PRODUCER, Statement::PRODUCER]),
        PARTS.producers(&[Statement::PRODUCER, Running::PRODUCER]),
    ] {
        let program = ProgramDecl::assemble("billing", 1, &parts).unwrap();
        for name in [Running::NAME, Statement::NAME] {
            assert_eq!(program.produced_policy(name), Some(FieldPolicy::Sensitive));
        }
    }
}

#[derive(WorthReads)]
#[worth(reads_earlier(Entry::AMOUNT))]
struct Previous;

#[derive(WorthProducer)]
#[worth(producer = "billing.invalid", subject = Entry, includes(Previous))]
struct Unranked;

#[test]
fn a_set_cannot_introduce_an_earlier_read_without_a_rank() {
    let parts = ProgramParts::new()
        .entities(&[Account::ENTITY, Entry::ENTITY])
        .producers(&[Unranked::PRODUCER]);
    let refusal = ProgramDecl::assemble("billing", 1, &parts).unwrap_err();
    assert!(refusal.to_string().contains("rank and owner"), "{refusal}");
}

#[derive(worth_query_decl::WorthManagedIndex)]
#[worth(index = "billing.by_amount", on = Entry, ordered(amount))]
struct ByAmount;

#[derive(WorthProducer)]
#[worth(producer = "billing.total", subject = Entry, probes(ByAmount))]
struct Total;

#[test]
fn probing_a_sensitive_key_protects_the_default_unit_result() {
    use worth_query_decl::{decode_atomic, encode_atomic, WorthIndex};
    let parts = ProgramParts::new()
        .entities(&[Account::ENTITY, Entry::ENTITY])
        .indexes(&[ByAmount::INDEX])
        .producers(&[Total::PRODUCER]);
    let program = ProgramDecl::assemble("billing", 1, &parts).unwrap();
    assert_eq!(
        program.produced_policy(Total::NAME),
        Some(FieldPolicy::Sensitive)
    );
    let value: <Total as WorthProducer>::Output = ();
    let encoded = encode_atomic(&value).unwrap();
    decode_atomic::<()>(&encoded).unwrap();
    assert!(decode_atomic::<bool>(&encoded).is_err());
}
