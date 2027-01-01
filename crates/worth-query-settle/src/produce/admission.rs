//! Registration checks for required producers.
use super::{EntityDecl, Error, ProducerDecl, SettlementBindings};

impl SettlementBindings {
    /// Refuses a registration the commit cannot settle: a producer that is
    /// not required or has an incompatible earlier input.
    pub(super) fn admit(
        &self,
        decl: &ProducerDecl,
        subject: &EntityDecl,
        inputs: &worth_query_decl::lowering::ClassifiedInputs,
    ) -> Result<(), Error> {
        let name = decl.name();
        // Only reads_earlier requires an emitted supplier. A prefix
        // probe can also range over an authored index.
        let manifest = &inputs.manifest;
        for read in manifest {
            let worth_query_decl::lowering::Read::Earlier(field) = read else {
                continue;
            };
            let table = field.row();
            let supplier = self
                .registered
                .values()
                .find(|r| r.decl.emitted().any(|e| e == table));
            let also_current = manifest.iter().any(|read| {
                matches!(read, worth_query_decl::lowering::Read::Field(f) | worth_query_decl::lowering::Read::Evaluates(f) if f.row() == table)
            });
            if also_current || supplier.is_none_or(|r| inputs.upstream.contains(&r.decl.name())) {
                return Err(Error::unsupported(
                    name,
                    "reads_earlier requires a distinct ranked input",
                ));
            }
        }
        if !decl.is_required() {
            return Err(Error::unsupported(name, "only a required producer settles in the commit; memoize a fresh one with JobContext::ask"));
        }
        if decl.subject_entity().as_ref() != Some(subject) {
            return Err(Error::unsupported(
                name,
                "a required producer settles over the rows of an entity it reads",
            ));
        }
        Ok(())
    }
}
