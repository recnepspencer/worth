//! The release branch requires every datum to resolve. Work branches
//! deliberately allow broken picks.
use super::{config, principal, OWNER};
use worth_query_decl::lowering::{
    Action, BranchGateDecl, BranchPolicyDecl, Contains, Declares, Latest, Producer, WorthAction,
    WorthBranchPolicy,
};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, NameStanding, NamedRef, RebacPolicy, ScopeKey,
    WorthBinaryValue, WorthBranch, WorthEntity, WorthNameDiscriminator, WorthNameRole,
    WorthNamingScheme, WorthProgram,
};
use worth_query_host::{
    BranchId, Draft, EntityName, Error, Home, InstalledAction, Session, SnapshotRead,
};
use worth_query_open::{HomeBuilder, RamDisk, RamMedia};
use worth_query_ops::OpsDraftAdvancedExt;
use worth_query_ops::OpsReadExt;
use worth_query_ops::Picked;

#[derive(WorthEntity)]
#[worth(name = "pick.model")]
pub struct Model {
    pub revision: u64,
}

#[derive(WorthEntity)]
#[worth(name = "pick.face", disclosed_with = Model)]
pub struct Face {
    pub model: EntityRef<Model>,
    #[worth(public_projection)]
    pub area: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(name = "pick.roles")]
#[repr(u16)]
pub enum Role {
    Side = 1,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthNameDiscriminator)]
#[worth(name = "pick.side", role = Role)]
pub struct Side {
    pub index: u64,
}

#[derive(WorthNamingScheme)]
#[worth(name = "pick.faces", entity = Face, role = Role, split(Side = Side))]
pub struct Faces;

#[derive(WorthNamingScheme)]
#[worth(name = "pick.edges", entity = Face, role = Role, split(Side = Side))]
pub struct Edges;

#[derive(WorthEntity)]
#[worth(name = "pick.datum", disclosed_with = Model)]
pub struct Datum {
    pub model: EntityRef<Model>,
    #[worth(on_broken = ask, standing = state)]
    pub target: NamedRef<Faces>,
    pub state: NameStanding,
}

#[derive(WorthEntity)]
#[worth(name = "pick.anchor", disclosed_with = Model)]
pub struct Anchor {
    pub model: EntityRef<Model>,
    #[worth(on_broken = clear, standing = state)]
    pub target: Option<NamedRef<Faces>>,
    pub state: Option<NameStanding>,
}

#[derive(WorthEntity)]
#[worth(name = "pick.usage", disclosed_with = Model, via = assembly)]
pub struct Usage {
    pub assembly: EntityRef<Model>,
    #[worth(link = Uses)]
    pub part: EntityRef<Model>,
    #[worth(within = part, on_broken = ask, standing = state)]
    pub target: NamedRef<Faces>,
    pub state: NameStanding,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "pick.uses", from = Usage, to = Model, max_out = 1, on_delete = block, target_ability = Read)]
pub struct Uses;

#[derive(worth_query_decl::WorthQuery)]
#[worth(name = "pick.usages", from = Usage, public, select(state))]
pub struct Usages;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "pick.studies_part", from = Study, to = Model, max_out = 1, on_delete = block, target_ability = Read)]
pub struct StudiesPart;

#[derive(WorthEntity)]
#[worth(name = "pick.study", disclosed_with = Model, via = model)]
pub struct Study {
    pub model: EntityRef<Model>,
    #[worth(link = StudiesPart)]
    pub part: EntityRef<Model>,
    #[worth(within = part, on_broken = block(StudyReferences), standing = state)]
    pub target: NamedRef<Faces>,
    pub state: NameStanding,
}

#[derive(worth_query_decl::WorthReferenceGate)]
#[worth(name = "pick.study_references")]
pub struct StudyReferences;

