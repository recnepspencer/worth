//! Dependency edges needed to order a feature refresh.
use super::WorthQueryReadDenial;
use std::collections::BTreeSet;
use worth_query_execution::facade::primary_graph::{
    WorthQueryEntityResolutionDenialKind, WorthQueryEntityResolutionRefusalKind,
    WorthQueryFeatureLinks, WorthQuerySessionReadingDenial,
};

/// The features depending directly on one of `sources`.
pub(super) fn consumers_of<Key: Ord + Clone>(
    links: &WorthQueryFeatureLinks<Key>,
    sources: &BTreeSet<Key>,
) -> BTreeSet<Key> {
    links
        .links()
        .filter(|(_, source)| sources.contains(source))
        .map(|(consumer, _)| consumer.clone())
        .collect()
}

/// The consumers that gained or lost a link at one of `edited`, the only
/// features whose links were observed completely both times.
pub(super) fn relinked<Key: Ord + Clone>(
    before: &WorthQueryFeatureLinks<Key>,
    after: &WorthQueryFeatureLinks<Key>,
    edited: &BTreeSet<Key>,
) -> BTreeSet<Key> {
    let at_edited = |links: &WorthQueryFeatureLinks<Key>| -> BTreeSet<(Key, Key)> {
        links
            .links()
            .filter(|(consumer, source)| edited.contains(consumer) || edited.contains(source))
            .map(|(consumer, source)| (consumer.clone(), source.clone()))
            .collect()
    };
    let (before, after) = (at_edited(before), at_edited(after));
    before
        .symmetric_difference(&after)
        .map(|(consumer, _)| consumer.clone())
        .collect()
}

/// An answer, or `None` where its root does not exist.
pub(super) fn present<V, Stopped>(
    read: Result<V, WorthQueryReadDenial<Stopped>>,
) -> Result<Option<V>, WorthQueryReadDenial<Stopped>> {
    use WorthQueryEntityResolutionDenialKind::Refused;
    use WorthQueryEntityResolutionRefusalKind::UnknownEntity;
    match read {
        Err(WorthQueryReadDenial::Reading(WorthQuerySessionReadingDenial::Root(denial)))
            if matches!(denial.kind(), Refused(UnknownEntity)) =>
        {
            Ok(None)
        }
        read => read.map(Some),
    }
}
