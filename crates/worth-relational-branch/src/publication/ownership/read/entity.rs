//! Decode one explicitly reached Native current-fact row.
use super::*;
pub(super) fn load(
    execution: &ExecutionRequest<'_, '_>,
    basis: &AdmittedRelationalBranchBasis,
    roster: &mut CurrentPublicationRoster,
    view: &StructuralStateView<'_>,
    id: EntityId,
    kind: KindId,
    storage: &CurrentPublicationStorage,
    context: &mut MapKernelContext<'_, '_>,
) -> Result<(), TransactionCommitError> {
    use crate::schema::current_publication_ownership::{CATALOG, EDGE, POSITION, PUBLICATION};
    let aspect = if kind == storage.catalog_kind {
        CATALOG
    } else if kind == storage.publication_kind {
        PUBLICATION
    } else if kind == storage.edge_kind {
        EDGE
    } else {
        POSITION
    };
    let (publication, bytes) = view
        .entity_aspect_state(id)
        .and_then(|s| record::fields(s, aspect))
        .ok_or_else(|| damaged(&RecordRef::Entity(id)))?;
    let subject = RecordRef::Entity(id);
    if kind == storage.catalog_kind {
        retain::<(EntityId, record::Catalog)>(&mut roster._funding)?;
        let value = payload::decode(bytes, publication, &subject, &mut roster._funding, context)?;
        roster.catalogs.push((id, value));
    } else if kind == storage.publication_kind {
        let reference: record::PublicationReference =
            payload::decode(bytes, publication, &subject, &mut roster._funding, context)?;
        if reference.custody != publication {
            return Err(corrupt(publication, subject));
        }
        use sha2::Digest;
        let digest = sha2::Sha256::digest(bytes).into();
        let head = view
            .state()
            .get_current_partition(id.partition_id)
            .ok_or_else(|| damaged(&subject))?;
        let expected = basis
            .inner
            .root
            .output_publication_positions
            .current_owned
            .at(reference.origin.meaning.source_scope)
            .iter()
            .find(|p| p.row_digest == digest);
        let (value, entry_locations) = record::origin_readback::load(
            execution,
            context,
            &mut roster._funding,
            head,
            id,
            storage,
            reference,
            digest,
            expected,
        )?;
        retain::<PublicationRow>(&mut roster._funding)?;
        roster.publications.push(PublicationRow {
            entity: id,
            value,
            entry_locations,
            digest,
        });
    } else if kind == storage.edge_kind {
        let value: record::Edge =
            payload::decode(bytes, publication, &subject, &mut roster._funding, context)?;
        if value.publication != publication {
            return Err(corrupt(publication, subject));
        }
        retain::<(EntityId, record::Edge)>(&mut roster._funding)?;
        roster.edges.push((id, value));
    } else {
        let value: crate::history::data::current_route_presence::RoutePresence =
            payload::decode(bytes, publication, &subject, &mut roster._funding, context)?;
        if value.publication != publication {
            return Err(corrupt(publication, subject));
        }
        retain::<crate::history::data::current_route_presence::PresenceRow>(&mut roster._funding)?;
        roster.positions.push((id, value));
    }
    Ok(())
}
