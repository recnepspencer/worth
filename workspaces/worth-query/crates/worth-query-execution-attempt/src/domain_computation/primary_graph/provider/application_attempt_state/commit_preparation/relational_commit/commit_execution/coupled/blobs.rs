//! Join the participants' blob leases to their one shared World commit.
use super::CoupledApplicationMember;
use worth_runtime_world::facade::BlobPromotion;

pub(in super::super) fn take_promotions(
    root: Option<BlobPromotion>,
    members: &mut [CoupledApplicationMember],
) -> Option<BlobPromotion> {
    let mut promotion = root;
    for member in members {
        let Some(next) = member
            .owned
            .as_mut()
            .and_then(|owned| owned.attempt.take_blob_promotion())
        else {
            continue;
        };
        if let Some(group) = &mut promotion {
            group.join(next);
        } else {
            promotion = Some(next);
        }
    }
    promotion
}

pub(in super::super) fn has_promotions(members: &[CoupledApplicationMember]) -> bool {
    members.iter().any(|member| {
        member
            .owned
            .as_ref()
            .is_some_and(|owned| owned.attempt.has_blob_promotion())
    })
}
