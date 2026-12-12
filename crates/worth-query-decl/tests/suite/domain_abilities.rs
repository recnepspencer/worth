//! A code-intelligence program declares its domain abilities with one
//! derive; queries name the ability they require (or `public`), and
//! assembly refuses unauthorized queries, undeclared abilities and slot
//! collisions.

use worth_query_decl::{
    custom_slot, worth_program, Ability, AbilityId, AbilitySetDecl, BoundedString,
    BranchAuthorization, EntityDecl, Error, FieldPolicy, ProgramDecl, ProgramParts, QueryAuthority,
    QueryDecl, RebacPolicy, WorthAbilities, WorthEntity, WorthProgram, WorthQuery, WorthRow,
    WorthSchema,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
#[worth(abilities = "sace.abilities")]
#[repr(u8)]
pub enum SaceAbility {
    ReadSymbol = 0,
    CommitToTargetBranch = 1,
    ManageBranches = 7,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
#[worth(abilities = "cad.abilities")]
#[repr(u8)]
pub enum CadAbility {
    EditSketch = 8,
    ApproveRelease = 63,
}

#[derive(WorthSchema)]
#[worth(entity = "sace.symbol")]
pub struct Symbol {
    pub name: BoundedString<128>,
}

#[derive(WorthSchema)]
#[worth(entity = "sace.release_note")]
pub struct ReleaseNote {
    pub title: BoundedString<128>,
    #[worth(sensitive)]
    pub author: BoundedString<128>,
    #[worth(capability = CadAbility::ApproveRelease)]
    pub embargo: u64,
}

#[derive(WorthQuery)]
#[worth(query = "sace.symbols_named", from = Symbol, ability = SaceAbility::ReadSymbol)]
pub struct SymbolsNamed {
    pub name: BoundedString<128>,
}

#[derive(WorthQuery)]
#[worth(query = "sace.all_symbols", from = Symbol, public)]
pub struct AllSymbols;

#[derive(WorthQuery)]
#[worth(query = "sace.audit_symbols", from = Symbol, ability = Ability::ReadSensitive)]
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

fn slot(raw: u32) -> AbilityId {
    AbilityId::new(raw).expect("slot below 64")
}

#[test]
fn domain_abilities_map_each_variant_to_its_explicit_custom_slot() {
    const PUBLISH: Ability = SaceAbility::ManageBranches.ability();
    assert_eq!(PUBLISH, Ability::Custom(slot(7)));
    assert_eq!(SaceAbility::ReadSymbol.slot(), slot(0));
    assert_eq!(
        Ability::from(CadAbility::ApproveRelease),
        Ability::Custom(slot(63))
    );
    assert_eq!(
        SaceAbility::from_slot(slot(1)),
        Some(SaceAbility::CommitToTargetBranch)
    );
    assert_eq!(SaceAbility::from_slot(slot(2)), None);
    assert_eq!(
        CadAbility::from_ability(Ability::Custom(slot(8))),
        Some(CadAbility::EditSketch)
    );
    assert_eq!(CadAbility::from_ability(Ability::Approve), None);
    assert_eq!(SaceAbility::ALL.len(), 3);
    assert_eq!(
        SaceAbility::ABILITIES.abilities(),
        &[
            (slot(0), "read_symbol"),
            (slot(1), "commit_to_target_branch"),
            (slot(7), "manage_branches"),
        ]
    );
    let rights = SaceAbility::rights(&[SaceAbility::ReadSymbol, SaceAbility::ManageBranches]);
    assert!(rights.contains(SaceAbility::ManageBranches.ability()));
    assert!(!rights.contains(SaceAbility::CommitToTargetBranch.ability()));
    assert!(!rights.contains(Ability::Read));
}

#[test]
fn domain_abilities_and_query_authority_assemble_into_the_program() {
    let program = Sace::declaration().expect("the program assembles");
    let declared = program.domain_rights();
    for ability in SaceAbility::ALL.iter().map(|a| a.ability()) {
        assert!(declared.contains(ability));
    }
    assert!(declared.contains(CadAbility::ApproveRelease.ability()));
    assert!(!declared.contains(Ability::Custom(slot(2))));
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
fn a_capability_field_is_gated_by_its_domain_ability_slot_not_by_sensitivity() {
    let policies: Vec<_> = ReleaseNote::FIELDS
        .iter()
        .map(|field| (field.name(), field.shape().policy()))
        .collect();
    assert_eq!(
        policies,
        [
            ("title", FieldPolicy::Open),
            ("author", FieldPolicy::Sensitive),
            ("embargo", FieldPolicy::Capability(slot(63))),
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
    const UNDECLARED: ProgramParts = ProgramParts::new()
        .entities(&[ReleaseNote::ENTITY])
        .abilities(&[SaceAbility::ABILITIES]);
    assert_eq!(
        ProgramDecl::assemble("sace.refused", 1, &UNDECLARED).unwrap_err(),
        Error::Undeclared {
            by: "sace.release_note".into(),
            missing: "custom-63".into(),
            list: "abilities",
        }
    );
}

#[test]
fn query_authority_is_refused_at_install_when_undeclared_or_unknown() {
    const SILENT: ProgramParts = ProgramParts::new()
        .entities(SYMBOLS)
        .queries(&[QueryDecl::new("sace.silent", "sace.symbol")]);
    let silent = refusal(&SILENT);
    assert!(silent.contains("`sace.silent`") && silent.contains("declares who may run it"));
    const UNDECLARED: ProgramParts = ProgramParts::new()
        .entities(SYMBOLS)
        .queries(&[SymbolsNamed::QUERY]);
    let undeclared = ProgramDecl::assemble("sace.refused", 1, &UNDECLARED).unwrap_err();
    assert_eq!(
        undeclared,
        Error::Undeclared {
            by: "sace.symbols_named".into(),
            missing: "custom-0".into(),
            list: "abilities",
        }
    );
    const BUILTIN: ProgramParts = ProgramParts::new()
        .entities(SYMBOLS)
        .queries(&[QueryDecl::new("sace.builtin", "sace.symbol").requires(Ability::Read)]);
    assert!(ProgramDecl::assemble("sace.accepted", 1, &BUILTIN).is_ok());
}

#[test]
fn domain_ability_sets_refuse_shared_slots_and_repeated_names() {
    const OTHER: AbilitySetDecl =
        AbilitySetDecl::new("other.abilities", &[(custom_slot::<0>(), "publish")]);
    const SHARED: ProgramParts = ProgramParts::new().abilities(&[SaceAbility::ABILITIES, OTHER]);
    let shared = refusal(&SHARED);
    assert!(
        shared.contains("slot 0 is also claimed by `sace.abilities`"),
        "{shared}"
    );
    const TWICE: ProgramParts =
        ProgramParts::new().abilities(&[CadAbility::ABILITIES, CadAbility::ABILITIES]);
    assert!(refusal(&TWICE).contains("`cad.abilities` is declared twice"));
}