pub struct StudyRelease;
impl ::worth_query_decl::__macro::WorthDeclaration for StudyRelease {
    type Kind = ::worth_query_decl::lowering::Policy;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Policy(
            <Self as ::worth_query_decl::lowering::WorthBranchPolicy>::POLICY,
        );
}
impl WorthBranchPolicy for StudyRelease {
    const POLICY: BranchPolicyDecl = BranchPolicyDecl::new(
        "pick.studies",
        &[BranchGateDecl::reference::<StudyReferences>()],
        &[],
    );
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "pick.inspect", question = EntityRef<Usage>, output = u64, reads(Usage::{ASSEMBLY, PART, TARGET, STATE}, Face::MODEL, Model::REVISION), names(Faces), memo = none)]
pub struct Inspect;

pub type Edit = EditPicks;
#[worth_query_host::action(ephemeral, name = "pick.seed_drawing", writes(Model, Face, Datum))]
pub fn seed_drawing(
    d: &mut Draft<'_, Picks, SeedDrawing>,
) -> Result<
    (
        EntityRef<Model>,
        EntityRef<Face>,
        EntityRef<Face>,
        EntityRef<Face>,
        EntityName,
        EntityRef<Datum>,
    ),
    Error,
> {
    let model = d.insert(Model { revision: 0 })?;
    let root = d.insert(Face { model, area: 10 })?;
    let left = d.insert(Face { model, area: 6 })?;
    let right = d.insert(Face { model, area: 4 })?;
    let parent = d.name_entity(root, "pick.faces", b"root")?.0;
    let target = d.named::<Faces>(root)?;
    let datum = d.insert(NewDatum { model, target }.build()?)?;
    Ok((model, root, left, right, parent, datum))
}

#[worth_query_host::action(ephemeral, name = "pick.split_drawing", writes(Face))]
pub fn split_drawing(
    d: &mut Draft<'_, Picks, SplitDrawing>,
    parent_bytes: [u8; 32],
    left: EntityRef<Face>,
    right: EntityRef<Face>,
) -> Result<Vec<EntityName>, Error> {
    let parent = d.verify_name(parent_bytes)?;
    d.split_entity::<Faces, _>(
        parent,
        Role::Side,
        &[(Side { index: 1 }, left), (Side { index: 2 }, right)],
    )
}

#[worth_query_host::action(name = "pick.revise_resolved", writes(Model::REVISION))]
pub fn revise_resolved(
    d: &mut Draft<'_, Picks, ReviseResolved>,
    owner: EntityRef<Model>,
    model: EntityRef<Model>,
    revision: u64,
) -> Result<(), Error> {
    d.require_unbroken::<Resolve, _>(owner)?;
    d.set(model, Model::REVISION, revision)
}

#[worth_query_host::action(name = "pick.set_model_revision", writes(Model::REVISION))]
pub fn set_model_revision(
    d: &mut Draft<'_, Picks, SetModelRevision>,
    model: EntityRef<Model>,
    revision: u64,
) -> Result<(), Error> {
    d.set(model, Model::REVISION, revision)
}

#[worth_query_host::action(name = "pick.retarget_datum_face", reads(Face), writes(Datum::TARGET))]
pub fn retarget_datum_face(
    d: &mut Draft<'_, Picks, RetargetDatumFace>,
    datum: EntityRef<Datum>,
    face: EntityRef<Face>,
) -> Result<(), Error> {
    let target = d.named::<Faces>(face)?;
    d.set(datum, Datum::TARGET, target)
}

#[worth_query_host::action(name = "pick.delete_face", writes(Face))]
pub fn delete_face(
    d: &mut Draft<'_, Picks, DeleteFace>,
    face: EntityRef<Face>,
) -> Result<(), Error> {
    d.delete(face)
}

#[worth_query_host::action(name = "pick.replace_datum_with_anchor", writes(Datum, Anchor))]
pub fn replace_datum_with_anchor(
    d: &mut Draft<'_, Picks, ReplaceDatumWithAnchor>,
    datum: EntityRef<Datum>,
    model: EntityRef<Model>,
    target: NamedRef<Faces>,
) -> Result<EntityRef<Anchor>, Error> {
    d.delete(datum)?;
    d.insert(
        NewAnchor {
            model,
            target: Some(target),
        }
        .build()?,
    )
}

