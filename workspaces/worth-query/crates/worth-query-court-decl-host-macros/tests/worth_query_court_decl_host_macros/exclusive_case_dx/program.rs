//! The sketch program: one seeded dimension per kind, each with one note. Two
//! are seeded as one-of values, the angle one column at a time.
use std::time::Duration;

use worth_query_decl::facade::application_program::*;
use worth_query_decl::facade::application_schema::fragment::Registration;
use worth_query_decl::facade::application_schema::*;
use worth_query_decl::facade::authentication::*;
use worth_query_decl::facade::{worth_query_ability, worth_query_policy};
use worth_query_host::facade::{
    admission::authenticated_principal::*, application_installation::ApplicationBuildIdentity,
    branches::BranchAuthorization, domain::WorthQueryInstalledApplicationSchema,
    eligibility::WorthQueryEligibilityQuestion, primary_graph::*, worth_query_application_program,
    WorthQueryApplicationHome, WorthQueryDirectoryOpenDenial, WorthQueryHomeConfig,
};
use worth_query_host::Home;

use super::exclusivity::*;
use super::faces::*;
use super::kind::*;
use super::note::*;
use super::retirement::*;
use super::schema::*;
use super::style_delta::*;

worth_query_decl::facade::worth_query_authentication_method!(SketchMethod);
worth_query_decl::facade::worth_query_authentication_audience!(SketchAudience);
worth_query_decl::facade::worth_query_principal_issuer!(SketchIssuer);
worth_query_ability!(pub GovernSketchBranches scoped_to Owner, in SketchSchema);
worth_query_policy!(pub SketchBranchPolicy in SketchSchema);

pub struct SketchBranchGovernance;
impl Registration<SketchSchema> for SketchBranchGovernance {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<SketchSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<SketchSchema>, ApplicationSchemaDeclarationDenial>
    {
        let owner = Owner::reference();
        let path = ApplicationAuthorizationPathBuilder::from_principal(owner)
            .where_equal(
                OwnerRow::COL.id,
                ApplicationEncodedScalarValue::try_new(1_u64).unwrap(),
            )
            .unwrap();
        Ok(builder
            .policy(SketchBranchPolicy::reference())
            .ability(GovernSketchBranches::reference())
            .ability_policy(
                GovernSketchBranches::reference(),
                SketchBranchPolicy::reference(),
                [path.allow(owner)],
            ))
    }
}

pub struct SketchFeature;
impl ApplicationFeature<SketchSchema> for SketchFeature {
    type Inputs = ApplicationFeatureInputLeaf;
    const IDENTITY: &'static str = "exclusive-case.dx.feature.v1";
}

worth_query_application_program! {
    pub feature SketchActions<SketchSchema> for SketchFeature => SketchRuntime {
        query(ReadDimensionBinding) { definition: ReadDimensionQuery::definition(); };
        query(ReadNumericDimensionBinding) { definition: ReadNumericDimensionQuery::definition(); };
        query(ReadNoteBinding) { definition: ReadNoteQuery::definition(); };
        action set_kind(SetKindBinding, KindSet, KindHandler) as SetKindAction {};
        action keep_angle(SiblingKeptBinding, SiblingKept, KindHandler) as KeepAngleAction {};
        action inspect_kind(InspectKindBinding, KindInspected, KindHandler) as InspectKindAction {};
        action edit_length(EditLengthBinding, LengthEdited, KindHandler) as EditLengthAction {};
        action retire_note(RetireNoteBinding, NoteRetired, NoteHandler) as RetireNoteAction {};
        action inspect_note(InspectNoteBinding, NoteInspected, NoteHandler) as InspectNoteAction {};
        action stage_created_conflict(
            StageCreatedConflictBinding, CreatedConflictStaged, ExclusivityHandler
        ) as StageCreatedConflictAction {};
        action stage_existing_conflict(
            StageExistingConflictBinding, ExistingConflictStaged, ExclusivityHandler
        ) as StageExistingConflictAction {};
        action replace_case_twice(
            ReplaceCaseTwiceBinding, CaseReplacedTwice, ExclusivityHandler
        ) as ReplaceCaseTwiceAction {};
        action change_style(ChangeStyleBinding, StyleChanged, StyleDeltaHandler) as ChangeStyleAction {};
        action remove_style_only(RemoveStyleOnlyBinding, StyleRemovedOnly, StyleDeltaHandler) as RemoveStyleOnlyAction {};
        action write_bold_only(WriteBoldOnlyBinding, BoldWrittenOnly, StyleDeltaHandler) as WriteBoldOnlyAction {};
        action set_style(SetStyleBinding, StyleSet, RetirementHandler) as SetStyleAction {};
        action remove_plain_style(
            RemovePlainStyleBinding, PlainStyleRemoved, RetirementHandler
        ) as RemovePlainStyleAction {};
        action retire_dimension(
            RetireDimensionBinding, DimensionRetired, RetirementHandler
        ) as RetireDimensionAction {};
    }
}

worth_query_application_program! {
    pub program SketchProgram for SketchSchema {
        identity: "exclusive-case.dx.program.v1",
        rules: ApplicationRuleLeaf,
        contribution: SketchContribution {
            identity: "exclusive-case.dx.contribution.v1",
            members: [
                Records,
                OwnerBinding,
                SketchBranchGovernance,
                Faces,
                FacesOf,
                Opposite,
                FacePairs,
            ],
        },
        feature_definition: SketchActions,
    }
}
impl worth_query_host::InstallableProgram for SketchProgram {
    type Schema = SketchSchema;

