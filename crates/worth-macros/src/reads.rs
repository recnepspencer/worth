//! Emit both the type-level table and its executable manifest.
use crate::{attr::Attrs, program};
use proc_macro2::TokenStream;
use quote::quote;
use syn::{DeriveInput, Ident, Result};

pub(crate) fn derive(input: DeriveInput) -> Result<TokenStream> {
    let ident = &input.ident;
    let mut attrs = Attrs::parse(&input.attrs, ident.span())?;
    if !crate::fields::named_fields(&input, "read set")?.is_empty() {
        return Err(syn::Error::new(ident.span(), "a read set is a unit struct"));
    }
    let mut set = Permissions::default();
    set.parse(&mut attrs)?;
    attrs.finish("field, index, relation, output, linked and naming inputs")?;
    if set.reads.is_empty() && set.checks.is_empty() {
        return Err(syn::Error::new(
            ident.span(),
            "a read set declares one or more inputs",
        ));
    }
    set.emit(ident)
}

#[derive(Default)]
pub(crate) struct Permissions {
    pub(crate) subject: Option<syn::Path>,
    witnessed: bool,
    fields: Vec<TokenStream>,
    includes: Vec<syn::Path>,
    presence: std::collections::BTreeSet<String>,
    earlier_presence: std::collections::BTreeSet<String>,
    slots: Vec<TokenStream>,
    checks: TokenStream,
    reads: Vec<TokenStream>,
}