#[worth_query_host::action(name = "pick.set_usage_target", writes(Usage::TARGET))]
pub fn set_usage_target(
    d: &mut Draft<'_, Picks, SetUsageTarget>,
    usage: EntityRef<Usage>,
    target: NamedRef<Faces>,
    require_unbroken: Option<EntityRef<Model>>,
) -> Result<(), Error> {
    if let Some(owner) = require_unbroken {
        d.require_unbroken::<Resolve, _>(owner)?;
    }
    d.set(usage, Usage::TARGET, target)
}

#[worth_query_host::action(name = "pick.require_unbroken_resolve", writes(Model))]
pub fn require_unbroken_resolve(
    d: &mut Draft<'_, Picks, RequireUnbrokenResolve>,
    owner: EntityRef<Model>,
    via_part: bool,
) -> Result<(), Error> {
    if via_part {
        d.part::<Geometry>().require_unbroken::<Resolve, _>(owner)
    } else {
        d.require_unbroken::<Resolve, _>(owner)
    }
}

#[worth_query_host::action(name = "pick.require_unbroken_studies", writes(Model))]
pub fn require_unbroken_studies(
    d: &mut Draft<'_, Picks, RequireUnbrokenStudies>,
    owner: EntityRef<Model>,
) -> Result<(), Error> {
    d.require_unbroken::<StudyReferences, _>(owner)
}

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "pick.op")]
#[repr(u8)]
pub enum PickOp {
    InsertModel {
        revision: u64,
    } = 1,
    InsertFace {
        model: EntityRef<Model>,
        area: u64,
    } = 2,
    DeleteDatum {
        datum: EntityRef<Datum>,
    } = 3,
    DeleteUsage {
        usage: EntityRef<Usage>,
    } = 4,
    DeleteStudy {
        study: EntityRef<Study>,
    } = 5,
    DeleteFace {
        face: EntityRef<Face>,
    } = 6,
    DeleteModel {
        model: EntityRef<Model>,
    } = 7,
    InsertUsage {
        assembly: EntityRef<Model>,
        part: EntityRef<Model>,
        target: NamedRef<Faces>,
    } = 8,
    InsertStudy {
        model: EntityRef<Model>,
        part: EntityRef<Model>,
        target: NamedRef<Faces>,
    } = 9,
    SetStudyTarget {
        study: EntityRef<Study>,
        target: NamedRef<Faces>,
    } = 10,
    SetAnchorTarget {
        anchor: EntityRef<Anchor>,
        target: Option<NamedRef<Faces>>,
    } = 11,
    InsertNamedFaceAndReturn {
        model: EntityRef<Model>,
        area: u64,
    } = 12,
    SetUsagePart {
        usage: EntityRef<Usage>,
        part: EntityRef<Model>,
    } = 13,
    SetUsageTarget {
        usage: EntityRef<Usage>,
        target: NamedRef<Faces>,
    } = 14,
    SetUsageTargetFromFace {
        usage: EntityRef<Usage>,
        face: EntityRef<Face>,
    } = 15,
    SetModelRevision {
        model: EntityRef<Model>,
        revision: u64,
    } = 16,
    RequireUnbrokenResolve {
        owner: EntityRef<Model>,
        via_part: bool,
    } = 17,
    InsertDatumBatch {
        model: EntityRef<Model>,
        target: NamedRef<Faces>,
        count: u32,
    } = 18,
    SetupTwoAssemblies {
        datum: EntityRef<Datum>,
        model: EntityRef<Model>,
        root: EntityRef<Face>,
    } = 19,
    CreateUsageBatch {
        revision: u64,
        part: EntityRef<Model>,
        root: EntityRef<Face>,
        copies: u32,
    } = 20,
    InsertPartFaceUsage {
        assembly: EntityRef<Model>,
        key: worth_query_decl::BoundedString<32>,
    } = 21,
    SplitWithHiddenAnchor {
        datum: EntityRef<Datum>,
        model: EntityRef<Model>,
        root: EntityRef<Face>,
        parent_bytes: [u8; 32],
        left: EntityRef<Face>,
    } = 22,
    SplitWithSecretFace {
        secret: u64,
        parent_bytes: [u8; 32],
        left: EntityRef<Face>,
    } = 23,
    DeleteAndReplaceNamedRoot {
        root: EntityRef<Face>,
        model: EntityRef<Model>,
    } = 24,
    NameEdgeAndVerifyMismatch {
        face: EntityRef<Face>,
    } = 25,
}

