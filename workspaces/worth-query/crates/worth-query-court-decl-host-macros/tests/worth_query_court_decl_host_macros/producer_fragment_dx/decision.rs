//! An outline is decided from its capture and its previous publication, each
//! read through the fragment, then written as text.
use worth_query_decl::facade::{
    application_operation::*,
    application_schema::{fragment::*, OperationReads},
};
use worth_query_host::facade::{application_contribution::*, primary_graph::*};

use super::operation::*;
use super::outline_link::{self, LinkEdit};
use super::probe::{self, Armed};
use super::producer::{Capture, Captured, FirstProducer, LaterProducer, Outliner};
use super::reading::elements;
use super::schema::*;
use super::{execution, Failure};

type Target<E> = WorthQueryInvariantMutationTarget<SketchSchema, E>;
type Identity<E> = WorthQueryInvariantEntityIdentity<SketchSchema, E>;
type Data = WorthQueryCapturedProducerInputs<SketchSchema, Capture, Captured>;

pub struct First {
    sketch: Target<Sketch>,
    captured: String,
    predecessor: String,
}

pub struct Later {
    link_edit: Option<LinkEdit>,
    outline: Target<Outline>,
    runs: u64,
    captured: String,
    predecessor: String,
}

fn denied(cause: impl std::error::Error + Send + Sync + 'static) -> HandlerExecutionDenial {
    HandlerExecutionDenial::new(cause)
}

fn read_element_positions<B>(
    reader: &mut DecisionReader<'_, '_, '_, SketchSchema, B>,
    sketch: &Identity<Sketch>,
) -> Result<(), HandlerExecutionDenial>
where
    B: ApplicationMutationBinding<SketchSchema>,
    ElementOf: OperationReads<B::Operation>,
{
    for link in reader
        .relations_to(ElementOf::reference(), sketch)
        .map_err(denied)?
    {
        let position = reader.relation_field(&link, element_position())?;
        assert!(
            position.is_some(),
            "draw initializes every element link position"
        );
        reader
            .fragment(Records)
            .map_err(denied)?
            .read(&link.into_from().for_fragment(), SolveCases, &mut |_, _| {
                Ok(())
            })
            .map_err(denied)?;
    }
    Ok(())
}

/// Describes the sketch. An armed fault meets its refusal first, which this
/// capture discards.
fn capture<B>(
    reader: &mut WorthQueryProducerInputReader<'_, '_, '_, SketchSchema, B, Capture>,
) -> Result<Data, HandlerExecutionDenial>
where
    B: ApplicationMutationBinding<SketchSchema>,
    B::ScopeBinding: ApplicationMutationScopeBinding<SketchSchema, Scope = Sketch>,
{
    let sketch = reader.scope().for_fragment();
    let mut fragments = reader.erased_fragment_reader();
    match probe::take(Armed::is_capture) {
        Some(Armed::AbsentFragment) => {
            let opened = fragments.fragment(probe::Elsewhere).map(drop);
            probe::note(&opened.expect_err("the fragment is not installed"));
        }
        Some(Armed::Capture(fault)) => {
            let mut view = fragments.fragment(Records).map_err(denied)?;
            probe::note(&probe::meet(&mut view, &sketch, fault));
        }
        _ => {}
    }
    let mut view = fragments.fragment(Records).map_err(denied)?;
    let described = elements(&mut view, &sketch).map_err(denied)?;
    probe::keep(sketch);
    reader.finish(Captured {
        elements: described,
    })
}

