use bytes::Bytes;
use http::{header, HeaderMap};

use super::scanner::Scanner;
use crate::protocol::ProblemDetails;

pub(super) fn boundary(headers: &HeaderMap) -> Result<String, ProblemDetails> {
    let mut values = headers.get_all(header::CONTENT_TYPE).iter();
    let value = values
        .next()
        .and_then(|value| value.to_str().ok())
        .filter(|_| values.next().is_none())
        .ok_or_else(ProblemDetails::bad_request)?;
    let (kind, mut params) = parameters(value);
    if !kind.eq_ignore_ascii_case("multipart/form-data") {
        return Err(ProblemDetails::bad_request());
    }
    let mut found = None;
    while let Some((name, value)) = parameter(&mut params)? {
        if name.eq_ignore_ascii_case("boundary") && found.replace(value).is_some() {
            return Err(ProblemDetails::bad_request());
        }
    }
    found
        .filter(|value| {
            (1..=70).contains(&value.len())
                && !value.ends_with(' ')
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"'()+_,-./:=? ".contains(&byte))
        })
        .ok_or_else(ProblemDetails::bad_request)
}

pub(super) struct Part {
    pub(super) name: String,
    pub(super) filename: Option<String>,
}

pub(super) fn part_headers(
    scanner: &mut Scanner<impl FnMut() -> Result<Option<Bytes>, ProblemDetails>>,
    limit: usize,
) -> Result<Part, ProblemDetails> {
    let mut line = Vec::new();
    let mut remaining = limit;
    let mut disposition = None;
    loop {
        scanner.header_line(&mut line, remaining)?;
        remaining -= line.len();
        if line == b"\r\n" {
            break;
        }
        let line = std::str::from_utf8(&line[..line.len() - 2])
            .map_err(|_| ProblemDetails::bad_request())?;
        let (name, value) = line
            .split_once(':')
            .ok_or_else(ProblemDetails::bad_request)?;
        let name = header::HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| ProblemDetails::bad_request())?;
        let value = value.trim_ascii();
        if name == header::CONTENT_DISPOSITION
            && disposition.replace(disposition_part(value)?).is_some()
        {
            return Err(ProblemDetails::bad_request());
        }
    }
    disposition.ok_or_else(ProblemDetails::bad_request)
}

fn disposition_part(value: &str) -> Result<Part, ProblemDetails> {
    let (kind, mut params) = parameters(value);
    if !kind.eq_ignore_ascii_case("form-data") {
        return Err(ProblemDetails::bad_request());
    }
    let mut name = None;
    let mut filename = None;
    while let Some((key, value)) = parameter(&mut params)? {
        let slot = if key.eq_ignore_ascii_case("name") {
            &mut name
        } else if key.eq_ignore_ascii_case("filename") {
            &mut filename
        } else {
            continue;
        };
        if slot.replace(value).is_some() {
            return Err(ProblemDetails::bad_request());
        }
    }
    Ok(Part {
        name: name
            .filter(|name| !name.is_empty())
            .ok_or_else(ProblemDetails::bad_request)?,
        filename,
    })
}

fn parameters(value: &str) -> (&str, &str) {
    let (kind, params) = value.split_once(';').unwrap_or((value, ""));
    (kind.trim_ascii(), params)
}

fn parameter<'a>(params: &mut &'a str) -> Result<Option<(&'a str, String)>, ProblemDetails> {
    if params.trim_ascii().is_empty() {
        return Ok(None);
    }
    let (key, rest) = params
        .split_once('=')
        .ok_or_else(ProblemDetails::bad_request)?;
    let key = key.trim_ascii();
    if !token(key) {
        return Err(ProblemDetails::bad_request());
    }
    let rest = rest.trim_ascii_start();
    let value = match rest.strip_prefix('"') {
        Some(quoted) => {
            let mut value = String::new();
            let mut escaped = false;
            let mut close = None;
            for (index, ch) in quoted.char_indices() {
                if ch.is_control() {
                    return Err(ProblemDetails::bad_request());
                }
                if escaped {
                    value.push(ch);
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    close = Some(index);
                    break;
                } else {
                    value.push(ch);
                }
            }
            let after =
                quoted[close.ok_or_else(ProblemDetails::bad_request)? + 1..].trim_ascii_start();
            *params = if after.is_empty() {
                ""
            } else {
                after
                    .strip_prefix(';')
                    .ok_or_else(ProblemDetails::bad_request)?
            };
            value
        }
        None => {
            let (value, after) = rest.split_once(';').unwrap_or((rest, ""));
            let value = value.trim_ascii();
            if !token(value) {
                return Err(ProblemDetails::bad_request());
            }
            *params = after;
            value.to_owned()
        }
    };
    Ok(Some((key, value)))
}

fn token(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^`_|~".contains(&byte))
}
