//! The sketch program: one seeded dimension per kind, each with one note.
use std::time::Duration;

use worth_query_decl::facade::application_program::*;
use worth_query_decl::facade::authentication::*;
use worth_query_host::facade::{
    admission::authenticated_principal::*, application_installation::ApplicationBuildIdentity,
    domain::WorthQueryInstalledApplicationSchema, primary_graph::*,
    worth_query_application_program, WorthQueryHomeConfig,
};
use worth_query_host::Home;

use super::kind::*;
use super::note::*;
use super::schema::*;

worth_query_decl::facade::worth_query_authentication_method!(SketchMethod);
worth_query_decl::facade::worth_query_authentication_audience!(SketchAudience);
worth_query_decl::facade::worth_query_principal_issuer!(SketchIssuer);

pub struct SketchFeature;
impl ApplicationFeature<SketchSchema> for SketchFeature {
    type Inputs = ApplicationFeatureInputLeaf;
    const IDENTITY: &'static str = "exclusive-case.dx.feature.v1";
}

worth_query_application_program! {
    pub feature SketchActions<SketchSchema> for SketchFeature => SketchRuntime {
        query(ReadDimensionBinding) { definition: ReadDimensionQuery::definition(); };
        query(ReadNoteBinding) { definition: ReadNoteQuery::definition(); };
        action set_kind(SetKindBinding, KindSet, KindHandler) as SetKindAction {};
        action keep_angle(SiblingKeptBinding, SiblingKept, KindHandler) as KeepAngleAction {};
        action edit_length(EditLengthBinding, LengthEdited, KindHandler) as EditLengthAction {};
        action retire_note(RetireNoteBinding, NoteRetired, NoteHandler) as RetireNoteAction {};
        action inspect_note(InspectNoteBinding, NoteInspected, NoteHandler) as InspectNoteAction {};
    }
}

worth_query_application_program! {
    pub program SketchProgram for SketchSchema {
        identity: "exclusive-case.dx.program.v1",
        rules: ApplicationRuleLeaf,
        contribution: SketchContribution {
            identity: "exclusive-case.dx.contribution.v1",
            members: [Records, OwnerBinding],
        },
        feature_definition: SketchActions,
    }
}
impl worth_query_host::InstallableProgram for SketchProgram {
    type Schema = SketchSchema;
}

/// Seeded dimensions: their id is also their only note's id.
pub const LENGTH: u64 = 1;
pub const ANGLE: u64 = 2;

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
    for id in [LENGTH, ANGLE] {
        let dimension = WorthQueryApplicationEntitySeed::new(
            Dimension::reference(),
            entity_key("dimension", id),
        )
        .field(DimensionRow::COL.id, id);
        graph.bind_entity(if id == LENGTH {
            dimension
                .field(kind_cases::LengthRow::COL.value, 40)
                .field(kind_cases::LengthRow::COL.label, "mm".to_owned())
        } else {
            dimension.field(kind_cases::AngleRow::COL.degrees, 90)
        })?;
        let note = WorthQueryApplicationEntitySeed::new(Note::reference(), entity_key("note", id))
            .field(NoteRow::COL.id, id)
            .field(RemarkRow::COL.text, "check".to_owned());
        graph.bind_entity(if id == LENGTH {
            note
        } else {
            note.field(drawn_style::BoldRow::COL.weight, 7)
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

pub fn open(clock: &WorthQueryAdmissionClock) -> Home<SketchProgram> {
    let build = ApplicationBuildIdentity::parse("0e0f0e0f-0e0f-4e0f-8e0f-0e0f0e0f0e0f").unwrap();
    let runtime = SketchRuntime::new(
        KindHandler,
        KindHandler,
        KindHandler,
        NoteHandler,
        NoteHandler,
    );
    let config = WorthQueryHomeConfig::new(build, (runtime,))
        .with_clock(clock.clone())
        .with_initial_state(|_, graph, installed| seed(graph, installed));
    Home::<SketchProgram>::open_memory(config)
        .unwrap_or_else(|denial| panic!("sketch Home opens: {denial}"))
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