#[derive(Clone, Debug, Default, WorthBinaryValue)]
#[worth(name = "pick.ops")]
pub struct PickOps {
    pub ops: Vec<PickOp>,
}

#[derive(Clone, Debug, Default)]
pub struct PickResult {
    pub models: Vec<EntityRef<Model>>,
    pub faces: Vec<EntityRef<Face>>,
    pub anchors: Vec<EntityRef<Anchor>>,
    pub usages: Vec<EntityRef<Usage>>,
    pub studies: Vec<EntityRef<Study>>,
    pub targets: Vec<NamedRef<Faces>>,
    pub names: Vec<EntityName>,
}

#[worth_query_host::action(
    ephemeral,
    name = "pick.edit",
    writes(Model, Face, Datum, Anchor, Usage, Uses, Study, StudiesPart)
)]
pub fn edit_picks(d: &mut Draft<'_, Picks, Edit>, batch: PickOps) -> Result<PickResult, Error> {
    let mut out = PickResult::default();
    for op in batch.ops {
        match op {
            PickOp::InsertModel { revision } => out.models.push(d.insert(Model { revision })?),
            PickOp::InsertFace { model, area } => out.faces.push(d.insert(Face { model, area })?),
            PickOp::DeleteDatum { datum } => d.delete(datum)?,
            PickOp::DeleteUsage { usage } => d.delete(usage)?,
            PickOp::DeleteStudy { study } => d.delete(study)?,
            PickOp::DeleteFace { face } => d.delete(face)?,
            PickOp::DeleteModel { model } => d.delete(model)?,
            PickOp::InsertUsage {
                assembly,
                part,
                target,
            } => {
                let u = d.insert(
                    NewUsage {
                        assembly,
                        part,
                        target,
                    }
                    .build()?,
                )?;
                out.usages.push(u);
            }
            PickOp::InsertStudy {
                model,
                part,
                target,
            } => {
                let s = d.insert(
                    NewStudy {
                        model,
                        part,
                        target,
                    }
                    .build()?,
                )?;
                out.studies.push(s);
            }
            PickOp::SetStudyTarget { study, target } => d.set(study, Study::TARGET, target)?,
            PickOp::SetAnchorTarget { anchor, target } => d.set(anchor, Anchor::TARGET, target)?,
            PickOp::InsertNamedFaceAndReturn { model, area } => {
                let other = d.insert(Face { model, area })?;
                d.name_entity(other, "pick.faces", b"other")?;
                out.faces.push(other);
                out.targets.push(d.named::<Faces>(other)?);
            }
            PickOp::SetUsagePart { usage, part } => d.set(usage, Usage::PART, part)?,
            PickOp::SetUsageTarget { usage, target } => d.set(usage, Usage::TARGET, target)?,
            PickOp::SetUsageTargetFromFace { usage, face } => {
                let pick = d.named::<Faces>(face)?;
                d.set(usage, Usage::TARGET, pick)?;
            }
            PickOp::SetModelRevision { model, revision } => {
                d.set(model, Model::REVISION, revision)?;
            }
            PickOp::RequireUnbrokenResolve { owner, via_part } => {
                if via_part {
                    d.part::<Geometry>().require_unbroken::<Resolve, _>(owner)?;
                } else {
                    d.require_unbroken::<Resolve, _>(owner)?;
                }
            }
            PickOp::InsertDatumBatch {
                model,
                target,
                count,
            } => {
                for _ in 0..count {
                    d.insert(NewDatum { model, target }.build()?)?;
                }
            }
            PickOp::SetupTwoAssemblies { datum, model, root } => {
                d.delete(datum)?;
                let target = d.part::<Geometry>().named::<Faces>(root)?;
                let simulation = d.insert(Model { revision: 3 })?;
                let study = d.insert(
                    NewStudy {
                        model: simulation,
                        part: model,
                        target,
                    }
                    .build()?,
                )?;
                let one = d.insert(Model { revision: 1 })?;
                let two = d.insert(Model { revision: 2 })?;
                let first = d.insert(
                    NewUsage {
                        assembly: one,
                        part: model,
                        target,
                    }
                    .build()?,
                )?;
                let second = d.insert(
                    NewUsage {
                        assembly: two,
                        part: model,
                        target,
                    }
                    .build()?,
                )?;
                out.models.extend([one, two, simulation]);
                out.usages.extend([first, second]);
                out.studies.push(study);
            }
            PickOp::CreateUsageBatch {
                revision,
                part,
                root,
                copies,
            } => {
                let assembly = d.insert(Model { revision })?;
                let target = d.named::<Faces>(root)?;
                out.models.push(assembly);
                for _ in 0..copies {
                    out.usages.push(
                        d.insert(
                            NewUsage {
                                assembly,
                                part,
                                target,
                            }
                            .build()?,
                        )?,
                    );
                }
            }
            PickOp::InsertPartFaceUsage { assembly, key } => {
                let part = d.insert(Model { revision: 1 })?;
                let face = d.insert(Face {
                    model: part,
                    area: 5,
                })?;
                d.name_entity(face, "pick.faces", key.as_str().as_bytes())?;
                let target = d.named::<Faces>(face)?;
                let row = d.insert(
                    NewUsage {
                        assembly,
                        part,
                        target,
                    }
                    .build()?,
                )?;
                out.models.push(part);
                out.faces.push(face);
                out.usages.push(row);
            }
            PickOp::SplitWithHiddenAnchor {
                datum,
                model,
                root,
                parent_bytes,
                left,
            } => {
                d.delete(datum)?;
                let target = Some(d.named::<Faces>(root)?);
                let anchor = d.insert(NewAnchor { model, target }.build()?)?;
                let other = d.insert(Model { revision: 2 })?;
                let hidden = d.insert(Face {
                    model: other,
                    area: 1,
                })?;
                let parent = d.verify_name(parent_bytes)?;
                d.split_entity::<Faces, _>(
                    parent,
                    Role::Side,
                    &[(Side { index: 1 }, left), (Side { index: 2 }, hidden)],
                )?;
                out.anchors.push(anchor);
                out.models.push(other);
            }
            PickOp::SplitWithSecretFace {
                secret,
                parent_bytes,
                left,
            } => {
                let model = d
                    .in_scope(ScopeKey::__from_raw_storage(secret))
                    .insert(Model { revision: 0 })?;
                let hidden = d.insert(Face { model, area: 4 })?;
                let parent = d.verify_name(parent_bytes)?;
                d.split_entity::<Faces, _>(
                    parent,
                    Role::Side,
                    &[(Side { index: 1 }, left), (Side { index: 2 }, hidden)],
                )?;
                out.models.push(model);
                out.faces.push(hidden);
            }
            PickOp::DeleteAndReplaceNamedRoot { root, model } => {
                d.delete(root)?;
                let replacement = d.insert(Face { model, area: 10 })?;
                d.name_entity(replacement, "pick.faces", b"replacement")?;
                out.faces.push(replacement);
            }
            PickOp::NameEdgeAndVerifyMismatch { face } => {
                let name = d.name_entity(face, "pick.edges", b"root")?.0;
                assert!(d.named::<Faces>(face).is_err());
                d.named::<Edges>(face)?;
                out.names.push(name);
            }
        }
    }
    Ok(out)
}

