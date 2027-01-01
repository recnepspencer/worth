//! Persistent entity names and typed split discriminators.

use worth_query_decl::lowering::{
    EntityDecl, WorthEntity, WorthNameRole, WorthNamingScheme, WorthRelation,
};
use worth_query_decl::{
    advanced_naming::WorthNameDiscriminator, advanced_naming::WorthNameRole,
    advanced_naming::WorthNamingScheme, lowering::NamingSchemeDecl, lowering::ProgramParts,
    lowering::RelationDecl, lowering::SplitRule, lowering::TypeFingerprint, worth_program,
    BoundedString, BranchAuthorization, Error, ProgramDecl, RebacPolicy, WorthBinaryValue,
    WorthEntity,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(name = "solid.roles")]
#[repr(u16)]
pub enum Role {
    Side = 1,
    Cap = 2,
    Seam = 3,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthNameDiscriminator)]
#[worth(name = "solid.ordinal", role = Role)]
pub struct Ordinal {
    pub index: u32,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthNameDiscriminator)]
#[worth(name = "solid.side_of", role = Role)]
pub struct SideOf {
    pub outward: bool,
}

#[derive(WorthEntity)]
#[worth(name = "solid.face")]
pub struct Face {
    pub label: BoundedString<32>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "solid.adjacent", from = Face, to = Face, symmetric, no_self_edge)]
pub struct Adjacent {
    pub seam: u32,
}

#[derive(WorthNamingScheme)]
#[worth(name="solid.faces",entity=Face,role=Role,split(Side=Ordinal, Cap=SideOf))]
pub struct FaceNames;

worth_program! {
    pub struct Solid;
    name: "solid.model",


    declare: [Face, FaceNames, Adjacent],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn naming_schemes_declare_entity_roles_and_splits() {
    let faces = FaceNames::SCHEME;
    assert_eq!(faces.entity(), "solid.face");
    assert_eq!(faces.role_namespace(), "solid.roles");
    assert_eq!(
        faces.split_rules(),
        [
            SplitRule::new(1, Ordinal::FINGERPRINT),
            SplitRule::new(2, SideOf::FINGERPRINT),
        ]
    );
    assert_eq!(faces.split_rule(3), None);
    ProgramDecl::of::<Solid>().unwrap();
}

fn refusal(parts: &ProgramParts) -> String {
    ProgramDecl::assemble("solid.refused", 1, parts)
        .expect_err("assembly refuses")
        .to_string()
}

const ENTITIES: &[EntityDecl] = &[Face::ENTITY];
const RELATIONS: &[RelationDecl] = &[Adjacent::RELATION];

fn with(scheme: NamingSchemeDecl) -> ProgramParts {
    let naming: &'static [NamingSchemeDecl] = Box::leak(Box::new([scheme]));
    ProgramParts::new()
        .entities(ENTITIES)
        .relations(RELATIONS)
        .naming(naming)
}

#[test]
fn naming_schemes_refuse_ambiguous_splits_at_install() {
    let base = NamingSchemeDecl::new::<Role>("solid.hand", 1, "solid.face");
    const TWO: &[SplitRule] = &[
        SplitRule::new(1, Ordinal::FINGERPRINT),
        SplitRule::new(1, SideOf::FINGERPRINT),
    ];
    let duplicate = base.splits(TWO);
    assert!(refusal(&with(duplicate)).contains("role tag 1 has two split discriminators"));
    const UNKNOWN: &[SplitRule] = &[SplitRule::new(9, Ordinal::FINGERPRINT)];
    let unknown = base.splits(UNKNOWN);
    assert!(refusal(&with(unknown)).contains("role tag 9, which `solid.roles` does not declare"));
    let missing = NamingSchemeDecl::new::<Role>("solid.hand", 1, "solid.missing");
    assert!(refusal(&with(missing)).contains("refers to `solid.missing`"));
    let clash = NamingSchemeDecl::new::<Role>("solid.face", 1, "solid.face");
    assert!(refusal(&with(clash)).contains("declared twice in one program"));
}

/// A role set with no role, as a hand-written impl could declare it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NoRoles;

impl WorthNameRole for NoRoles {
    const NAMESPACE: &'static str = "solid.no_roles";
    const ROLES: &'static [(u16, &'static str)] = &[];

    fn tag(self) -> u16 {
        0
    }

    fn from_tag(_: u16) -> Option<Self> {
        None
    }
}

#[test]
fn naming_schemes_refuse_empty_role_sets_and_unnamed_discriminators() {
    let empty = NamingSchemeDecl::new::<NoRoles>("solid.hand", 1, "solid.face");
    assert!(refusal(&with(empty)).contains("`solid.no_roles` declares no role"));
    const UNNAMED: &[SplitRule] = &[SplitRule::new(
        1,
        TypeFingerprint::__derived_new("Solid Ordinal", 1),
    )];
    let base = NamingSchemeDecl::new::<Role>("solid.hand", 1, "solid.face");
    let unnamed = ProgramDecl::assemble("solid.refused", 1, &with(base.splits(UNNAMED)));
    assert_eq!(
        unnamed.unwrap_err(),
        Error::InvalidName {
            name: "Solid Ordinal".into()
        }
    );
}
