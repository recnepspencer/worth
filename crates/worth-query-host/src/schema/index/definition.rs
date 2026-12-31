use super::*;

/// Physical slots already bind projections, extractors and units. They lose
/// logical names, shared leading keys and distinctions like u32 versus u64
/// that map to the same stored value kind.
pub(super) fn bind_definition(
    hash: Derivation,
    index: &Declared,
    layout: &EntityLayout,
) -> Result<Derivation, Error> {
    // Declared names are nonempty. An empty frame identifies a shared
    // unique probe whose identity is the entity and ordered fields below.
    let hash = hash
        .framed(index.declared_name().unwrap_or_default().as_bytes())
        .framed(index.on().as_bytes());
    let bind = |mut hash: Derivation, keys: &[u16]| {
        hash = hash.u64(usize_to_u64(keys.len()));
        for &key in keys {
            let field = layout
                .fields
                .get(usize::from(key))
                .ok_or(Error::Undeclared { name: index.name() })?;
            hash = hash
                .framed(field.name().as_bytes())
                .u64(field.identity().identity_tag());
        }
        Ok(hash)
    };
    match index.kind() {
        IndexKind::Ordered { fields } => bind(hash.fixed(&[0]), fields),
        IndexKind::Spatial {
            field,
            partition: None,
        } => bind(hash.fixed(&[1]), &[field]),
        IndexKind::Spatial {
            field,
            partition: Some(key),
        } => bind(hash.fixed(&[1]), &[field, key]),
        IndexKind::Bm25 { fields, rank, .. } => {
            let hash = bind(hash.fixed(&[2]), fields)?;
            match rank {
                RankOrder::Relevance => Ok(hash.fixed(&[0])),
                RankOrder::RelevanceThen { field } => bind(hash.fixed(&[1]), &[field]),
            }
        }
        IndexKind::Interval { start, end } => bind(hash.fixed(&[3]), &[start, end]),
        IndexKind::Postings { field, .. } => bind(hash.fixed(&[4]), &[field]),
        IndexKind::Each { field, .. } => bind(hash.fixed(&[5]), &[field]),
    }
}

/// A derived aspect discloses no more than its strictest source field; a
/// secret never feeds an index.
pub(super) fn derived_policy(
    index: &Declared,
    layout: &EntityLayout,
    fields: &[usize],
) -> Result<FieldPolicy, Error> {
    let policies = (fields.iter())
        .filter_map(|field| layout.fields.get(*field))
        .map(|field| field.shape().policy());
    FieldPolicy::fed(policies).ok_or_else(|| {
        Error::unsupported(
            index.name(),
            "a secret field, or fields gated differently, never feed an index",
        )
    })
}

/// The relational extractor posting each element of a stored collection.
pub(super) fn elements(index: &'static str, keys: ElementKeys) -> Extractor {
    Extractor::new(move |input| match input.fields().first() {
        Some(value) => keys
            .keys(value)
            .map_err(|_| worth_relational::Error::IndexSource { index }),
        None => Ok(Vec::new()),
    })
}

/// The relational extractor running a declared one over the stored text,
/// bytes or blob of the derived aspect.
pub(super) fn extracting(index: &'static str, extractor: ExtractorDecl) -> Extractor {
    Extractor::new(move |input| {
        let content = match input.fields().first() {
            Some(Value::Text(text)) => text.as_bytes().to_vec(),
            Some(Value::Bytes(bytes)) => bytes.as_bytes().to_vec(),
            Some(Value::Blob(blob)) => input.blob(blob)?,
            _ => return Ok(Vec::new()),
        };
        extractor
            .extract(&content)
            .map_err(|_| worth_relational::Error::IndexSource { index })
    })
    .with_binding(extractor.binding())
}
