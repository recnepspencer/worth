//! Persistent naming schemes over a solid model: faces (entities), their
//! adjacency edges (a relation) and shells (groups the adjacency connects),
//! with typed split discriminators, group continuity and lineage postures.

use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, ContinuityRule, EntityDecl, Error,
    LineagePosture, NamedKind, NamingSchemeDecl, ProgramDecl, ProgramParts, RebacPolicy,
    RelationDecl, SplitRule, TypeFingerprint, WorthBinaryValue, WorthEntity,
    WorthNameDiscriminator, WorthNameRole, WorthNamingScheme, WorthProgram, WorthRelation,
    WorthSchema,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(namespace = "solid.roles")]
#[repr(u16)]
pub enum Role {
    Side = 1,
    Cap = 2,
    Seam = 3,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthNameDiscriminator)]
#[worth(namespace = "solid.ordinal", role = Role)]
pub struct Ordinal {
    pub index: u32,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthNameDiscriminator)]
#[worth(namespace = "solid.side_of", role = Role)]
pub struct SideOf {
    pub outward: bool,
}

#[derive(WorthSchema)]
#[worth(entity = "solid.face")]
pub struct Face {
    pub label: BoundedString<32>,
}

#[derive(WorthSchema)]
#[worth(relation = "solid.adjacent", from = Face, to = Face, symmetric, no_self_edge)]
pub struct Adjacent {
    pub seam: u32,
}

#[derive(WorthNamingScheme)]
#[worth(scheme = "solid.faces", entity = Face, role = Role, split(Side = Ordinal, Cap = SideOf),
        on_split = keep_parent)]
pub struct FaceNames;

#[derive(WorthNamingScheme)]
#[worth(scheme = "solid.seams", relation = Adjacent, role = Role, split(Seam = Ordinal))]
pub struct SeamNames;

#[derive(WorthNamingScheme)]
#[worth(scheme = "solid.shells", version = 2, group = Adjacent, role = Role,
        continuity(anchor, producer_role), on_merge = keep_parent)]
pub struct ShellNames;

worth_program! {
    pub struct Solid;
    name: "solid.model", entities: [Face], relations: [Adjacent],
    naming: [FaceNames, SeamNames, ShellNames],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn naming_schemes_declare_kind_roles_splits_and_postures() {
    let faces = FaceNames::SCHEME;
    assert_eq!(faces.kind(), NamedKind::Entity("solid.face"));
    assert_eq!(faces.role_namespace(), "solid.roles");
    assert_eq!(
        faces.split_rules(),
        [
            SplitRule::new(1, Ordinal::FINGERPRINT),
            SplitRule::new(2, SideOf::FINGERPRINT),
        ]
    );
    assert_eq!(faces.split_rule(3), None);
    assert_eq!(
        (faces.split_posture(), faces.merge_posture()),
        (LineagePosture::KeepParent, LineagePosture::MintNew)
    );
    let seams = SeamNames::SCHEME;
    assert_eq!(seams.kind(), NamedKind::Relation("solid.adjacent"));
    assert_eq!(
        seams.split_rule(3).map(|rule| rule.discriminator()),
        Some(Ordinal::FINGERPRINT)
    );
    let shells = ShellNames::SCHEME;
    assert_eq!(
        shells.kind(),
        NamedKind::Group {
            relation: "solid.adjacent"
        }
    );
    assert_eq!(
        shells.continuity_rules(),
        [ContinuityRule::Anchor, ContinuityRule::ProducerRole]
    );
    assert_eq!(shells.merge_posture(), LineagePosture::KeepParent);
    // The spine names one entity's rows, with no split discriminator and
    // the default postures; assembly refuses the rest rather than weaken it.
    let refused = Solid::declaration().expect_err("split discriminators are not lowered yet");
    assert_eq!(
        refused.to_string(),
        "`solid.faces`: split discriminators are not lowered yet; drop `split(..)`"
    );
}

fn hex(bytes: [u8; 32]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Scheme identities are the first part of every name, so this vector pins
/// their construction: changing it renames every stored name.
#[test]
fn naming_scheme_ids_are_deterministic_and_versioned() {
    let id = FaceNames::SCHEME.scheme_id();
    assert_eq!(id, FaceNames::SCHEME.scheme_id());
    // sha256("worth.naming_scheme.v1" || len_u64_le || "solid.faces" || 1_u16_le)
    assert_eq!(
        hex(id),
        "9ac0e5f99263f06ff4f16c25d4c8008919c3b96054ef5a1e1fa4b5e82eedf56c"
    );
    let renamed = NamingSchemeDecl::new::<Role>("solid.faces", 2, NamedKind::Entity("solid.face"));
    assert_ne!(renamed.scheme_id(), id);
    assert_ne!(SeamNames::SCHEME.scheme_id(), id);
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
fn naming_schemes_refuse_ambiguous_splits_and_missing_continuity_at_install() {
    let base = NamingSchemeDecl::new::<Role>("solid.hand", 1, NamedKind::Entity("solid.face"));
    const TWO: &[SplitRule] = &[
        SplitRule::new(1, Ordinal::FINGERPRINT),
        SplitRule::new(1, SideOf::FINGERPRINT),
    ];
    let duplicate = base.splits(TWO);
    assert!(refusal(&with(duplicate)).contains("role tag 1 has two split discriminators"));
    const UNKNOWN: &[SplitRule] = &[SplitRule::new(9, Ordinal::FINGERPRINT)];
    let unknown = base.splits(UNKNOWN);
    assert!(refusal(&with(unknown)).contains("role tag 9, which `solid.roles` does not declare"));
    let entity_continuity = base.continuity(&[ContinuityRule::Boundary]);
    assert!(refusal(&with(entity_continuity)).contains("remove `continuity`"));
    let group = NamingSchemeDecl::new::<Role>(
        "solid.hand",
        1,
        NamedKind::Group {
            relation: "solid.adjacent",
        },
    );
    assert!(refusal(&with(group)).contains("a group has no row of its own"));
    let repeated = group.continuity(&[ContinuityRule::Anchor, ContinuityRule::Anchor]);
    assert!(refusal(&with(repeated)).contains("listed twice"));
    let missing =
        NamingSchemeDecl::new::<Role>("solid.hand", 1, NamedKind::Relation("solid.missing"));
    assert!(refusal(&with(missing)).contains("refers to `solid.missing`"));
    let clash = NamingSchemeDecl::new::<Role>("solid.face", 1, NamedKind::Entity("solid.face"));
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
    let empty = NamingSchemeDecl::new::<NoRoles>("solid.hand", 1, NamedKind::Entity("solid.face"));
    assert!(refusal(&with(empty)).contains("`solid.no_roles` declares no role"));
    const UNNAMED: &[SplitRule] = &[SplitRule::new(1, TypeFingerprint::new("Solid Ordinal", 1))];
    let base = NamingSchemeDecl::new::<Role>("solid.hand", 1, NamedKind::Entity("solid.face"));
    let unnamed = ProgramDecl::assemble("solid.refused", 1, &with(base.splits(UNNAMED)));
    assert_eq!(
        unnamed.unwrap_err(),
        Error::InvalidName {
            name: "Solid Ordinal".into()
        }
    );
}
