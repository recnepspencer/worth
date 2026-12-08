use std::ops::Range;

use http::{header, HeaderMap};

pub(super) enum Selection {
    Full,
    Partial(Range<u64>),
    NotModified,
    Unsatisfiable,
}

pub(super) fn select(headers: &HeaderMap, etag: &str, length: u64) -> Selection {
    if none_match(headers, etag.as_bytes()) {
        return Selection::NotModified;
    }
    if headers.contains_key(header::IF_RANGE)
        && !single(headers, header::IF_RANGE).is_some_and(|value| value == etag)
    {
        return Selection::Full;
    }
    let Some((unit, range)) =
        single(headers, header::RANGE).and_then(|value| value.split_once('='))
    else {
        return Selection::Full;
    };
    if !unit.eq_ignore_ascii_case("bytes") {
        return Selection::Full;
    }
    match range.trim_ascii().split_once('-') {
        Some(("", suffix)) => match decimal(suffix) {
            Some(suffix) if suffix > 0 && length > 0 => {
                Selection::Partial(length.saturating_sub(suffix)..length)
            }
            Some(_) => Selection::Unsatisfiable,
            None => Selection::Full,
        },
        Some((start, "")) => interval(length, decimal(start), Some(u64::MAX)),
        Some((start, end)) => interval(length, decimal(start), decimal(end)),
        None => Selection::Full,
    }
}

fn interval(length: u64, start: Option<u64>, end: Option<u64>) -> Selection {
    match (start, end) {
        (Some(start), Some(end)) if end >= start => {
            if start >= length {
                Selection::Unsatisfiable
            } else {
                Selection::Partial(start..length.min(end.saturating_add(1)))
            }
        }
        _ => Selection::Full,
    }
}

fn single(headers: &HeaderMap, name: header::HeaderName) -> Option<&str> {
    let mut values = headers.get_all(name).iter();
    let first = values.next()?.to_str().ok()?;
    values.next().is_none().then_some(first.trim_ascii())
}

// A valid numeral larger than u64 is still greater than any blob length.
fn decimal(value: &str) -> Option<u64> {
    if value.is_empty() {
        return None;
    }
    value.bytes().try_fold(0u64, |number, byte| {
        byte.is_ascii_digit().then(|| {
            number
                .saturating_mul(10)
                .saturating_add(u64::from(byte - b'0'))
        })
    })
}

fn none_match(headers: &HeaderMap, etag: &[u8]) -> bool {
    let mut matched = false;
    let values = headers.get_all(header::IF_NONE_MATCH);
    let mut all = values.iter().peekable();
    while let Some(value) = all.next() {
        let mut rest = value.as_bytes().trim_ascii();
        if rest == b"*" {
            return !matched && all.peek().is_none() && values.iter().count() == 1;
        }
        while !rest.is_empty() {
            if let Some(after) = rest.strip_prefix(b",") {
                rest = after.trim_ascii_start();
                continue;
            }
            let tag = rest.strip_prefix(b"W/").unwrap_or(rest);
            let Some(opaque) = tag.strip_prefix(b"\"") else {
                return false;
            };
            let Some(end) = opaque.iter().position(|&byte| byte == b'"') else {
                return false;
            };
            if !opaque[..end]
                .iter()
                .all(|&byte| byte == 0x21 || (0x23..=0x7e).contains(&byte) || byte >= 0x80)
            {
                return false;
            }
            matched |= &tag[..end + 2] == etag;
            let after = tag[end + 2..].trim_ascii_start();
            if after.is_empty() {
                break;
            }
            let Some(next) = after.strip_prefix(b",") else {
                return false;
            };
            rest = next.trim_ascii_start();
        }
    }
    matched
}
