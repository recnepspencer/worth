//! Savepoints are entered only through the installed action's writer.
use super::*;
use worth_query_declaration::facade::application_schema::fragment::RecordSelection;
use worth_query_execution_attempt::facade::ports::AuthoringSavepointInternalPort as _;
pub use worth_query_execution_attempt::facade::ports::WorthQuerySavepointDenial;

impl<Schema, Binding> CandidateWriter<'_, Schema, Binding>
where
    Schema: ApplicationSchema,
    Binding: ApplicationMutationBinding<Schema>,
{
    /// Keep the nested step only after Native validation. A returned refusal
    /// or unwinding restores the outer candidate. The caller may catch a
    /// refusal and continue writing through this writer.
    pub fn with_savepoint<T, E>(
        &mut self,
        step: impl FnOnce(&mut CandidateWriter<'_, Schema, Binding>) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<WorthQuerySavepointDenial>,
    {
        let issue_partition = self
            .issue_savepoint_partition
            .ok_or(WorthQuerySavepointDenial::UnsupportedCandidate)?;
        let mut savepoint = self
            .candidate
            .borrow_savepoint(&self.execution, issue_partition)?;
        let value = {
            let mut writer = CandidateWriter::new(
                savepoint.writer(),
                self.execution,
                Some(issue_partition),
                self.value_bindings,
                self.secret_custody,
            );
            step(&mut writer)?
        };
        savepoint.accept(&self.execution)?;
        Ok(value)
    }

    /// Inspect a field from the real unpublished image, under the exact read
    /// grant carried by this action. A fresh read sees the surviving writes
    /// after rollback. The returned value carries no pin or write authority.
    pub fn applied_savepoint_field<Entity>(
        &mut self,
        target: &WorthQueryApplicationEffectEntity<Schema, Entity>,
        field: impl RecordSelection<Entity = Entity>,
    ) -> Result<Option<worth_foundational::facade::AspectValue>, WorthQuerySavepointDenial> {
        self.candidate
            .observe_savepoint_field(&self.execution, target, field.identity())
    }
}
