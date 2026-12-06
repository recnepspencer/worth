//! Seed stock, branch principals and disconnected scaling fixtures.
use worth_query_host::facade::application_contribution::WorthQueryBootstrapAdvancementPhase;

use super::*;

/// Labels every branch starts with.
const LABELS: [&str; 3] = ["fragile", "cold", "heavy"];
/// Items every branch starts with, each with a hundred on hand.
const ITEMS: [&str; 2] = ["bolt", "nut"];

fn key<Entity>(value: &str) -> WorthQueryApplicationEntityKey<StockSchema, Entity> {
    WorthQueryApplicationEntityKey::new(value.to_owned()).unwrap()
}

pub(super) fn seed(
    phase: &WorthQueryBootstrapAdvancementPhase<'_>,
    graph: &mut WorthQueryPrimaryGraphBootstrap<StockSchema>,
    installed: &WorthQueryInstalledApplicationSchema<StockSchema>,
    unrelated: usize,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    seed_principals(graph, installed)?;
    seed_inventory(graph)?;
    if unrelated > 0 {
        graph.commit_seed_batch(phase)?;
        seed_disconnected(phase, graph, unrelated)?;
    }
    Ok(())
}

fn seed_principals(
    graph: &mut WorthQueryPrimaryGraphBootstrap<StockSchema>,
    installed: &WorthQueryInstalledApplicationSchema<StockSchema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    let binding = installed
        .principal_binding(OwnerBinding::reference())
        .unwrap();
    for (subject, id) in [
        ("owner", OWNER),
        ("counsel", COUNSEL),
        ("reviewer", REVIEWER),
        ("approver", APPROVER),
    ] {
        graph.bind_principal(
            &binding,
            WorthQueryApplicationPrincipalKey::new(subject).unwrap(),
            id,
            identity(subject),
            WorthQueryPrincipalMappingStatus::Enabled,
        )?;
    }
    for (principal, relation) in [
        ("reviewer", "reviewer-governs"),
        ("approver", "approver-governs"),
    ] {
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            GovernsFor::reference(),
            relation,
            key(principal),
            key("owner"),
        ))?;
    }
    Ok(())
}

fn seed_inventory(
    graph: &mut WorthQueryPrimaryGraphBootstrap<StockSchema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    for label in LABELS {
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(Label::reference(), key(label))
                .field(LabelRow::COL.label_text, label.to_owned()),
        )?;
    }
    for item in ITEMS {
        seed_item(graph, item)?;
    }
    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
        Labelled::reference(),
        "bolt-heavy",
        key("bolt"),
        key("heavy"),
    ))?;
    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
        ItemOwner::reference(),
        "bolt-owner",
        key("bolt"),
        key("owner"),
    ))
}

fn seed_disconnected(
    phase: &WorthQueryBootstrapAdvancementPhase<'_>,
    graph: &mut WorthQueryPrimaryGraphBootstrap<StockSchema>,
    unrelated: usize,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    // The same number of commits at both scales isolates graph size. Seed
    // batches keep both endpoints together and stay within opening work limits.
    const BATCHES: usize = 20;
    const ITEMS_PER_DEPENDENCY: usize = 20;
    let batch_size = unrelated.div_ceil(BATCHES * 2) * 2;
    for start in (0..unrelated).step_by(batch_size) {
        let end = (start + batch_size).min(unrelated);
        for row in start..end {
            seed_item(graph, &format!("untouched-{row}"))?;
        }
        for row in (start..end - 1).filter(|row| row.is_multiple_of(ITEMS_PER_DEPENDENCY)) {
            graph.bind_relation(WorthQueryApplicationRelationSeed::new(
                DependsOn::reference(),
                format!("untouched-link-{row}"),
                key(&format!("untouched-{row}")),
                key(&format!("untouched-{}", row + 1)),
            ))?;
        }
        graph.commit_seed_batch(phase)?;
    }
    Ok(())
}

fn seed_item(
    graph: &mut WorthQueryPrimaryGraphBootstrap<StockSchema>,
    item: &str,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    graph.bind_entity(
        WorthQueryApplicationEntitySeed::new(Item::reference(), key(item))
            .field(ItemRow::COL.sku, item.to_owned())
            .field(ItemRow::COL.barcode, item.to_owned())
            .field(ItemRow::COL.title, item.to_owned())
            .field(ItemRow::COL.shelf, "A1".to_owned())
            .field(ItemRow::COL.on_hand, 100)
            .field(ItemRow::COL.notes, String::new())
            .field(ItemRow::COL.balance, 0),
    )
}
