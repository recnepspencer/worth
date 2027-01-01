//! The one `#[worth(...)]` attribute grammar every derive reads.
//!
//! An attribute is a list of entries: `flag`, `key = "text"`, `key = 3`,
//! `key = 0.5`,
//! `key = Path`, `key = [A, B]` or `key(entry, ...)`. Each derive takes the
//! keys it knows; any key left over is refused with the keys it accepts.

use proc_macro2::Span;
mod parse;
use parse::entry;
use syn::spanned::Spanned;
use syn::{Attribute, Error, LitFloat, LitInt, LitStr, Path, Result};

pub(crate) enum Value {
    Flag,
    Str(LitStr),
    Int(LitInt),
    Float(LitFloat),
    Path(Path),
    Call(Path),
    Paths(Vec<Path>),
    Types(Vec<syn::Type>),
    Expr(Box<syn::Expr>),
    Partitioned(Path, Path),
    GlobalBarrier(LitStr),
    List(Vec<Entry>),
}

pub(crate) struct Entry {
    pub(crate) path: Path,
    pub(crate) value: Value,
}

impl Entry {
    pub(crate) fn span(&self) -> Span {
        self.path.span()
    }

    pub(crate) fn key(&self) -> String {
        self.path
            .get_ident()
            .map(ToString::to_string)
            .unwrap_or_default()
    }

    pub(crate) fn str(&self) -> Result<String> {
        let Value::Str(text) = &self.value else {
            return Err(Error::new(
                self.span(),
                format!("write `{} = \"...\"`", self.key()),
            ));
        };
        Ok(text.value())
    }

    pub(crate) fn int<N: std::str::FromStr<Err = std::num::ParseIntError> + std::fmt::Display>(
        &self,
    ) -> Result<N> {
        let Value::Int(number) = &self.value else {
            return Err(Error::new(
                self.span(),
                format!("write `{} = <integer>`", self.key()),
            ));
        };
        number.base10_parse()
    }

    pub(crate) fn float(&self) -> Result<f64> {
        match &self.value {
            Value::Float(number) => number.base10_parse(),
            Value::Int(number) => number.base10_parse(),
            Value::Flag
            | Value::Str(_)
            | Value::Path(_)
            | Value::Call(_)
            | Value::Paths(_)
            | Value::Types(_)
            | Value::Expr(_)
            | Value::GlobalBarrier(_)
            | Value::Partitioned(..)
            | Value::List(_) => Err(Error::new(
                self.span(),
                format!("write `{} = <number>`", self.key()),
            )),
        }
    }

    pub(crate) fn path(&self) -> Result<&Path> {
        let Value::Path(path) = &self.value else {
            return Err(Error::new(
                self.span(),
                format!("write `{} = TypeOrKeyword`", self.key()),
            ));
        };
        Ok(path)
    }

    pub(crate) fn types(&self) -> Result<&[syn::Type]> {
        let Value::Types(types) = &self.value else {
            return Err(Error::new(
                self.span(),
                format!(
                    "write `{} = Type` or `{} = (TypeA, TypeB)`",
                    self.key(),
                    self.key()
                ),
            ));
        };
        Ok(types)
    }

    pub(crate) fn expr(&self) -> Result<&syn::Expr> {
        let Value::Expr(expr) = &self.value else {
            return Err(Error::new(
                self.span(),
                format!("write `{} = <expression>`", self.key()),
            ));
        };
        Ok(expr)
    }

    /// The word of `key = word`, such as `scope = home`.
    pub(crate) fn word(&self) -> Result<String> {
        self.path()?
            .get_ident()
            .map(ToString::to_string)
            .ok_or_else(|| Error::new(self.span(), format!("`{}` takes a single word", self.key())))
    }

    /// The entries of `key(a, b = c)`, written as `shape` in diagnostics.
    /// Every list key declares something, so `key()` is refused rather
    /// than compiled as a silent no-op.
    pub(crate) fn list(&self, shape: &str) -> Result<&[Entry]> {
        let Value::List(entries) = &self.value else {
            return Err(Error::new(self.span(), format!("write `{shape}`")));
        };
        if entries.is_empty() {
            return Err(Error::new(
                self.span(),
                format!(
                    "`{}()` lists nothing; write `{shape}` or remove it",
                    self.key()
                ),
            ));
        }
        Ok(entries)
    }