/// The sketch's elements as the previous publication consumed them, or why no
/// such basis is retained. An armed fault meets its refusal, which this returns.
fn predecessor<B: ApplicationMutationBinding<SketchSchema>>(
    reader: &mut DecisionReader<'_, '_, '_, SketchSchema, B>,
    sketch: &Identity<Sketch>,
) -> Result<String, HandlerExecutionDenial> {
    let armed = probe::take(|armed| !armed.is_capture());
    let read = if armed == Some(Armed::NarrowPredecessor) {
        reader.predecessor_observation(ReadElementRows::reference(), |old| {
            let before = old
                .entity(Sketch::reference(), sketch)
                .map_err(denied)?
                .for_fragment();
            let mut view = old.fragment(Records).map_err(denied)?;
            let refusal =
                elements(&mut view, &before).expect_err("the operation declares no case read");
            probe::note(&refusal);
            Err(denied(refusal))
        })
    } else {
        reader.predecessor_observation(ReadElements::reference(), |old| {
            let before = old
                .entity(Sketch::reference(), sketch)
                .map_err(denied)?
                .for_fragment();
            let mut view = old.fragment(Records).map_err(denied)?;
            if let Some(Armed::Predecessor(fault)) = armed {
                let refusal = probe::meet(&mut view, &before, fault);
                probe::note(&refusal);
                return Err(denied(refusal));
            }
            let described = elements(&mut view, &before).map_err(denied)?;
            probe::keep(before);
            Ok(described)
        })
    };
    match read {
        Ok(described) => described,
        Err(WorthQueryProducerObservationReadDenial::PredecessorBasisUnavailable) => {
            Ok("unavailable".to_owned())
        }
        Err(denial) => Err(denied(denial)),
    }
}

impl WorthQueryProducerInputCaptureHandler<SketchSchema, FirstProducer, Capture> for Outliner {
    type Captured = Captured;
    fn capture_inputs(
        &self,
        _: &FirstOutline,
        reader: &mut WorthQueryProducerInputReader<
            '_,
            '_,
            '_,
            SketchSchema,
            FirstOutlineBinding,
            Capture,
        >,
    ) -> HandlerResult<Data, WorthQueryOperationBodyDenial> {
        capture(reader).into()
    }
    fn prepare_captured_decision(
        &self,
        input: &FirstOutline,
        captured: Data,
        reader: &mut DecisionReader<'_, '_, '_, SketchSchema, FirstOutlineBinding>,
    ) -> WorthQueryDecisionPlan<First, WorthQueryOperationBodyDenial> {
        let decide = || {
            let sketch = reader
                .resolve_entity(SketchRow::COL.id, input.sketch)
                .map_err(denied)?;
            if self.read_elements_in_decision {
                read_element_positions(reader, &sketch)?;
            }
            Ok::<_, HandlerExecutionDenial>(First {
                predecessor: predecessor(reader, &sketch)?,
                sketch: reader.mutation_target(&sketch).map_err(denied)?,
                captured: captured.into_data().elements,
            })
        };
        WorthQueryDecisionPlan::immediate(decide().into())
    }
}

impl WorthQueryProducerInputCaptureHandler<SketchSchema, LaterProducer, Capture> for Outliner {
    type Captured = Captured;
    fn capture_inputs(
        &self,
        _: &LaterOutline,
        reader: &mut WorthQueryProducerInputReader<
            '_,
            '_,
            '_,
            SketchSchema,
            LaterOutlineBinding,
            Capture,
        >,
    ) -> HandlerResult<Data, WorthQueryOperationBodyDenial> {
        capture(reader).into()
    }
    fn prepare_captured_decision(
        &self,
        input: &LaterOutline,
        captured: Data,
        reader: &mut DecisionReader<'_, '_, '_, SketchSchema, LaterOutlineBinding>,
    ) -> WorthQueryDecisionPlan<Later, WorthQueryOperationBodyDenial> {
        let decide = || {
            let sketch = reader
                .resolve_entity(SketchRow::COL.id, input.sketch)
                .map_err(denied)?;
            let predecessor = predecessor(reader, &sketch)?;
            let later = reader
                .prior_output_if_present::<LaterOutlineBinding, KeptOutline>()
                .map_err(denied)?;
            let outline = match later {
                Some(outline) => outline,
                None => reader
                    .prior_output::<FirstOutlineBinding, CreatedOutline>()
                    .map_err(denied)?,
            };
            let keyed = reader
                .owned_child_by_key(OutlineOf, &sketch, &input.sketch)
                .map_err(denied)?;
            assert_eq!(keyed.as_ref(), Some(&outline));
            assert!(reader
                .owned_child_by_key(OutlineOf, &sketch, &0_u64)
                .map_err(denied)?
                .is_none());
            if self.read_elements_in_decision {
                read_element_positions(reader, &sketch)?;
            }
            let mut view = reader.fragment(Records).map_err(denied)?;
            let entity = outline.for_fragment();
            let runs = view
                .read(&entity, OutlineFacts, &mut |_, _| Ok(()))
                .map_err(denied)?
                .runs;
            if self.read_elements_in_decision {
                let mark = view
                    .read(&entity, OutlineMarkCases, &mut |_, _| Ok(()))
                    .map_err(denied)?;
                assert_eq!(mark, OutlineMark::for_run(runs));
            }
            let link_edit = self
                .link_effect
                .map(|effect| outline_link::decide(reader, effect, &outline))
                .transpose()?;
            Ok::<_, HandlerExecutionDenial>(Later {
                link_edit,
                outline: reader.mutation_target(&outline).map_err(denied)?,
                runs: runs + 1,
                captured: captured.into_data().elements,
                predecessor,
            })
        };
        WorthQueryDecisionPlan::immediate(decide().into())
    }
}

