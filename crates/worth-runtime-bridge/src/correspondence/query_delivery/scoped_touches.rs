//! One B1 routing pass over the exact delivered correspondence.
use super::BridgeGranularInvalidationDelivery;
use crate::correspondence::BridgeCorrespondenceDeliveryReceipt;
use crate::relational_source::identity_parts::RelationalBridgeRecordIdentityParts;
use std::collections::BTreeMap;

/// First exact receipt per touched record in authoritative delivery order.
pub struct BridgeScopedDeliveryTouches<'a>(
    BTreeMap<RelationalBridgeRecordIdentityParts, &'a BridgeCorrespondenceDeliveryReceipt>,
);

impl<'a> BridgeScopedDeliveryTouches<'a> {
    pub fn from_deliveries(deliveries: &'a [BridgeGranularInvalidationDelivery]) -> Self {
        let mut records = BTreeMap::new();
        for delivery in deliveries {
            let receipt = delivery.correspondence_receipt();
            for change in receipt.change_set().changes() {
                if let Some(record) = change.relational_record_identity() {
                    records.entry(record).or_insert(receipt);
                }
            }
        }
        Self(records)
    }

    pub fn first_touch(
        &self,
        record: RelationalBridgeRecordIdentityParts,
    ) -> Option<&'a BridgeCorrespondenceDeliveryReceipt> {
        self.0.get(&record).copied()
    }
}
