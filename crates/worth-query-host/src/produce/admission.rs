//! Registration checks for required producers.
use super::{EntityDecl, Error, ProducerDecl, ProducerRegistry, ProgramDecl};

impl ProducerRegistry {
    /// Refuses a registration the commit cannot settle: a producer that is
    /// not required, reads an entity outside its subject's co-disclosure
    /// class, or is coupled to one over other rows.
    pub(super) fn admit(
        &self,
        program: &ProgramDecl,
        decl: &ProducerDecl,
        subject: &EntityDecl,
    ) -> Result<(), Error> {
        let name = decl.name();
        for &table in decl.earlier_tables() {
            let supplier = self
                .registered
                .values()
                .find(|r| r.decl.emitted().any(|e| e == table));
            if decl.read_set().iter().filter(|&&t| t == table).count() != 1
                || supplier.is_none_or(|r| decl.upstream().contains(&r.decl.name()))
            {
                return Err(Error::unsupported(
                    name,
                    "reads_earlier requires a distinct ranked input",
                ));
            }
        }
        if !decl.is_required() {
            return Err(Error::unsupported(name, "only a required producer settles in the commit; memoize a fresh one with PinnedSnapshot::produce"));
        }
        if !decl.read_set().contains(&subject.name()) {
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
        if (decl.read_set().iter()).any(|read| class(read) != class(subject.name())) {
            return Err(Error::unsupported(
                name,
                "a required producer's output is disclosed with its subject row, so it reads only that row's entity and those disclosed with the same owner",
            ));
        }
        for partner in decl.coupled_with() {
            let over = self.registered.get(partner).map(|other| &other.subject);
            if over.is_some_and(|other| other != subject) {
                return Err(Error::unsupported(
                    name,
                    "coupled producers settle together, over the rows of one entity",
                ));
            }
        }
        Ok(())
    }
}
