use worth_query_decl::lowering::{
    FieldRef, FieldType, Read, WorthEntity, WorthIndex, WorthReadSet, WorthRow,
};
use worth_query_decl::{lowering::ReadsField, WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "billing.account")]
struct Account {
    pin: u64,
    credit: u64,
}

#[worth_query_decl::settle_inputs(reads(Account::CREDIT))]
struct Balance;

#[test]
fn placed_handle_selects_the_matching_permission_and_manifest_entry() {
    fn accepts<C: ReadsField<E, F>, E: WorthRow, T: FieldType, F>(_: FieldRef<E, T, F>) {}
    accepts::<Balance, _, _, _>(Account::CREDIT);
    assert_eq!(Balance::READS, &[Read::Field(Account::CREDIT.id())]);
}

use worth_query_decl::lowering::{FieldPolicy, WorthProducer};
use worth_query_decl::{lowering::ProgramParts, EntityRef, ProgramDecl, WorthProducer};

#[derive(WorthEntity)]
#[worth(name = "billing.entry", disclosed_with = Account)]
struct Entry {
    account: EntityRef<Account>,
    position: u64,
    #[worth(sensitive)]
    amount: u64,
}

#[worth_query_decl::settle_inputs(reads(Entry::AMOUNT))]
struct Amount;

#[worth_query_decl::settle_inputs(includes(Amount))]
struct Amounts;

#[derive(WorthProducer)]
#[worth(name = "billing.balance", subject = Entry, rank = Entry::POSITION,
    owner = Entry::ACCOUNT, uses_earlier(Statement), output = u64)]
struct Running;

#[derive(WorthProducer)]
#[worth(name = "billing.statement", subject = Entry, rank = Entry::POSITION,
    owner = Entry::ACCOUNT, uses(Running), includes(Amounts), output = u64)]
struct Statement;

#[test]
fn recursive_earlier_outputs_inherit_the_gate_of_a_nested_set_in_either_order() {
    const PARTS: ProgramParts = ProgramParts::new().entities(&[Entry::ENTITY, Account::ENTITY]);
    for parts in [
        PARTS.producers(&[Running::PRODUCER, Statement::PRODUCER]),
        PARTS.producers(&[Statement::PRODUCER, Running::PRODUCER]),
    ] {
        let program = ProgramDecl::assemble("billing", 1, &parts).unwrap();
        for name in [Running::PRODUCER.name(), Statement::PRODUCER.name()] {
            assert_eq!(program.produced_policy(name), Some(FieldPolicy::Sensitive));
        }
    }
}

#[worth_query_decl::settle_inputs(reads_earlier(Entry::AMOUNT))]
struct Previous;

#[derive(WorthProducer)]
#[worth(name = "billing.invalid", subject = Entry, includes(Previous), output = u64)]
struct Unranked;

#[test]
fn a_set_cannot_introduce_an_earlier_read_without_a_rank() {
    let parts = ProgramParts::new()
        .entities(&[Account::ENTITY, Entry::ENTITY])
        .producers(&[Unranked::PRODUCER]);
    let refusal = ProgramDecl::assemble("billing", 1, &parts).unwrap_err();
    assert!(refusal.to_string().contains("rank and owner"), "{refusal}");
}

#[derive(worth_query_decl::WorthIndex)]
#[worth(name = "billing.by_amount", on = Entry, ordered(amount))]
struct ByAmount;

type ProbeResult = ();
#[derive(WorthProducer)]
#[worth(name = "billing.total", subject = Entry, probes(ByAmount), output = ProbeResult)]
struct Total;

#[test]
fn probing_a_sensitive_key_protects_a_unit_result() {
    use worth_query_decl::lowering::WorthIndex;
    use worth_query_decl::{lowering::decode_atomic, lowering::encode_atomic};
    let parts = ProgramParts::new()
        .entities(&[Account::ENTITY, Entry::ENTITY])
        .indexes(&[ByAmount::INDEX])
        .producers(&[Total::PRODUCER]);
    let program = ProgramDecl::assemble("billing", 1, &parts).unwrap();
    assert_eq!(
        program.produced_policy(Total::PRODUCER.name()),
        Some(FieldPolicy::Sensitive)
    );
    let value: <Total as WorthProducer>::Output = ();
    let encoded = encode_atomic(&value).unwrap();
    decode_atomic::<()>(&encoded).unwrap();
    assert!(decode_atomic::<bool>(&encoded).is_err());
}

#[test]
fn current_reads_dominate_an_included_prefix_probe_in_either_order() {
    #[worth_query_decl::settle_inputs(probes_earlier(ByAmount))]
    struct Prefix;

    #[derive(WorthProducer)]
    #[worth(name = "billing.prefix", subject = Entry, rank = Entry::POSITION,
        owner = Entry::ACCOUNT, includes(Prefix), output = u64)]
    struct Count;

    const EARLIER: Read = Read::Includes(Prefix::READS);
    const CURRENT: Read = Read::Probes(&ByAmount::INDEX);
    const AMOUNT: Read = Read::Field(Entry::AMOUNT.id());
    const OUTPUT: Read = Read::UsesEarlier(
        worth_query_decl::lowering::ProducerRef::of::<Running>(),
        Entry::ROW_NAME,
    );
    let emitted = |row: &str| row == Entry::ROW_NAME;
    for producer in [Count::PRODUCER, Count::PRODUCER.reads(&[OUTPUT])] {
        let earlier = producer.earlier_reads(emitted);
        assert!(earlier(Entry::ROW_NAME, false));
        assert!(!earlier(Entry::ROW_NAME, true));
        assert!(!producer.earlier_reads(|_| false)(Entry::ROW_NAME, false));
    }
    for producer in [
        Count::PRODUCER.reads(&[OUTPUT, CURRENT]),
        Count::PRODUCER.reads(&[AMOUNT, OUTPUT]),
        Count::PRODUCER.reads(&[EARLIER, CURRENT]),
        Count::PRODUCER.reads(&[CURRENT, EARLIER]),
        Count::PRODUCER.reads(&[EARLIER, AMOUNT]),
        Count::PRODUCER.reads(&[AMOUNT, EARLIER]),
    ] {
        assert!(!producer.earlier_reads(emitted)(Entry::ROW_NAME, false));
    }
}

