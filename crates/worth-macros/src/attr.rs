//! The one `#[worth(...)]` attribute grammar every derive reads.
//!
//! An attribute is a list of entries: `flag`, `key = "text"`, `key = 3`,
//! `key = 0.5`,
//! `key = Path`, `key = [A, B]` or `key(entry, ...)`. Each derive takes the
//! keys it knows; any key left over is refused with the keys it accepts.

use proc_macro2::Span;
use syn::meta::ParseNestedMeta;
use syn::spanned::Spanned;
use syn::{
    bracketed, parenthesized, Attribute, Error, LitFloat, LitInt, LitStr, Path, Result, Token,
};

pub(crate) enum Value {
    Flag,
    Str(LitStr),
    Int(LitInt),
    Float(LitFloat),
    Path(Path),
    Paths(Vec<Path>),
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
            | Value::Paths(_)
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

    /// Accept a grouped declaration such as `action(name = "...", quorum = Q)`.
    pub(crate) fn expand_named(&mut self, key: &str) -> Result<()> {
        let Some(entry) = self.take(key)? else {
            return Ok(());
        };
        let Value::List(entries) = entry.value else {
            self.entries.push(entry);
            return Ok(());
        };
        for mut inner in entries {
            if inner.path.is_ident("name") {
                inner.path = entry.path.clone();
            }
            self.entries.push(inner);
        }
        Ok(())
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

    /// A grouped declaration such as `query(name = "...", from = Row)`.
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
    pub(crate) fn name(&mut self, key: &str, example: &str) -> Result<String> {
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
            Some(entry) => Err(Error::new(
                entry.span(),
                format!(
                    "unknown key `{}`; this derive accepts: {accepted}",
                    entry.key()
                ),
            )),
        }
    }
}

fn entry(meta: &ParseNestedMeta<'_>) -> Result<Entry> {
    let path = meta.path.clone();
    let value = if meta.input.peek(Token![=]) {
        let input = meta.value()?;
        if input.peek(LitStr) {
            Value::Str(input.parse()?)
        } else if input.peek(LitInt) {
            Value::Int(input.parse()?)
        } else if input.peek(LitFloat) {
            Value::Float(input.parse()?)
        } else if input.peek(syn::token::Bracket) {
            let content;
            bracketed!(content in input);
            let paths = content.parse_terminated(Path::parse_mod_style, Token![,])?;
            Value::Paths(paths.into_iter().collect())
        } else {
            let value: Path = input.parse()?;
            if path.is_ident("on_broken")
                && value.is_ident("block")
                && input.peek(syn::token::Paren)
            {
                let content;
                parenthesized!(content in input);
                let gate = content.parse()?;
                if !content.is_empty() {
                    return Err(content.error("expected block(Gate)"));
                }
                Value::List(vec![Entry {
                    path: gate,
                    value: Value::Flag,
                }])
            } else if path.is_ident("footprint")
                && value.is_ident("global")
                && input.peek(syn::token::Paren)
            {
                let reason;
                parenthesized!(reason in input);
                let text: LitStr = reason.parse()?;
                if !reason.is_empty() || text.value().trim().is_empty() {
                    return Err(Error::new(
                        text.span(),
                        "global footprint requires one non-empty reason",
                    ));
                }
                Value::GlobalBarrier(text)
            } else {
                Value::Path(value)
            }
        }
    } else if meta.input.peek(syn::token::Paren) {
        if ["reads", "reads_earlier", "evaluates", "departing"]
            .iter()
            .any(|k| path.is_ident(k))
        {
            let content;
            parenthesized!(content in meta.input);
            let mut fields = Vec::new();
            while !content.is_empty() {
                let mut owner = Path::from(content.parse::<syn::Ident>()?);
                let mut grouped = false;
                while content.peek(Token![::]) {
                    content.parse::<Token![::]>()?;
                    if content.peek(syn::token::Brace) {
                        grouped = true;
                        let group;
                        syn::braced!(group in content);
                        for ident in
                            group.parse_terminated(|i| i.parse::<syn::Ident>(), Token![,])?
                        {
                            let mut field = owner.clone();
                            field.segments.push(ident.into());
                            fields.push(Entry {
                                path: field,
                                value: Value::Flag,
                            });
                        }
                        break;
                    }
                    owner.segments.push(content.parse::<syn::Ident>()?.into());
                }
                if !content.is_empty() {
                    content.parse::<Token![,]>()?;
                }
                if !grouped {
                    fields.push(Entry {
                        path: owner,
                        value: Value::Flag,
                    });
                }
            }
            return Ok(Entry {
                path,
                value: Value::List(fields),
            });
        }
        if path.is_ident("on_broken") {
            return Err(meta.error("expected on_broken = ask | block(Gate) | clear"));
        }
        let probe = meta.input.fork();
        let content;
        parenthesized!(content in probe);
        if path.is_ident("groups") {
            let body;
            parenthesized!(body in meta.input);
            let row = body.parse()?;
            let by: syn::Ident = body.parse()?;
            if by != "by" {
                return Err(Error::new(
                    by.span(),
                    "expected groups(Row by (Row::FIELD, ...))",
                ));
            }
            let keys;
            parenthesized!(keys in body);
            let fields = keys.parse_terminated(Path::parse_mod_style, Token![,])?;
            if !body.is_empty() || !(1..=4).contains(&fields.len()) {
                return Err(body.error("expected one to four group fields"));
            }
            return Ok(Entry {
                path,
                value: Value::Paths(std::iter::once(row).chain(fields).collect()),
            });
        }
        if path.is_ident("spatial") && content.peek2(Token![;]) {
            let content;
            parenthesized!(content in meta.input);
            let key = content.parse()?;
            content.parse::<Token![;]>()?;
            let area = content.parse()?;
            if !content.is_empty() {
                return Err(content.error("expected spatial(partition; area)"));
            }
            return Ok(Entry {
                path,
                value: Value::Partitioned(key, area),
            });
        }
        let mut entries = Vec::new();
        // An empty `key()` parses as an empty list, so the derive that reads
        // the key refuses it with its own fix instead of a parser error.
        if content.is_empty() {
            let _empty;
            parenthesized!(_empty in meta.input);
        } else {
            meta.parse_nested_meta(|inner| {
                entries.push(entry(&inner)?);
                Ok(())
            })?;
        }
        Value::List(entries)
    } else {
        Value::Flag
    };
    Ok(Entry { path, value })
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
