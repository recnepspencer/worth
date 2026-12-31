//! A code-intelligence program declares its domain abilities with one
//! derive; each is identified by its namespace and name alone, queries name
//! the ability they require (or `public`), and assembly refuses
//! unauthorized queries, undeclared abilities, reused namespaces and more
//! abilities than a program holds.

use worth_query_decl::{
    lowering::AbilitySetDecl, lowering::ProgramParts, lowering::QueryAuthority,
    lowering::QueryDecl, worth_program, Ability, AbilityId, BoundedString, BranchAuthorization,
    EntityDecl, Error, FieldPolicy, ProgramDecl, RebacPolicy, WorthAbilities, WorthEntity,
    WorthProgram, WorthQuery, WorthRow,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
#[worth(name = "sace.abilities")]
pub enum SaceAbility {
    ReadSymbol,
    CommitToTargetBranch,
    ManageBranches,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
#[worth(name = "cad.abilities")]
pub enum CadAbility {
    EditSketch,
    ApproveRelease,
}

#[derive(WorthEntity)]
#[worth(name = "sace.symbol")]
pub struct Symbol {
    pub name: BoundedString<128>,
}

#[derive(WorthEntity)]
#[worth(name = "sace.release_note")]
pub struct ReleaseNote {
    pub title: BoundedString<128>,
    #[worth(sensitive)]
    pub author: BoundedString<128>,
    #[worth(capability = CadAbility::ApproveRelease)]
    pub embargo: u64,
}

#[derive(WorthQuery)]
#[worth(name = "sace.symbols_named", from = Symbol, ability = SaceAbility::ReadSymbol)]
pub struct SymbolsNamed {
    pub name: BoundedString<128>,
}

#[derive(WorthQuery)]
#[worth(name = "sace.all_symbols", from = Symbol, public)]
pub struct AllSymbols;

#[derive(WorthQuery)]
#[worth(name = "sace.audit_symbols", from = Symbol, ability = Ability::ReadSensitive)]
pub struct AuditSymbols;

worth_program! {
    pub struct Sace;
    name: "sace.index",
    entities: [Symbol, ReleaseNote],
    queries: [SymbolsNamed, AllSymbols, AuditSymbols],
    abilities: [SaceAbility, CadAbility],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn the_name_field_and_its_persisted_row_name_are_distinct() {
    assert_eq!(Symbol::ROW_NAME, "sace.symbol");
    assert_eq!(Symbol::NAME.name(), "name");
    assert_eq!(Symbol::NAME.id().row(), Symbol::ROW_NAME);
}

/// The same namespace in a later build: variants reordered and one added.
mod reordered {
    use worth_query_decl::WorthAbilities;

    #[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
    #[worth(name = "sace.abilities")]
    pub enum SaceAbility {
        ArchiveSymbols,
        ManageBranches,
        ReadSymbol,
        CommitToTargetBranch,
    }
}

#[test]
fn each_domain_ability_is_identified_by_its_namespace_and_name_alone() {
    const MANAGE: Ability = SaceAbility::ManageBranches.ability();
    assert_eq!(
        MANAGE,
        Ability::Custom(AbilityId::named("sace.abilities", "manage_branches"))
    );
    assert_eq!(
        SaceAbility::ReadSymbol.id(),
        SaceAbility::ABILITIES.id("read_symbol")
    );
    assert_eq!(
        SaceAbility::from_id(SaceAbility::CommitToTargetBranch.id()),
        Some(SaceAbility::CommitToTargetBranch)
    );
    assert_eq!(SaceAbility::from_id(CadAbility::EditSketch.id()), None);
    assert_eq!(
        CadAbility::from_ability(Ability::from(CadAbility::EditSketch)),
        Some(CadAbility::EditSketch)
    );
    assert_eq!(CadAbility::from_ability(Ability::Approve), None);
    assert_eq!(SaceAbility::ALL.len(), 3);
    let pairs: Vec<_> = SaceAbility::ABILITIES.abilities().collect();
    assert_eq!(
        pairs,
        [
            (SaceAbility::ReadSymbol.id(), "read_symbol"),
            (
                SaceAbility::CommitToTargetBranch.id(),
                "commit_to_target_branch"
            ),
            (SaceAbility::ManageBranches.id(), "manage_branches"),
        ]
    );
    let rights = SaceAbility::rights(&[SaceAbility::ReadSymbol, SaceAbility::ManageBranches]);
    assert!(rights.contains(SaceAbility::ManageBranches.ability()));
    assert!(!rights.contains(SaceAbility::CommitToTargetBranch.ability()));
    assert!(!rights.contains(Ability::Read));
}

#[test]
fn reordering_and_adding_variants_keeps_every_identity() {
    use reordered::SaceAbility as Later;
    assert_eq!(Later::ReadSymbol.id(), SaceAbility::ReadSymbol.id());
    assert_eq!(
        Later::CommitToTargetBranch.id(),
        SaceAbility::CommitToTargetBranch.id()
    );
    assert_eq!(Later::ManageBranches.id(), SaceAbility::ManageBranches.id());
    assert!(SaceAbility::ALL
        .iter()
        .all(|earlier| earlier.id() != Later::ArchiveSymbols.id()));
    assert_ne!(
        AbilityId::named("sace.abilities", "edit_sketch"),
        CadAbility::EditSketch.id(),
        "one name in two namespaces is two abilities"
    );
}

#[test]
fn domain_abilities_and_query_authority_assemble_into_the_program() {
    let program = ProgramDecl::of::<Sace>().expect("the program assembles");
    let declared = program.domain_rights();
    for ability in SaceAbility::ALL.iter().map(|a| a.ability()) {
        assert!(declared.contains(ability));
    }
    assert!(declared.contains(CadAbility::ApproveRelease.ability()));
    assert!(!declared.contains(reordered::SaceAbility::ArchiveSymbols.ability()));
    assert_eq!(declared.domain().len(), 5);
    assert_eq!(program.parts().abilities.len(), 2);
    assert_eq!(
        SymbolsNamed::QUERY.authority(),
        Some(QueryAuthority::Requires(SaceAbility::ReadSymbol.ability()))
    );
    assert_eq!(AllSymbols::QUERY.authority(), Some(QueryAuthority::Public));
    assert_eq!(
        AuditSymbols::QUERY.authority(),
        Some(QueryAuthority::Requires(Ability::ReadSensitive))
    );
}

#[test]
fn the_governed_policy_declares_every_domain_ability_of_the_program() {
    let program = ProgramDecl::of::<Sace>().expect("the program assembles");
    let governed = program.governed(&Sace::authorization());
    assert_eq!(governed.policy().abilities(), program.domain_rights());
}

#[test]
fn a_capability_field_is_gated_by_its_domain_ability_not_by_sensitivity() {
    let policies: Vec<_> = ReleaseNote::FIELDS
        .iter()
        .map(|field| (field.name(), field.shape().policy()))
        .collect();
    assert_eq!(
        policies,
        [
            ("title", FieldPolicy::Open),
            ("author", FieldPolicy::Sensitive),
            (
                "embargo",
                FieldPolicy::Capability(CadAbility::ApproveRelease.id())
            ),
        ]
    );
}

fn refusal(parts: &ProgramParts) -> String {
    ProgramDecl::assemble("sace.refused", 1, parts)
        .expect_err("assembly refuses")
        .to_string()
}

const SYMBOLS: &[EntityDecl] = &[Symbol::ENTITY];

#[test]
fn a_capability_field_gated_by_an_undeclared_ability_is_refused_at_install() {
    const UNDECLARED: ProgramParts = ProgramParts {
        entities: &[ReleaseNote::ENTITY],
        abilities: &[SaceAbility::ABILITIES],
        ..ProgramParts::EMPTY
    };
    assert_eq!(
        ProgramDecl::assemble("sace.refused", 1, &UNDECLARED).unwrap_err(),
        Error::Undeclared {
            by: "sace.release_note".into(),
            missing: CadAbility::ApproveRelease.ability().to_string(),
            list: "abilities",
        }
    );
}

#[test]
fn query_authority_is_refused_at_install_when_undeclared_or_unknown() {
    const SILENT: ProgramParts = ProgramParts {
        entities: SYMBOLS,
        queries: &[QueryDecl::new("sace.silent", "sace.symbol")],
        ..ProgramParts::EMPTY
    };
    let silent = refusal(&SILENT);
    assert!(silent.contains("`sace.silent`") && silent.contains("declares who may run it"));
    const UNDECLARED: ProgramParts = ProgramParts {
        entities: SYMBOLS,
        queries: &[SymbolsNamed::QUERY],
        ..ProgramParts::EMPTY
    };
    let undeclared = ProgramDecl::assemble("sace.refused", 1, &UNDECLARED).unwrap_err();
    assert_eq!(
        undeclared,
        Error::Undeclared {
            by: "sace.symbols_named".into(),
            missing: SaceAbility::ReadSymbol.ability().to_string(),
            list: "abilities",
        }
    );
    const BUILTIN: ProgramParts = ProgramParts {
        entities: SYMBOLS,
        queries: &[QueryDecl::new("sace.builtin", "sace.symbol").requires(Ability::Read)],
        ..ProgramParts::EMPTY
    };
    assert!(ProgramDecl::assemble("sace.accepted", 1, &BUILTIN).is_ok());
}

/// A set of `count` abilities named `a0`, `a1`, ... in `namespace`.
fn numbered(namespace: &'static str, count: usize) -> AbilitySetDecl {
    let names: Vec<&'static str> = (0..count)
        .map(|n| &*Box::leak(format!("a{n}").into_boxed_str()))
        .collect();
    AbilitySetDecl::new(namespace, Box::leak(names.into_boxed_slice()))
}

fn sets(sets: Vec<AbilitySetDecl>) -> ProgramParts {
    ProgramParts {
        abilities: Box::leak(sets.into_boxed_slice()),
        ..ProgramParts::EMPTY
    }
}

#[test]
fn domain_ability_sets_refuse_a_reused_namespace() {
    const TWICE: ProgramParts = ProgramParts {
        abilities: &[CadAbility::ABILITIES, CadAbility::ABILITIES],
        ..ProgramParts::EMPTY
    };
    assert!(refusal(&TWICE).contains("`cad.abilities` is declared twice"));
    const OTHER: AbilitySetDecl = AbilitySetDecl::new("sace.abilities", &["archive_symbols"]);
    let reused = sets(vec![SaceAbility::ABILITIES, OTHER]);
    assert_eq!(
        ProgramDecl::assemble("sace.refused", 1, &reused).unwrap_err(),
        Error::DuplicateName {
            name: "sace.abilities".into()
        }
    );
    let disjoint = sets(vec![
        SaceAbility::ABILITIES,
        CadAbility::ABILITIES,
        numbered("x.wide", 3),
    ]);
    assert!(ProgramDecl::assemble("sace.accepted", 1, &disjoint).is_ok());
}

#[test]
fn a_program_holds_256_domain_abilities_across_its_sets_and_no_more() {
    let full = sets(vec![numbered("x.billing", 200), numbered("x.review", 56)]);
    let program = ProgramDecl::assemble("x.full", 1, &full).expect("256 abilities assemble");
    assert_eq!(program.domain_rights().domain().len(), 256);
    let over = sets(vec![numbered("x.billing", 200), numbered("x.review", 57)]);
    let refused = refusal(&over);
    assert!(
        refused.contains("257 domain abilities declared"),
        "{refused}"
    );
}

#[test]
fn a_domain_ability_set_refuses_a_repeated_or_invalid_name() {
    let repeated = std::panic::catch_unwind(|| AbilitySetDecl::new("x.twice", &["a", "b", "a"]));
    assert!(repeated.is_err(), "one name twice shares every grant");
    let invalid = sets(vec![AbilitySetDecl::new("x.bad", &["Not A Name"])]);
    assert!(ProgramDecl::assemble("x.bad", 1, &invalid).is_err());
}