#[test]
fn a_name_follows_the_reach_of_its_row() {
    use worth_query_decl::lowering::WorthNamingScheme;
    use worth_query_decl::{advanced_naming::WorthNameRole, advanced_naming::WorthNamingScheme};
    #[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
    #[worth(name = "billing.roles")]
    #[repr(u16)]
    enum Role {
        Whole = 1,
    }
    #[derive(WorthNamingScheme)]
    #[worth(name = "billing.entries", entity = Entry, role = Role)]
    struct Entries;

    const NAMES: Read = Read::Names(&Entries::SCHEME);
    const EARLIER: Read = Read::Earlier(Entry::AMOUNT.id());
    const CURRENT: Read = Read::Field(Entry::AMOUNT.id());
    let reach = |reads| {
        Running::PRODUCER
            .reads(reads)
            .earlier_reads(|row| row == Entry::ROW_NAME)(Entry::ROW_NAME, false)
    };
    assert!(reach(&[NAMES, EARLIER]));
    assert!(reach(&[EARLIER, NAMES]));
    assert!(!reach(&[NAMES]));
    assert!(!reach(&[NAMES, EARLIER, CURRENT]));
}

#[test]
fn every_graph_observation_inherits_the_bound_endpoint_capability() {
    use worth_query_decl::lowering::{TopologicalRank, WorthAbilities, WorthReach, WorthRelation};
    use worth_query_decl::{lowering::ProducerDecl, WorthAbilities, WorthReach};

    #[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
    #[worth(name = "billing.controls")]
    enum Controls {
        Audit,
    }

    #[derive(WorthEntity)]
    #[worth(name = "billing.posting", disclosed_with = Account)]
    struct Posting {
        account: EntityRef<Account>,
        position: u64,
        #[worth(public_projection)]
        reference: u64,
        #[worth(link = Replaces, capability = Controls::Audit)]
        prior: Option<EntityRef<Posting>>,
    }

    #[derive(worth_query_decl::WorthRelation)]
    #[worth(name = "billing.posted_in", from = Posting, to = Account)]
    struct PostedIn;

    #[derive(worth_query_decl::WorthRelation)]
    #[worth(name = "billing.replaces", from = Posting, to = Posting, max_out = 1, max_in = 1, on_delete = block)]
    struct Replaces;

    #[derive(worth_query_decl::WorthRelation)]
    #[worth(name = "billing.latest", from = Posting, to = Posting, max_out = 1)]
    struct Latest;

    #[derive(WorthReach)]
    #[worth(name = "billing.history", over = Posting, along(Replaces), rows = 32, edges = 32)]
    struct History;

    #[derive(WorthProducer)]
    #[worth(name = "billing.revised", subject = Posting, rank = Posting::POSITION,
        owner = Posting::ACCOUNT, reaches(History), output = u64)]
    struct Revised;

    const PARTS: ProgramParts = ProgramParts::new()
        .entities(&[Account::ENTITY, Posting::ENTITY])
        .abilities(&[Controls::ABILITIES])
        .relations(&[PostedIn::RELATION, Replaces::RELATION, Latest::RELATION])
        .topological_ranks(&[TopologicalRank::new(
            Posting::POSITION,
            &PostedIn::RELATION,
            &[Replaces::RELATION],
        )])
        .reaches(&[History::REACH]);
    const DIRECT: Read = Read::Linked(&ProducerDecl::linked_field::<Replaces, _, _>(
        Posting::REFERENCE,
    ));
    const BACK: Read = Read::Linked(&ProducerDecl::linked_through::<Latest, Replaces, _, _>(
        Posting::REFERENCE,
    ));
    const CASES: [ProgramParts; 7] = [
        PARTS.producers(&[Revised::PRODUCER]),
        PARTS.producers(&[Revised::PRODUCER.reads(&[Read::Outgoing(&Replaces::RELATION)])]),
        PARTS.producers(&[Revised::PRODUCER.reads(&[Read::Incoming(&Replaces::RELATION)])]),
        PARTS.producers(&[Revised::PRODUCER.reads(&[Read::Predecessor(&Replaces::RELATION)])]),
        PARTS.producers(&[Revised::PRODUCER.reads(&[Read::Disputes(&Replaces::RELATION)])]),
        PARTS.producers(&[Revised::PRODUCER.reads(&[DIRECT])]),
        PARTS.producers(&[Revised::PRODUCER.reads(&[BACK])]),
    ];
    for inputs in CASES {
        let program = ProgramDecl::assemble("billing", 1, &inputs).unwrap();
        assert_eq!(
            program.produced_policy(Revised::PRODUCER.name()),
            Some(FieldPolicy::Capability(Controls::Audit.id()))
        );
    }
}
