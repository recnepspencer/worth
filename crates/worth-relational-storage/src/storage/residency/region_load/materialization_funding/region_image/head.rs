//! `REG10` head preflight: the summary member and each head page member.
use super::*;

pub fn head(raw: Raw<'_>, contract: u64, request: &ExecutionRequest<'_, '_>) -> Result<Quote> {
    work(request, raw.0.len() as u64)?;
    let mut quote = Quote::bytes(
        sum(
            shared::<RegionHeadImage>()?,
            vector::<[usize; 2]>(16 * usize::BITS as usize)?,
        )?,
        0,
    );
    record(
        raw,
        &[
            "kind_projection",
            "history_kind_projection",
            "partition",
            "history_frontiers",
            "adjacency_kinds",
            "reverse_adjacency_kinds",
            "head_pages",
        ],
        request,
        |i, value| {
            quote.add(match i {
                0 | 1 => projection(value, request)?,
                2 => partition(value, contract, request)?,
                3 => frontiers(value, request)?,
                4 | 5 => kinds(value, request)?,
                6 => roster(value, request)?,
                _ => return Err(damaged()),
            })
        },
    )?;
    Ok(quote)
}

/// A paged head: the summary member plus every page member's quote.
pub fn paged_head<'b>(
    summary: Raw<'b>,
    pages: impl IntoIterator<Item = Raw<'b>>,
    contract: u64,
    request: &ExecutionRequest<'_, '_>,
) -> Result<Quote> {
    let mut quote = head(summary, contract, request)?;
    for page in pages {
        quote.add(head_page(page, contract, request)?)?;
    }
    Ok(quote)
}

/// One head page: its physical row column, its partial partition image and
/// its slots' facts. A merged head pays the sum of its pages' quotes.
pub fn head_page(raw: Raw<'_>, contract: u64, request: &ExecutionRequest<'_, '_>) -> Result<Quote> {
    work(request, raw.0.len() as u64)?;
    let mut quote = Quote::bytes(
        shared::<crate::storage::data::region_head_pages::RegionHeadPage>()?,
        0,
    );
    record(
        raw,
        &["domain", "first_slot", "physical", "partition", "facts"],
        request,
        |i, value| {
            match i {
                2 => quote.add(scalars::<u64>(value, request)?)?,
                3 => quote.add(partition(value, contract, request)?)?,
                4 => quote.add(facts(value, request)?)?,
                _ => {}
            }
            Ok(())
        },
    )?;
    Ok(quote)
}

/// A page's frontiers, adjacency kinds and kind-projection fragments.
fn facts(raw: Raw<'_>, request: &ExecutionRequest<'_, '_>) -> Result<Quote> {
    let mut quote = Quote::default();
    record(
        raw,
        &[
            "frontiers",
            "adjacency_kinds",
            "reverse_adjacency_kinds",
            "kind_projection",
            "history_kind_projection",
        ],
        request,
        |i, value| {
            quote.add(match i {
                0 => frontier_rows(value, request)?,
                1 | 2 => kinds(value, request)?,
                _ => projection(value, request)?,
            })
        },
    )?;
    Ok(quote)
}

/// The summary's page roster: one fixed-size reference per page.
fn roster(raw: Raw<'_>, request: &ExecutionRequest<'_, '_>) -> Result<Quote> {
    let mut count = 0;
    record(raw, &["pages"], request, |_, value| {
        count = sequence(value, request, |_| Ok(()))?;
        Ok(())
    })?;
    Ok(Quote::bytes(
        vector::<crate::storage::data::region_head_pages::RegionHeadPageRef>(count)?,
        0,
    ))
}

fn partition(raw: Raw<'_>, contract: u64, request: &ExecutionRequest<'_, '_>) -> Result<Quote> {
    let mut quote = Quote::default();
    record(
        raw,
        &[
            "partition_id",
            "entity_arena",
            "relation_arena",
            "adjacency",
            "reverse_adjacency",
        ],
        request,
        |i, value| {
            if i != 0 {
                quote.add(if i <= 2 {
                    arena(value, i == 1, contract, request)?
                } else {
                    adjacency(value, request)?
                })?;
            }
            Ok(())
        },
    )?;
    Ok(quote)
}
