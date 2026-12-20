//! `MAIN`'s price gate: a line lands on `MAIN` only in [`line_scope`], and only
//! at the price its buyer approved, by commit, merge or fast-forward alike.
//! A line keyed in any other scope is refused, so a writer of the orders'
//! scope slips none in. The desk exposes a line's approval through two
//! calls alone: [`draft`](crate::PurchaseDesk::draft) sets it as the buyer
//! drafts the line, and [`accept_price`](crate::PurchaseDesk::accept_price)
//! moves it afterwards through [`AcceptPrice`](crate::AcceptPrice),
//! spending a fresh WebAuthn step-up. [`DraftOrder`](crate::DraftOrder)
//! writes a line only for a holder of a [`line_scope`] write grant, which no
//! ERP plugin that commits on `MAIN` holds. So no ERP plugin, intake,
//! lander or bare [`RevisePrice`](crate::RevisePrice) lands a price the
//! buyer did not stand behind.
use worth_query_decl::{
    BranchGateDecl, BranchPolicyDecl, Landing, LandingMove, Scope, ScopeRows, Violation,
    WorthBranch, WorthBranchPolicy, WorthGate,
};

use crate::program::{line_scope, PoLine};

/// A line lands in [`line_scope`], and a line whose price a movement sets lands
/// at its approved price.
pub struct ApprovedPrices;

impl WorthGate for ApprovedPrices {
    const NAME: &'static str = "workshop.approved_prices";
    const REASONS: &'static [&'static str] = &["wrong_scope", "unapproved_price"];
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
