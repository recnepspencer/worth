//! What an exported publication asked to send and what operators did.
use super::vectors::CLERK;
use worth_devtools::VerifiedHistory;
use worth_query_decl::{Ability, Rights};
use worth_query_host::MAIN;
use worth_query_ops::AuditEffect;
use worth_query_ops::EffectPayload;

/// The bank's frozen archive breaks glass at 29 and sends one transfer at
/// 30. No other publication sends anything.
pub(super) fn the_bank_exports_every_effect(history: &VerifiedHistory, expected_payload: &[u8]) {
    use worth_query_ops::AuditEvent::{Adopt, Delete, Fork, GestureLink};
    let refs = |lsn| {
        history
            .records()
            .iter()
            .find(|p| p.stamp.seq().get() == lsn)
            .expect("publication")
            .refs
            .as_slice()
    };
    let [(gesture, Fork), (MAIN, GestureLink(Some(link)))] = refs(17) else {
        unreachable!("gesture opening and parent link must be explicit")
    };
    assert_eq!(gesture, link);
    assert_eq!(
        refs(19),
        &[(MAIN, Adopt), (*gesture, Delete), (MAIN, GestureLink(None))]
    );

    let sent: Vec<_> = (history.records().iter())
        .flat_map(|publication| {
            (publication.effects.iter()).map(move |effect| (publication, effect))
        })
        .collect();
    let [(elevated, AuditEffect::Elevated(audit)), (transfer, AuditEffect::Outbound(intent))] =
        sent.as_slice()
    else {
        unreachable!(
            "{:?}",
            sent.iter().map(|(_, effect)| effect).collect::<Vec<_>>()
        );
    };
    assert_eq!(elevated.stamp.seq().get(), 29);
    assert_eq!(audit.principal.to_le_bytes(), CLERK);
    assert_eq!(audit.reason, "sealed incident");
    assert_eq!(audit.branch, MAIN);
    assert_eq!(audit.rights, Rights::of(&[Ability::ReadSensitive]));
    let activated = audit.activated.unix_micros();
    assert_eq!(activated, elevated.clock);
    assert_eq!(audit.expires.unix_micros(), activated + 60_000_000);

    assert_eq!(transfer.stamp.seq().get(), 30);
    assert_eq!((intent.destination, intent.operation), (7, 60));
    assert!(
        matches!(&intent.payload, EffectPayload::Inline(bytes) if bytes.as_bytes() == expected_payload)
    );
}
