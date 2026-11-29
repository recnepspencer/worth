//! One B1 routing pass over the exact delivered correspondence.
use super::BridgeGranularInvalidationDelivery;
use crate::correspondence::{BridgeCorrespondenceDeliveryReceipt, BridgeSemanticLocality};
use crate::relational_source::identity_parts::RelationalBridgeRecordIdentityParts;
use std::collections::BTreeMap;

/// First exact receipt per touched record in authoritative delivery order.
pub struct BridgeScopedDeliveryTouches<'a> {
    records: BTreeMap<RelationalBridgeRecordIdentityParts, &'a BridgeCorrespondenceDeliveryReceipt>,
    shared_input: Option<&'a BridgeCorrespondenceDeliveryReceipt>,
}

impl<'a> BridgeScopedDeliveryTouches<'a> {
    pub fn from_deliveries(deliveries: &'a [BridgeGranularInvalidationDelivery]) -> Self {
        let mut records = BTreeMap::new();
        let mut shared_input = None;
        for delivery in deliveries {
            let receipt = delivery.correspondence_receipt();
            let changes = receipt.change_set();
            // Correspondence delivery already filters by partition, binding and change kind.
            if !changes.changes().is_empty()
                && matches!(
                    changes.dependency().locality(),
                    BridgeSemanticLocality::SourcePartition(_)
                        | BridgeSemanticLocality::WholeLogicalGraph
                )
            {
                shared_input.get_or_insert(receipt);
            }
            for change in changes.changes() {
                if let Some(record) = change.relational_record_identity() {
                    records.entry(record).or_insert(receipt);
                }
            }
        }
        Self {
            records,
            shared_input,
        }
    }

    pub fn first_touch(
        &self,
        record: RelationalBridgeRecordIdentityParts,
    ) -> Option<&'a BridgeCorrespondenceDeliveryReceipt> {
        self.records.get(&record).copied()
    }

    /// First delivered change to a partition-wide or graph-wide input.
    pub fn shared_input(&self) -> Option<&'a BridgeCorrespondenceDeliveryReceipt> {
        self.shared_input
    }
}
