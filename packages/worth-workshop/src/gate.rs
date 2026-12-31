//! `MAIN`'s price gate: a line lands on `MAIN` only in [`line_scope`], and only
//! at the price its buyer approved, by commit, merge or fast-forward alike.
use worth_query_decl::{Landing, RefMove, ScopeRows, Violation, WorthBranch, WorthPolicy};

use crate::program::{line_scope, PoLine};

/// A line lands in [`line_scope`], and a line whose price a movement sets lands
/// at its approved price.
#[worth_query_decl::gate(
    name = "workshop.approved_prices",
    on = PoLine,
    scope = changed,
    reasons("wrong_scope", "unapproved_price")
)]
pub fn approved_prices(landing: &Landing, lines: ScopeRows<'_, PoLine>) -> Result<(), Violation> {
    // Taking a landed price back restores one approved before.
    if matches!(landing.movement, RefMove::Revert | RefMove::Rewind) {
        return Ok(());
    }
    for line in lines.iter().filter(|line| line.exists()) {
        if line.scope_key() != line_scope() {
            let refused = Violation::new("a line lands only in the lines' scope");
            return Err(refused.with_reason("wrong_scope"));
        }
        let price = line.get(PoLine::UNIT_PRICE_CENTS)?;
        let was = line.before()?.map(|was| was.get(PoLine::UNIT_PRICE_CENTS));
        let moved = was.transpose()? != Some(price);
        if moved && price != line.get(PoLine::APPROVED_UNIT_PRICE_CENTS)? {
            let refused = Violation::new("a line lands only at the price its buyer approved");
            return Err(refused.with_reason("unapproved_price"));
        }
    }
    Ok(())
}

/// The policy `MAIN` lands under.
#[derive(WorthPolicy)]
#[worth(name = "workshop.price_review", gates(ApprovedPrices))]
pub struct PriceReview;

/// `MAIN`, under [`PriceReview`].
#[derive(WorthBranch)]
#[worth(name = "main", policy = PriceReview)]
pub struct Main;