    /// The names of `key(a, b)`: each entry must be a bare flag.
    pub(crate) fn names(&self) -> Result<Vec<Path>> {
        self.list(&format!("{}(name, ...)", self.key()))?
            .iter()
            .map(|entry| {
                let Value::Flag = entry.value else {
                    return Err(Error::new(entry.span(), "expected a bare name"));
                };
                Ok(entry.path.clone())
            })
            .collect()
    }
}

/// The entries of every `#[worth(...)]` attribute on one item.
pub(crate) struct Attrs {
    entries: Vec<Entry>,
    span: Span,
}

impl Attrs {
    pub(crate) fn parse(attrs: &[Attribute], span: Span) -> Result<Self> {
        let mut entries = Vec::new();
        for attr in attrs.iter().filter(|attr| attr.path().is_ident("worth")) {
            attr.parse_nested_meta(|meta| {
                entries.push(entry(&meta)?);
                Ok(())
            })?;
        }
        Ok(Self { entries, span })
    }

    pub(crate) fn empty(span: Span) -> Self {
        Self {
            entries: Vec::new(),
            span,
        }
    }

    /// The single entry `key = "reason"`, as if the author had written it.
    pub(crate) fn reason(key: &str, reason: &str, span: Span) -> Self {
        Self {
            entries: vec![Entry {
                path: syn::Ident::new(key, span).into(),
                value: Value::Str(LitStr::new(reason, span)),
            }],
            span,
        }
    }

    /// Puts back an entry one step of a derive took for the next to read.
    pub(crate) fn restore(&mut self, entry: Entry) {
        self.entries.push(entry);
    }

    pub(crate) fn span(&self) -> Span {
        self.span
    }