const RELATIONAL: Option<&[WorthQueryOperationDurableCapability]> =
    Some(&[WorthQueryOperationDurableCapability::RelationalMutation]);

fn uncaptured() -> Failure {
    execution(std::io::Error::other(
        "an outline is decided from a capture",
    ))
}

impl OperationHandler<SketchSchema, FirstOutlineBinding> for Outliner {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        RELATIONAL
    }
    fn decide(
        &self,
        _: &FirstOutline,
        _: &mut DecisionReader<'_, '_, '_, SketchSchema, FirstOutlineBinding>,
    ) -> Result<First, Failure> {
        Err(uncaptured())
    }
    fn build_candidate(
        &self,
        input: &FirstOutline,
        decision: First,
        writer: &mut CandidateWriter<'_, SketchSchema, FirstOutlineBinding>,
    ) -> Result<(), Failure> {
        let sketch = writer
            .projected_entity(&decision.sketch)
            .map_err(execution)?;
        let key = WorthQueryApplicationEntityKey::new(format!("outline-{}", input.sketch))
            .map_err(execution)?;
        let outline = writer
            .create_entity_in_context(&sketch, Outline::reference(), key)
            .map_err(execution)?;
        let row = OutlineRow {
            sketch: input.sketch,
            runs: 1,
            captured: decision.captured,
            predecessor: decision.predecessor,
        };
        let (carrier, created) = (sketch.for_fragment(), outline.for_fragment());
        let mut view = writer.fragment(Records).map_err(execution)?;
        view.write(&created, OutlineFacts, &row, &mut |_, _| Ok(()))
            .map_err(execution)?;
        view.write_one_of(&created, &OutlineMark::for_run(1), &mut |_, _| Ok(()))
            .map_err(execution)?;
        view.link(&created, OutlineOf, &carrier)
            .map_err(execution)?;
        if self.link_effect.is_some() {
            outline_link::initialize(writer, &outline, &sketch)?;
        }
        writer
            .create_output::<CreatedOutline>(&outline)
            .map_err(execution)
    }
}

impl OperationHandler<SketchSchema, LaterOutlineBinding> for Outliner {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        RELATIONAL
    }
    fn decide(
        &self,
        _: &LaterOutline,
        _: &mut DecisionReader<'_, '_, '_, SketchSchema, LaterOutlineBinding>,
    ) -> Result<Later, Failure> {
        Err(uncaptured())
    }
    fn build_candidate(
        &self,
        _: &LaterOutline,
        decision: Later,
        writer: &mut CandidateWriter<'_, SketchSchema, LaterOutlineBinding>,
    ) -> Result<(), Failure> {
        let outline = writer
            .projected_entity(&decision.outline)
            .map_err(execution)?;
        let edit = OutlineRun {
            runs: FieldEdit::Set(decision.runs),
            captured: FieldEdit::Set(decision.captured),
            predecessor: FieldEdit::Set(decision.predecessor),
        }
        .into_edit()
        .map_err(execution)?;
        let mut view = writer.fragment(Records).map_err(execution)?;
        view.apply_edit(&outline.for_fragment(), OutlineFacts, edit)
            .map_err(execution)?;
        if self.read_elements_in_decision {
            view.write_one_of(
                &outline.for_fragment(),
                &OutlineMark::for_run(decision.runs),
                &mut |_, _| Ok(()),
            )
            .map_err(execution)?;
        }
        if let Some(edit) = decision.link_edit {
            edit.apply(writer, &outline)?;
        }
        writer
            .preserve_output::<KeptOutline>(&outline)
            .map_err(execution)
    }
}
