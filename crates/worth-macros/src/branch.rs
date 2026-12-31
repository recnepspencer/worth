//! `#[derive(WorthBranch)]`: the protection branches of one name or prefix
//! are created with.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{DeriveInput, Error, Result};

use crate::attr::Attrs;
use crate::fields::named_fields;

const FLAGS: [&str; 7] = [
    "forbid_direct_writes",
    "require_distinct_approver",
    "forbid_delete",
    "forbid_merge_as_source",
    "forbid_merge_into",
    "forbid_branch_from",
    "share_workspace",
];

const KEYS: &str = "name, prefix, policy = Policy, forbid_direct_writes, require_distinct_approver, forbid_delete, forbid_merge_as_source, forbid_merge_into, forbid_branch_from, share_workspace";

pub(crate) fn derive(input: DeriveInput) -> Result<TokenStream> {
    let mut attrs = Attrs::parse(&input.attrs, input.ident.span())?;
    if !named_fields(&input, "branch rule")?.is_empty() {
        return Err(Error::new(
            input.ident.span(),
            "a branch rule is a unit struct; its protection is its #[worth(..)] flags",
        ));
    }
    let pattern = match (attrs.take("name")?, attrs.take("prefix")?) {
        (Some(exact), None) => {
            let name = exact.str()?;
            quote!(Exact(#name))
        }
        (None, Some(prefix)) => {
            let prefix = prefix.str()?;
            quote!(Prefix(#prefix))
        }
        (Some(_), Some(prefix)) => {
            return Err(Error::new(
                prefix.span(),
                "a rule covers one branch (`name = \"main\"`) or a prefix (`prefix = \"tx/\"`), not both",
            ))
        }
        (None, None) => {
            return Err(Error::new(
                attrs.span(),
                "name the branches the rule covers: `name = \"main\"` or `prefix = \"tx/\"`",
            ))
        }
    };
    let mut protection = quote!(::worth_query_decl::BranchProtection::open());
    let mut any = false;
    for flag in FLAGS {
        if attrs.flag(flag)? {
            let method = format_ident!("{flag}");
            protection.extend(quote!(.#method()));
            any = true;
        }
    }
    let policy = match attrs.take("policy")? {
        Some(entry) => {
            let policy = entry.path()?;
            any = true;
            quote!(.policy(<#policy as ::worth_query_decl::lowering::WorthBranchPolicy>::POLICY.name()))
        }
        None => quote!(),
    };
    attrs.finish(KEYS)?;
    if !any {
        return Err(Error::new(
            input.ident.span(),
            format!(
                "a branch rule declares at least one protection or a `policy = Policy`: {}",
                FLAGS.join(", ")
            ),
        ));
    }
    let ident = &input.ident;
    Ok(quote! {
        impl ::worth_query_decl::lowering::WorthBranch for #ident {
            const RULE: ::worth_query_decl::lowering::BranchRuleDecl = ::worth_query_decl::lowering::BranchRuleDecl::new(
                ::worth_query_decl::lowering::BranchPattern::#pattern,
                #protection,
            )#policy;
        }
    })
}
