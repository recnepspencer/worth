//! Source scope syntax accepts an explicitly expected predecessor relation.
use super::*;

impl StructKeys {
    pub(super) fn read_source_scope(&mut self, meta: &ParseNestedMeta<'_>) -> syn::Result<()> {
        if self.source_scope.is_set() || self.ordered_predecessor.is_set() {
            return Err(meta.error("duplicate source_scope"));
        }
        let syntax = meta.value()?;
        if syntax.peek(syn::Ident) && syntax.peek2(syn::token::Paren) {
            let fork = syntax.fork();
            let name: Ident = fork.parse()?;
            if name == "ordered_predecessor" {
                syntax.parse::<Ident>()?;
                let content;
                syn::parenthesized!(content in syntax);
                let relation = content.parse::<Type>()?;
                if !content.is_empty() {
                    return Err(content.error("ordered_predecessor takes one stored relation type"));
                }
                return self.ordered_predecessor.set(meta, relation);
            }
        }
        self.source_scope.set(meta, syntax.parse()?)
    }
}
