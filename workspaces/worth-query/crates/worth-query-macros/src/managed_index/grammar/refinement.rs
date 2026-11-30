//! Selects optional callbacks for automatically registered providers.
use super::IndexProviderKind;
use syn::Expr;

/// How an automatically registered provider refines its candidates.
pub(in super::super) enum RefinementSource {
    /// A custom provider implements the refinement; the key is its meaning.
    Provider,
    /// A stock provider takes this row function; the index names its meaning.
    Row(Box<Expr>),
}

pub(super) fn provider_refinement(
    kind: &IndexProviderKind,
    expr: &Expr,
) -> syn::Result<Option<RefinementSource>> {
    match expr {
        Expr::Paren(paren) => return provider_refinement(kind, &paren.expr),
        Expr::Group(group) => return provider_refinement(kind, &group.expr),
        Expr::Path(path)
            if path
                .path
                .segments
                .last()
                .is_some_and(|seg| seg.ident == "None") =>
        {
            return Ok(None);
        }
        Expr::Call(call)
            if matches!(&*call.func, Expr::Path(path)
                if path.path.segments.last().is_some_and(|seg| seg.ident == "Some")) =>
        {
            if matches!(kind, IndexProviderKind::Custom { .. }) {
                return Ok(Some(RefinementSource::Provider));
            }
            return match call.args.first() {
                Some(function @ Expr::Path(_)) if call.args.len() == 1 => {
                    Ok(Some(RefinementSource::Row(Box::new(function.clone()))))
                }
                _ => Err(syn::Error::new_spanned(
                    expr,
                    "a stock managed index kind refines with one row function: `refinement = Some(path::to_fn)`",
                )),
            };
        }
        _ => {}
    }
    Err(syn::Error::new_spanned(
        expr,
        "automatic provider registration requires `refinement = Some(..)` or `refinement = None`",
    ))
}
