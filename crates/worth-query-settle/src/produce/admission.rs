//! Registration checks for required producers.
use super::{EntityDecl, Error, ProducerDecl, ProgramDecl, SettlementBindings};

impl SettlementBindings {
    /// Refuses a registration the commit cannot settle: a producer that is
    /// not required, reads an entity outside its subject's co-disclosure
    /// class, or has an incompatible earlier input.
    pub(super) fn admit(
        &self,
        program: &ProgramDecl,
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
        let class = |entity: &'static str| {
            let mut root = entity;
            for _ in 0..self.registered.len() {
                let Some(parent) = self
                    .registered
                    .values()
                    .find(|reg| reg.decl.emitted().any(|e| e == root))
                else {
                    break;
                };
                root = parent.subject.name();
            }
            program
                .entity(root)
                .and_then(EntityDecl::disclosure_owner)
                .map_or(root, |owner| owner.owner())
        };
        if inputs
            .rows
            .iter()
            .any(|read| program.entity(read).is_some() && class(read) != class(subject.name()))
        {
            return Err(Error::unsupported(
                name,
                "a required producer's output is disclosed with its subject row, so it reads only that row's entity and those disclosed with the same owner",
            ));
        }
        Ok(())
    }
}