    pub(crate) fn into_entries(self) -> Vec<Entry> {
        self.entries
    }
    pub(crate) fn into_tokens(self) -> proc_macro2::TokenStream {
        use quote::quote;
        fn render(entry: &Entry) -> proc_macro2::TokenStream {
            let path = &entry.path;
            match &entry.value {
                Value::Flag => quote!(#path),
                Value::Str(s) => quote!(#path = #s),
                Value::Int(i) => quote!(#path = #i),
                Value::Float(f) => quote!(#path = #f),
                Value::Path(p) => quote!(#path = #p),
                Value::Call(p) => quote!(#path = #p()),
                Value::Paths(ps) => quote!(#path = [#(#ps),*]),
                Value::Types(ts) => match ts.as_slice() {
                    [first] => quote!(#path = #first),
                    _ => quote!(#path = (#(#ts),*)),
                },
                Value::Expr(e) => quote!(#path = #e),
                Value::Partitioned(a, b) => quote!(#path(#a; #b)),
                Value::GlobalBarrier(s) => quote!(#path = global(#s)),
                Value::List(items) => {
                    let rendered: Vec<_> = items.iter().map(render).collect();
                    quote!(#path(#(#rendered),*))
                }
            }
        }
        let parts: Vec<_> = self.entries.iter().map(render).collect();
        quote!(#(#parts),*)
    }

    /// Removes and returns the single entry `key`, refusing a repeat.
    pub(crate) fn take(&mut self, key: &str) -> Result<Option<Entry>> {
        let mut taken = self.take_all(key).into_iter();
        let first = taken.next();
        if let Some(again) = taken.next() {
            return Err(Error::new(again.span(), format!("`{key}` is given twice")));
        }
        Ok(first)
    }

    pub(crate) fn get(&self, key: &str) -> Result<&Entry> {
        self.entries
            .iter()
            .find(|entry| entry.key() == key)
            .ok_or_else(|| Error::new(self.span, format!("missing {key}")))
    }

    pub(crate) fn has(&self, key: &str) -> bool {
        self.entries.iter().any(|entry| entry.path.is_ident(key))
    }

    pub(crate) fn take_all(&mut self, key: &str) -> Vec<Entry> {
        let (taken, kept) = std::mem::take(&mut self.entries)
            .into_iter()
            .partition(|entry| entry.path.is_ident(key));
        self.entries = kept;
        taken
    }

    pub(crate) fn flag(&mut self, key: &str) -> Result<bool> {
        match self.take(key)? {
            None => Ok(false),
            Some(Entry {
                value: Value::Flag, ..
            }) => Ok(true),
            Some(entry) => Err(Error::new(entry.span(), format!("`{key}` is a bare flag"))),
        }
    }

    /// A nested attribute group.
    pub(crate) fn group(&mut self, key: &str) -> Result<Option<Self>> {
        if !self
            .entries
            .iter()
            .any(|e| e.path.is_ident(key) && matches!(e.value, Value::List(_)))
        {
            return Ok(None);
        }
        let Some(Entry {
            value: Value::List(entries),
            ..
        }) = self.take(key)?
        else {
            return Ok(None);
        };
        Ok(Some(Self {
            entries,
            span: self.span,
        }))
    }

    /// The required `key = "name"`, with `example` in the diagnostic.
    pub(crate) fn name(&mut self, example: &str) -> Result<String> {
        let key = "name";
        match self.take(key)? {
            Some(entry) => entry.str(),
            None => Err(Error::new(
                self.span,
                format!("add #[worth({key} = \"{example}\")]: the name is persisted, so it is explicit and survives Rust renames"),
            )),
        }
    }

    /// The entry `key`, which `what` cannot do without.
    pub(crate) fn required(&mut self, key: &str, what: &str) -> Result<Entry> {
        let span = self.span;
        self.take(key)?
            .ok_or_else(|| Error::new(span, format!("{what} requires `{key}`")))
    }

    pub(crate) fn optional_names(&mut self, key: &str) -> Result<Vec<Path>> {
        let names = self.take(key)?.map(|entry| entry.names()).transpose()?;
        Ok(names.unwrap_or_default())
    }

    pub(crate) fn version(&mut self) -> Result<u16> {
        self.take("version")?.map_or(Ok(1), |entry| entry.int())
    }

    /// Refuses every entry no derive step took.
    pub(crate) fn finish(self, accepted: &str) -> Result<()> {
        match self.entries.first() {
            None => Ok(()),
            Some(entry) => {
                let key = entry.key();
                let nearest = accepted
                    .split(',')
                    .filter_map(|s| s.trim().split([' ', '(', '=']).next())
                    .filter(|s| !s.is_empty())
                    .map(|s| (distance(&key, s), s))
                    .min();
                let message = match nearest {
                    Some((cost, word)) if cost <= 2 && cost * 2 <= key.len() => {
                        format!("unknown option `{key}`. Replace it with `{word}`")
                    }
                    _ => format!("unknown key `{key}`; this derive accepts: {accepted}"),
                };
                Err(Error::new(entry.span(), message))
            }
        }
    }
}

/// Refuses `#[worth(..)]` where a derive reads none, rather than ignoring
/// it silently.
pub(crate) fn refuse_on(attrs: &[Attribute], what: &str) -> Result<()> {
    match attrs.iter().find(|attr| attr.path().is_ident("worth")) {
        Some(attr) => Err(Error::new_spanned(
            attr,
            format!("#[worth(..)] has no meaning on {what}; this derive reads only the type's own #[worth(..)]"),
        )),
        None => Ok(()),
    }
}

/// Only used on the error path, with ASCII attribute spellings.
fn distance(left: &str, right: &str) -> usize {
    let mut costs: Vec<_> = (0..=right.len()).collect();
    for (i, a) in left.bytes().enumerate() {
        let mut diag = i;
        let mut prev = i + 1;
        for (cell, b) in costs.iter_mut().skip(1).zip(right.bytes()) {
            let next = (*cell + 1).min(prev + 1).min(diag + usize::from(a != b));
            diag = *cell;
            *cell = next;
            prev = next;
        }
    }
    costs.last().copied().unwrap_or(left.len())
}
