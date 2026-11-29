use core::marker::PhantomData;
use worth_query_decl::facade::application_naming::ApplicationNameDiscriminator;
use worth_query_decl::facade::application_program::{
    ApplicationFeature, ApplicationFeatureDefinition, ApplicationLocalityGranule,
    ApplicationLocalityScope, ApplicationOutputPort, ApplicationProgramDefinition,
    ApplicationRuleLeaf,
};
use worth_query_decl::facade::application_schema::UnitApplicationValueBinding;
use worth_query_decl::facade::application_schema::{
    fragment::*, ApplicationDerivedRelation, ApplicationInvariantCostPosture,
    ApplicationInvariantScopeTarget, ApplicationProjectedDomain, FiniteCase,
};
use worth_query_decl::facade::{
    expressions, WorthQueryComponentSet, WorthQueryDerived, WorthQueryDerivedRelation,
    WorthQueryFeature, WorthQueryFiniteCase, WorthQueryInvariant, WorthQueryProgram,
    WorthQueryProjectedDomain, WorthQueryRecord, WorthQueryRelation, WorthQuerySchema,
};

#[derive(WorthQuerySchema)]
#[worth_query(schema, name = "scene", owner = "reference.cad", bindings = NativeScalars, members(Body<T>, FaceUses<T>, Opposites<T>, Groups<T>))]
pub struct Scene<T: 'static>(PhantomData<T>);

#[derive(WorthQuerySchema)]
#[worth_query(entity, name = "Body", aspects(BodyFacts<'static, T>), relations(Adjacent<T>), reference(Scene<T>, Scene<T>))]
pub struct Body<T: 'static>(PhantomData<T>);

#[derive(WorthQueryRecord)]
#[worth_query(bindings = NativeScalars, aspect = BodyFacts, fragment = Scene<T>, entity = Body<T>)]
pub struct Bounds<'loan, T>
where
    T: 'static,
    'loan: 'static,
{
    pub width: u64,
    pub height: u64,
    family: PhantomData<(&'loan (), T)>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthQueryFiniteCase)]
pub enum FaceSide {
    #[worth_query(rename = "Negative")]
    Back,
    Positive,
}

#[derive(WorthQueryProjectedDomain)]
#[worth_query(schema = Scene<T>, id = "FaceUses", carrier = Body<T>, case = FaceSide)]
pub struct FaceUses<T: 'static>(PhantomData<T>);

#[derive(ApplicationNameDiscriminator)]
#[worth_query(identity = "reference.cad.side_index")]
pub struct SideIndex<const N: usize>(u32);

#[derive(WorthQueryRelation)]
#[worth_query(to = Body<T>, from = Body<T>, reference(Scene<T>, Scene<T>))]
pub struct Adjacent<T: 'static>(PhantomData<T>);

#[derive(WorthQueryDerivedRelation)]
#[worth_query(schema = Scene<T>, id = "Opposites", from = Body<T>, to = Body<T>, recipe = opposite::<T>)]
pub struct Opposites<T: 'static>(PhantomData<T>);

fn opposite<T: 'static>() -> ApplicationDerivedRelation<Scene<T>, Body<T>, Body<T>> {
    ApplicationDerivedRelation::relation(Adjacent::<T>::reference()).without_self_edges()
}

#[derive(WorthQueryComponentSet)]
#[worth_query(schema = Scene<T>, id = "Groups", member = Body<T>, source = Opposites<T>)]
pub struct Groups<T: 'static>(PhantomData<T>);

#[derive(WorthQueryInvariant)]
#[worth_query(
    schema = Scene<T>, id = "body_limits", point = CommitBoundary, enforce = BlockCommit,
    provider = "BodyLimitsProvider", groups(SchemaCompliance), cost = ApplicationInvariantCostPosture::Touched,
    reads(ApplicationInvariantScopeTarget::Entity("Body".into())), applies = reads,
)]
pub struct BodyLimits<T: 'static>(PhantomData<T>);

#[derive(WorthQueryFeature)]
#[worth_query(schema = Scene<T>, identity = "reference.cad.scene", artifacts(Mesh<T>))]
pub struct SceneFeature<T: 'static>(PhantomData<T>);

pub struct MeshOutput<T>(PhantomData<T>);
impl<T: 'static> ApplicationOutputPort<Scene<T>, SceneFeature<T>> for MeshOutput<T> {
    type Value = UnitApplicationValueBinding;
    const IDENTITY: &'static str = "reference.cad.mesh_output";
}

pub struct MeshLocality;
impl ApplicationLocalityScope for MeshLocality {
    const IDENTITY: &'static str = "reference.cad.mesh_locality";
    const GRANULE: ApplicationLocalityGranule = ApplicationLocalityGranule::Partition;
}

#[derive(WorthQueryDerived)]
#[worth_query(
    schema = Scene<T>, feature = SceneFeature<T>, identity = "reference.cad.mesh",
    output = MeshOutput<T>, locality = MeshLocality,
    retention = Disposable, succession = Recompute, required = false,
    producer_family = "reference.cad.geometry", reuse = "canonical", stopped = "cancelled",
)]
pub struct Mesh<T: 'static>(PhantomData<T>);

#[derive(WorthQueryProgram)]
#[worth_query(
    schema = Scene<T>, identity = "reference.cad.program", contributions = (),
    features = SceneFeature<T>, rules = ApplicationRuleLeaf,
)]
pub struct SceneProgram<T: 'static>(PhantomData<T>);

impl<T: 'static> worth_query_host::InstallableProgram for SceneProgram<T> {
    type Schema = Scene<T>;
}

pub fn main() {
    fn inspect_program<P: worth_query_host::InstallableProgram>() {
        assert_eq!(P::feature_specs().len(), 1);
    }
    inspect_program::<SceneProgram<()>>();

    declaration_builder(Scene::<()>(PhantomData))
        .unwrap()
        .invariant(BodyLimits::<()>::definition())
        .build()
        .expect("the derived invariant belongs to the CAD schema");
    assert_eq!(Bounds::<()>::COL.width.field(), "Width");
    assert_eq!(Bounds::<()>::COL.height.field(), "Height");
    assert_eq!(FaceUses::<()>::reference().carrier(), "Body");
    assert_eq!(Opposites::<()>::reference().name(), "Opposites");
    assert_eq!(Groups::<()>::reference().member(), "Body");
    let rule = BodyLimits::<()>::definition();
    assert_eq!(
        rule.operational().applicability(),
        rule.operational().read_closure()
    );
    let specs = SceneProgram::<()>::feature_specs();
    assert_eq!(specs, SceneFeature::<()>::feature_specs());
    assert_eq!(SceneFeature::<()>::IDENTITY, "reference.cad.scene");
    assert_eq!(FaceSide::from_identifier("Negative"), Some(FaceSide::Back));
    assert_eq!(
        <SideIndex<3> as ApplicationNameDiscriminator>::DISCRIMINATOR_IDENTITY,
        "reference.cad.side_index"
    );
    assert!(expressions::expressions().parse("width * 2.0").is_ok());
}