#[derive(worth_query_decl::WorthReferenceGate)]
#[worth(name = "pick.resolve")]
pub struct Resolve;

pub struct Release;
impl ::worth_query_decl::__macro::WorthDeclaration for Release {
    type Kind = ::worth_query_decl::lowering::Policy;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Policy(
            <Self as ::worth_query_decl::lowering::WorthBranchPolicy>::POLICY,
        );
}
impl WorthBranchPolicy for Release {
    const POLICY: BranchPolicyDecl = BranchPolicyDecl::new(
        "pick.release",
        &[BranchGateDecl::reference::<Resolve>()],
        &[],
    );
}

#[derive(WorthBranch)]
#[worth(name = "main", policy = Release)]
pub struct Main;

worth_query_decl::worth_part! {
    pub struct Geometry;
    declare: [Model, Face, Datum, Anchor, Usage, Faces, Edges, Usages, Inspect, Uses],
}

worth_program! {
    pub struct Picks;
    name: "pick",
    parts: [Geometry],
    declare: [
        Release,
        StudyRelease,
        Main,
        Study,
        Edit,
        SeedDrawing,
        SplitDrawing,
        SetModelRevision,
        RetargetDatumFace,
        DeleteFace,
        ReplaceDatumWithAnchor,
        SetUsageTarget,
        RequireUnbrokenResolve, ReviseResolved,
        RequireUnbrokenStudies,
        StudiesPart,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

pub fn open(disk: &RamDisk) -> Home<Picks> {
    inspecting(worth_query_open::HomeBuilder::new(
        RamMedia::new(disk),
        config(),
    ))
    .open()
    .unwrap()
    .0
}

/// `home` with the recipe for [`Inspect`].
pub fn inspecting<P>(home: HomeBuilder<P>) -> HomeBuilder<P>
where
    P: WorthProgram + Declares<Producer, Inspect> + Contains<Geometry>,
{
    home.bind_recipe::<Inspect>(|c, usage| {
        Ok(match c.part::<Geometry>().picked(*usage, Usage::TARGET)? {
            Picked::Holder(face) => held_by(face),
            Picked::Choose(pieces) => pieces.len() as u64,
            Picked::Gone | Picked::Cleared | Picked::Withheld => 0,
        })
    })
}

/// What [`Inspect`] answers about a usage whose pick `face` alone holds.
pub fn held_by(face: EntityRef<Face>) -> u64 {
    face.id().slot() + 1000
}

pub fn edit<A>(s: &Session<Picks>, input: A) -> Result<A::Made, Error>
where
    Picks: Declares<Action, A>,
    A: InstalledAction<Picks, Refusal = Error> + WorthAction<Basis = Latest>,
{
    s.act(input).map_err(worth_query_host::Error::from)
}

pub struct Drawing {
    pub model: EntityRef<Model>,
    pub root: EntityRef<Face>,
    pub left: EntityRef<Face>,
    pub right: EntityRef<Face>,
    pub parent: EntityName,
    pub datum: EntityRef<Datum>,
    pub branch: BranchId,
}

pub fn drawing(home: &Home<Picks>) -> (Session<Picks>, Drawing) {
    let s = home.session(principal(home, "designer", OWNER)).unwrap();
    let (model, root, left, right, parent, datum) = s.act_ephemeral(SeedDrawing {}).unwrap();
    let branch = s.branches().create("drawing").unwrap();
    s.branches().switch(branch).unwrap();
    (
        s,
        Drawing {
            model,
            root,
            left,
            right,
            parent,
            datum,
            branch,
        },
    )
}

impl Drawing {
    pub fn split(&self, s: &Session<Picks>) -> Vec<EntityName> {
        s.act_ephemeral(SplitDrawing {
            parent_bytes: self.parent.id().to_bytes(),
            left: self.left,
            right: self.right,
        })
        .unwrap()
    }

    pub fn state(&self, s: &Session<Picks>) -> NameStanding {
        s.pin().unwrap().view(self.datum).unwrap().state
    }

    pub fn unrelated(&self, s: &Session<Picks>) {
        edit(
            s,
            SetModelRevision {
                model: self.model,
                revision: 1,
            },
        )
        .unwrap();
    }
}