    fn branch_authorization() -> Option<BranchAuthorization<SketchSchema>> {
        let permission = || {
            WorthQueryEligibilityQuestion::new(
                Desktop,
                GovernSketchBranches::reference(),
                OwnerRow::COL.id,
                1_u64,
            )
        };
        Some(
            BranchAuthorization::reading(permission())
                .creating(permission())
                .merging(permission()),
        )
    }
}

/// Seeded dimensions: their id is also their only note's id.
pub const LENGTH: u64 = 1;
pub const ANGLE: u64 = 2;
pub const FREE: u64 = 3;

fn identity() -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(SketchIssuer, "owner").unwrap()
}

fn entity_key<E>(kind: &str, id: u64) -> WorthQueryApplicationEntityKey<SketchSchema, E> {
    WorthQueryApplicationEntityKey::new(format!("{kind}-{id}")).unwrap()
}

fn seed(
    graph: &mut WorthQueryPrimaryGraphBootstrap<SketchSchema>,
    installed: &WorthQueryInstalledApplicationSchema<SketchSchema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    let binding = installed
        .principal_binding(OwnerBinding::reference())
        .unwrap();
    graph.bind_principal(
        &binding,
        WorthQueryApplicationPrincipalKey::new("owner").unwrap(),
        1_u64,
        identity(),
        WorthQueryPrincipalMappingStatus::Enabled,
    )?;
    for id in [LENGTH, ANGLE, FREE] {
        let dimension = WorthQueryApplicationEntitySeed::new(
            Dimension::reference(),
            entity_key("dimension", id),
        )
        .field(DimensionRow::COL.id, id);
        graph.bind_entity(match id {
            LENGTH => dimension.one_of(&Kind::Length {
                value: 40,
                label: "mm".to_owned(),
            }),
            ANGLE => dimension.field(kind_cases::AngleRow::COL.degrees, 90),
            _ => dimension.one_of(&Kind::Free),
        })?;
        let note = WorthQueryApplicationEntitySeed::new(Note::reference(), entity_key("note", id))
            .field(NoteRow::COL.id, id)
            .field(RemarkRow::COL.text, "check".to_owned());
        graph.bind_entity(match id {
            LENGTH => note,
            ANGLE => note.field(drawn_style::BoldRow::COL.weight, 7),
            _ => note.one_of(&Style::Plain),
        })?;
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            DimensionNotes::reference(),
            format!("dimension-note-{id}"),
            entity_key("dimension", id),
            entity_key("note", id),
        ))?;
    }
    Ok(())
}

type Graph = WorthQueryPrimaryGraphBootstrap<SketchSchema>;
type Seeded = Result<(), WorthQueryPrimaryGraphInstallationDenial>;

/// The court's initial state, then whatever `more` adds to it.
fn config<'a>(
    clock: &WorthQueryAdmissionClock,
    more: impl FnOnce(&mut Graph) -> Seeded + 'a,
) -> WorthQueryHomeConfig<'a, SketchSchema, SketchProgram> {
    let build = ApplicationBuildIdentity::parse("0e0f0e0f-0e0f-4e0f-8e0f-0e0f0e0f0e0f").unwrap();
    let runtime = SketchRuntime::new(
        KindHandler,
        KindHandler,
        KindHandler,
        KindHandler,
        NoteHandler,
        NoteHandler,
        ExclusivityHandler,
        ExclusivityHandler,
        ExclusivityHandler,
        StyleDeltaHandler,
        StyleDeltaHandler,
        StyleDeltaHandler,
        RetirementHandler,
        RetirementHandler,
        RetirementHandler,
    );
    WorthQueryHomeConfig::new(build, (runtime,))
        .with_clock(clock.clone())
        .with_initial_state(|_, graph, installed| {
            seed(graph, installed)?;
            more(graph)
        })
}

/// Opens a Memory Home, or opens or reopens a Directory Home at `path`.
pub fn open(
    clock: &WorthQueryAdmissionClock,
    path: Option<&std::path::Path>,
) -> Home<SketchProgram> {
    let config = config(clock, |_| Ok(()));
    match path {
        Some(path) => Home::<SketchProgram>::open_directory(path, config),
        None => Home::<SketchProgram>::open_memory(config),
    }
    .unwrap_or_else(|denial| panic!("sketch Home opens: {denial}"))
}

/// Opens a Memory Home whose application commands project its committed state.
pub fn open_projecting(
    clock: &WorthQueryAdmissionClock,
) -> WorthQueryApplicationHome<SketchSchema, SketchProgram> {
    WorthQueryApplicationHome::open_memory(config(clock, |_| Ok(())))
        .unwrap_or_else(|denial| panic!("sketch Home opens: {denial}"))
}

/// Opens a Memory Home over the court's initial state and `more`.
pub fn open_seeded(
    more: impl FnOnce(&mut Graph) -> Seeded,
) -> Result<Home<SketchProgram>, WorthQueryDirectoryOpenDenial<SketchSchema, SketchProgram>> {
    Home::<SketchProgram>::open_memory(config(&WorthQueryAdmissionClock::system(), more))
}

pub fn local_owner() -> WorthQueryLocalProcessPrincipal {
    WorthQueryLocalProcessPrincipal::new(
        identity(),
        SketchAudience,
        SketchMethod,
        Duration::from_secs(600),
    )
    .unwrap()
}
