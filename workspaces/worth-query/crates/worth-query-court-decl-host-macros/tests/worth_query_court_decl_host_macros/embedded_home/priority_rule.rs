//! The notebook refuses a zero priority at the commit boundary.
use worth_query_decl::facade::application_schema::*;
use worth_query_host::facade::application_invariants::*;

use super::schema::{Note, NoteRow};
use super::NotebookSchema;

pub struct NonzeroPriority;
impl ApplicationInvariantMarkerIdentity<NotebookSchema> for NonzeroPriority {
    const IDENTIFIER: &'static str = "nonzero-priority";
    const MAJOR: u16 = 1;
    const MINOR: u16 = 0;
}

pub fn definition() -> ApplicationInvariantDefinition<NotebookSchema, NonzeroPriority> {
    let note = || [ApplicationInvariantScopeTarget::Entity("Note".into())];
    ApplicationInvariantDefinition::new(
        NonzeroPriority::reference(),
        ApplicationInvariantExecutionPoint::CommitBoundary,
        RelationalInvariantWorkBudget::new(None),
        ApplicationInvariantOperationalContract::new(
            ApplicationInvariantEnforcement::BlockCommit,
            [ApplicationInvariantGroup::SchemaCompliance],
            note(),
            note(),
            "primary-relational-provider",
            ApplicationInvariantCostPosture::Touched,
        ),
    )
}

pub fn resolve(
    resolver: &WorthQueryApplicationInvariantSchemaResolver<'_, NotebookSchema>,
) -> Result<PriorityRule, String> {
    Ok(PriorityRule {
        note: resolver.typed_entity(Note::reference()).ok_or("note")?,
        priority: resolver
            .typed_field(NoteRow::COL.priority)
            .ok_or("priority")?,
    })
}

pub struct PriorityRule {
    note: WorthQueryApplicationInvariantEntityBinding<NotebookSchema, Note>,
    priority: WorthQueryApplicationInvariantFieldBinding<NotebookSchema, Note, u64>,
}

type Error = WorthQueryApplicationInvariantError<WorthQueryDomainRefusal>;
type Verdict = WorthQueryApplicationInvariantVerdict<WorthQueryDomainRefusal>;

impl WorthQueryApplicationInvariantRule<NotebookSchema> for PriorityRule {
    type Refusal = WorthQueryDomainRefusal;
    type RefusalBinding = WorthQueryDomainRefusalBinding;
    type Scope = Vec<WorthQueryApplicationInvariantEntity<NotebookSchema, Note>>;

    fn prepare_scope(
        &self,
        planner: &mut WorthQueryApplicationInvariantScopePlanner<'_, '_, NotebookSchema>,
    ) -> Result<Self::Scope, Error> {
        let proposed = planner.proposed();
        let notes = proposed.touched_entities_of(&self.note)?;
        for note in &notes {
            proposed.field(&self.priority, note)?;
        }
        Ok(notes)
    }

    fn evaluate(
        &self,
        context: &WorthQueryApplicationInvariantContext<'_, '_, NotebookSchema>,
        notes: &Self::Scope,
    ) -> Result<Verdict, Error> {
        for note in notes {
            if context.proposed().field(&self.priority, note)? == Some(0) {
                return Ok(Verdict::Violation(
                    WorthQueryDomainRefusal::new(
                        "notebook.zero_priority",
                        "Use a positive priority.",
                    )
                    .expect("admissible refusal"),
                ));
            }
        }
        Ok(Verdict::Pass)
    }
}
