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
    const PARTS: ProgramParts = ProgramParts {
        entities: &[Entry::ENTITY, Account::ENTITY],
        ..ProgramParts::EMPTY
    };
    for parts in [
        ProgramParts {
            producers: &[Running::PRODUCER, Statement::PRODUCER],
            ..PARTS
        },
        ProgramParts {
            producers: &[Statement::PRODUCER, Running::PRODUCER],
            ..PARTS
        },
    ] {
        let program = ProgramDecl::assemble("billing", 1, &parts).unwrap();
        for name in [Running::PRODUCER.name(), Statement::PRODUCER.name()] {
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
    let parts = ProgramParts {
        entities: &[Account::ENTITY, Entry::ENTITY],
        producers: &[Unranked::PRODUCER],
        ..ProgramParts::EMPTY
    };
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
    let parts = ProgramParts {
        entities: &[Account::ENTITY, Entry::ENTITY],
        indexes: &[ByAmount::INDEX],
        producers: &[Total::PRODUCER],
        ..ProgramParts::EMPTY
    };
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
    #[derive(WorthReads)]
    #[worth(probes_earlier(ByAmount))]
    struct Prefix;

    #[derive(WorthProducer)]
    #[worth(producer = "billing.prefix", subject = Entry, rank = Entry::POSITION,
        owner = Entry::ACCOUNT, includes(Prefix))]
    struct Count;

    use worth_query_decl::WorthIndex;
    const EARLIER: Read = Read::Includes(Prefix::READS);
    const CURRENT: Read = Read::Probes(&ByAmount::INDEX);
    const AMOUNT: Read = Read::Field(Entry::AMOUNT.id());
    const OUTPUT: Read = Read::UsesEarlier(
        worth_query_decl::ProducerRef::of::<Running>(),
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
    use worth_query_decl::{WorthNameRole, WorthNamingScheme};
    #[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
    #[worth(namespace = "billing.roles")]
    #[repr(u16)]
    enum Role {
        Whole = 1,
    }
    #[derive(WorthNamingScheme)]
    #[worth(scheme = "billing.entries", entity = Entry, role = Role)]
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
    use worth_query_decl::{
        ProducerDecl, TopologicalRank, WorthAbilities, WorthReach, WorthRelation,
    };

    #[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
    #[worth(abilities = "billing.controls")]
    enum Controls {
        Audit,
    }

    #[derive(WorthSchema)]
    #[worth(entity = "billing.posting", disclosed_with = Account)]
    struct Posting {
        account: EntityRef<Account>,
        position: u64,
        #[worth(public_projection)]
        reference: u64,
        #[worth(link = Replaces, capability = Controls::Audit)]
        prior: Option<EntityRef<Posting>>,
    }

    #[derive(WorthSchema)]
    #[worth(relation = "billing.posted_in", from = Posting, to = Account)]
    struct PostedIn;

    #[derive(WorthSchema)]
    #[worth(relation = "billing.replaces", from = Posting, to = Posting, max_out = 1, max_in = 1, on_delete = block)]
    struct Replaces;

    #[derive(WorthSchema)]
    #[worth(relation = "billing.latest", from = Posting, to = Posting, max_out = 1)]
    struct Latest;

    #[derive(WorthReach)]
    #[worth(reach = "billing.history", over = Posting, along(Replaces), rows = 32, edges = 32)]
    struct History;

    #[derive(WorthProducer)]
    #[worth(producer = "billing.revised", subject = Posting, rank = Posting::POSITION,
        owner = Posting::ACCOUNT, reaches(History))]
    struct Revised;

    const PARTS: ProgramParts = ProgramParts {
        entities: &[Account::ENTITY, Posting::ENTITY],
        abilities: &[Controls::ABILITIES],
        relations: &[PostedIn::RELATION, Replaces::RELATION, Latest::RELATION],
        topological_ranks: &[TopologicalRank::new(
            Posting::POSITION,
            &PostedIn::RELATION,
            &[Replaces::RELATION],
        )],
        reaches: &[History::REACH],
        ..ProgramParts::EMPTY
    };
    const DIRECT: Read = Read::Linked(&ProducerDecl::linked_field::<Replaces, _, _>(
        Posting::REFERENCE,
    ));
    const BACK: Read = Read::Linked(&ProducerDecl::linked_through::<Latest, Replaces, _, _>(
        Posting::REFERENCE,
    ));
    const CASES: [ProgramParts; 7] = [
        ProgramParts {
            producers: &[Revised::PRODUCER],
            ..PARTS
        },
        ProgramParts {
            producers: &[Revised::PRODUCER.reads(&[Read::Outgoing(&Replaces::RELATION)])],
            ..PARTS
        },
        ProgramParts {
            producers: &[Revised::PRODUCER.reads(&[Read::Incoming(&Replaces::RELATION)])],
            ..PARTS
        },
        ProgramParts {
            producers: &[Revised::PRODUCER.reads(&[Read::Predecessor(&Replaces::RELATION)])],
            ..PARTS
        },
        ProgramParts {
            producers: &[Revised::PRODUCER.reads(&[Read::Disputes(&Replaces::RELATION)])],
            ..PARTS
        },
        ProgramParts {
            producers: &[Revised::PRODUCER.reads(&[DIRECT])],
            ..PARTS
        },
        ProgramParts {
            producers: &[Revised::PRODUCER.reads(&[BACK])],
            ..PARTS
        },
    ];
    for inputs in CASES {
        let program = ProgramDecl::assemble("billing", 1, &inputs).unwrap();
        assert_eq!(
            program.produced_policy(Revised::PRODUCER.name()),
            Some(FieldPolicy::Capability(Controls::Audit.id()))
        );
    }
}
