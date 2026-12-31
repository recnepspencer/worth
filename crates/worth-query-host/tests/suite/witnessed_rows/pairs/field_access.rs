use super::*;

/// The same field declaration is usable in both roles. Only the ordinary
/// helper can also check presence.
#[test]
fn ordinary_and_witnessed_fields_have_their_declared_operations() {
    use worth_query_host::ProducerReads;
    fn lawful(
        ordinary: &mut ProducerReads<'_, FindNearDetail>,
        pair: &mut ProducerReads<'_, FindNear>,
        detail: &mut ProducerReads<'_, <FindNear as WorthPairProducer>::Detail>,
        block: EntityRef<Block>,
    ) {
        let _ = ordinary.exists(block);
        let _ = ordinary.field(block, Block::COST);
        let _ = pair.field(block, Block::LOAD);
        let _ = detail.field(block, Block::COST);
    }
    let _ = lawful;
}
