//! `MAIN`'s price gate: a line lands on `MAIN` only at the price its buyer
//! approved, by commit, merge or fast-forward alike. A line's approval is
//! set once when its buyer drafts it, by [`DraftOrder`](crate::DraftOrder)
//! and only from a grant to write [`LINES`](crate::LINES), which the sync
//! plugin never holds. From then on only
//! [`AcceptPrice`](crate::AcceptPrice) writes it, spending a fresh WebAuthn
//! step-up. So no ERP plugin, intake, lander or bare
//! [`RevisePrice`](crate::RevisePrice) lands a price the buyer did not
//! stand behind.
use worth_query_decl::{
    BranchGateDecl, BranchPolicyDecl, Landing, LandingMove, Scope, ScopeRows, Violation,
    WorthBranch, WorthBranchPolicy, WorthGate,
};

use crate::program::PoLine;

/// A line whose price a movement sets lands at its approved price.
pub struct ApprovedPrices;

impl WorthGate for ApprovedPrices {
    const NAME: &'static str = "workshop.approved_prices";
    const REASONS: &'static [&'static str] = &["unapproved_price"];
    type Entity = PoLine;

    fn prepare_scope(_: &Landing) -> Scope<PoLine> {
        Scope::changed()
    }

    fn check(
        landing: &Landing,
        _: &Scope<PoLine>,
        lines: ScopeRows<'_, PoLine>,
    ) -> Result<(), Violation> {
        // Taking a landed price back restores one approved before.
        if matches!(landing.movement, LandingMove::Revert | LandingMove::Rewind) {
            return Ok(());
        }
        for line in lines.iter().filter(|line| line.exists()) {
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
}

const APPROVED_PRICES: BranchGateDecl = BranchGateDecl::of::<ApprovedPrices>();

/// The policy `MAIN` lands under.
pub struct PriceReview;

impl WorthBranchPolicy for PriceReview {
    const POLICY: BranchPolicyDecl =
        BranchPolicyDecl::new("workshop.price_review", &[APPROVED_PRICES], &[]);
}

/// `MAIN`, under [`PriceReview`].
#[derive(WorthBranch)]
#[worth(branch = "main", policy = PriceReview)]
pub struct Main;