impl Permissions {
    pub(crate) fn push(&mut self, slot: TokenStream, read: TokenStream) {
        self.slots
            .push(quote!(::worth_query_decl::__macro::ReadSlot<#slot>));
        self.reads.push(read);
    }
    pub(crate) fn emit(self, ident: &Ident) -> Result<TokenStream> {
        let positions = self
            .slots
            .iter()
            .enumerate()
            .map(|(i, slot)| {
                let position = program::position(i);
                quote! {impl ::worth_query_decl::__macro::ReadAt<#slot> for #ident { type At = #position; }}
            })
            .collect::<TokenStream>();
        let table = program::table(self.slots, ident.span())?;
        let fields = self.fields;
        let includes = self.includes;
        let reads = self.reads;
        let checks = self.checks;
        let fields_const = if includes.is_empty() {
            quote!(&[#(#fields),*])
        } else {
            quote!({
                const __DIRECT: &'static [::worth_query_decl::lowering::FieldId] = &[#(#fields),*];
                const __INC: &'static [&'static [::worth_query_decl::lowering::FieldId]] = &[
                    #(<#includes as ::worth_query_decl::lowering::WorthReadSet>::FIELDS),*
                ];
                const __N: usize = ::worth_query_decl::__macro::count_read_fields(__DIRECT, __INC);
                const __ALL: [::worth_query_decl::lowering::FieldId; __N] =
                    ::worth_query_decl::__macro::collect_read_fields::<__N>(__DIRECT, __INC);
                &__ALL
            })
        };
        Ok(quote! {
            const _: () = { let _ = <#ident as ::worth_query_decl::lowering::WorthReadSet>::READS; };
            #checks
            #positions
            impl ::worth_query_decl::lowering::WorthReadSet for #ident {
                type Permissions = #table;
                const FIELDS: &'static [::worth_query_decl::lowering::FieldId] = #fields_const;
                const READS: &'static [::worth_query_decl::lowering::Read] = &[#(#reads),*];
            }
        })
    }
}

impl Permissions {
    pub(crate) fn permission(&mut self, slot: TokenStream) {
        self.slots
            .push(quote!(::worth_query_decl::__macro::ReadSlot<#slot>));
    }
    pub(crate) fn witnessed() -> Self {
        Self {
            witnessed: true,
            ..Self::default()
        }
    }
    pub(crate) fn field(&mut self, field: &syn::Path, kind: u8) {
        let mut row = field.clone();
        row.segments.pop();
        row.segments.pop_punct();
        if row.segments.is_empty() {
            self.checks
                .extend(quote!(const _: () = #field::__require_field();));
            return;
        }
        if kind == 0 {
            self.fields.push(quote!(#field.id()));
            if !self.witnessed && self.presence.insert(quote!(#row).to_string()) {
                self.permission(quote!(#row,19));
            }
        }
        if kind == 8 && self.earlier_presence.insert(quote!(#row).to_string()) {
            self.permission(quote!(#row,20));
        }
        let read = match kind {
            1 => quote!(Evaluates),
            8 => quote!(Earlier),
            11 => quote!(Departing),
            _ => quote!(Field),
        };
        let settled = self.subject.is_some();
        if let Some(subject) = &self.subject {
            let l = quote!(::worth_query_decl::lowering);
            self.checks.extend(quote! {
                const _: () = {
                    let subject = <<#subject as #l::WorthSubject>::Input as #l::WorthEntity>::ENTITY;
                    let input = <#row as #l::WorthEntity>::ENTITY;
                    ::core::assert!(subject.shares_disclosure_class(&input),
                        "settled field outside disclosure class: declare a linked public projection");
                };
            });
        }
        let evaluates = kind == 1;
        let slot = crate::fields::field_slot(field);
        self.push(
            quote!(#row,#kind,#slot),
            quote!(::worth_query_decl::lowering::Read::#read(
                ::worth_query_decl::lowering::FieldRef::<#row,_,_>::__producer_id(#field,#settled,#evaluates)
            )),
        );
    }

    /// Every `linked(Relation, Target::FIELD)` of a settled pair or path,
    /// granted here and returned as its declared input.
    pub(crate) fn linked_fields(&mut self, attrs: &mut Attrs) -> Result<Vec<TokenStream>> {
        let mut linked = Vec::new();
        for entry in attrs.take_all("linked") {
            let args = entry.names()?;
            let [relation, field] = args.as_slice() else {
                return Err(syn::Error::new(
                    entry.span(),
                    "write linked(Relation, Target::FIELD)",
                ));
            };
            let field_slot = crate::fields::field_slot(field);
            let link = quote!(::worth_query_decl::lowering::ProducerDecl::linked_field::<#relation, _, _>(#field));
            self.push(
                quote!((#relation,),7,#field_slot),
                quote!(::worth_query_decl::lowering::Read::Linked(&#link)),
            );
            linked.push(link);
        }
        Ok(linked)
    }

    pub(crate) fn parse(&mut self, attrs: &mut Attrs) -> Result<()> {
        let mut departing = std::collections::BTreeSet::new();
        for (key, kind) in [
            ("reads", 0u8),
            ("evaluates", 1),
            ("reads_earlier", 8),
            ("departing", 11),
        ] {
            for entry in attrs.take_all(key) {
                for field in entry.names()? {
                    self.field(&field, kind);
                    if kind == 11 {
                        let mut row = field;
                        row.segments.pop();
                        row.segments.pop_punct();
                        if departing.insert(quote!(#row).to_string()) {
                            self.permission(quote!(#row,18));
                        }
                    }
                }
            }
        }
        for (key, kind) in [
            ("outgoing", 2u8),
            ("incoming", 3),
            ("uses", 4),
            ("probes", 5),
            ("names", 6),
            ("uses_earlier", 9),
            ("probes_earlier", 10),
            ("predecessor", 12),
            ("disputes", 13),
            ("reaches", 14),
            ("includes", 15),
            ("reductions", 21),
            ("folds", 22),
        ] {
            for t in attrs.optional_names(key)? {
                let d = quote!(::worth_query_decl);
                let l = quote!(::worth_query_decl::lowering);
                let r = quote!(<#t as #l::WorthRelation>::RELATION);
                let i = quote!(<#t as #l::WorthIndex>::INDEX);
                let output = quote!(#l::ProducerRef::of::<#t>(), <<<#t as #l::SettledProducer>::Subject as #l::WorthSubject>::Input as #l::WorthRow>::ROW_NAME);
                let read = match kind {
                    2 => quote!(Outgoing(&#r)),
                    3 => quote!(Incoming(&#r)),
                    4 => {
                        self.push(
                            quote!(#t,#kind),
                            quote!({
                                use #d::__macro::__UsedQuestion as _;
                                #d::__macro::__Used::<#t>::READ
                            }),
                        );
                        continue;
                    }
                    5 => quote!(Probes(&#i)),
                    6 => quote!(Names(&<#t as #l::WorthNamingScheme>::SCHEME)),
                    9 => quote!(UsesEarlier(#output)),
                    10 => quote!(ProbesEarlier(&#i)),
                    12 => quote!(Predecessor(&#r)),
                    13 => quote!(Disputes(&#r)),
                    14 => quote!(Reaches(&<#t as #l::WorthReach>::REACH)),
                    21 => quote!(Reduces(&#l::ReductionDecl::of::<#t>())),
                    22 => quote!(Folds(<#t as #l::WorthFold>::FOLD.name())),
                    _ => {
                        self.includes.push(t.clone());
                        quote!(Includes(<#t as #l::WorthReadSet>::READS))
                    }
                };
                self.push(quote!(#t,#kind), quote!(#l::Read::#read));
            }
        }
        for key in ["linked", "linked_keyed"] {
            for entry in attrs.take_all(key) {
                let args = entry.names()?;
                let field_slot = args.last().map(crate::fields::field_slot);
                let (slot,link) = match (key,args.as_slice()) {
                    ("linked",[r,f]) => (quote!((#r,), 7,#field_slot),quote!(linked_field::<#r,_,_>(#f))),
                    ("linked",[r,b,f]) => (quote!((#r,#b),7,#field_slot),quote!(linked_through::<#r,#b,_,_>(#f))),
                    ("linked_keyed",[r,f]) => {
                        let mut row=f.clone();row.segments.pop();row.segments.pop_punct();
                        (quote!((#r,#row,()),7,#field_slot),quote!(linked_keyed::<#r,_,_,_>(#f)))
                    },
                    _=>return Err(syn::Error::new(entry.span(),"declare linked(Relation, Target::FIELD) or linked(Relation, Back, Source::FIELD)")),
                };
                self.push(slot,quote!(::worth_query_decl::lowering::Read::Linked(&::worth_query_decl::lowering::ProducerDecl::#link)));
            }
        }
        Ok(())
    }
}
