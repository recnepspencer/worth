//! The shared readers and writers of header media types and query targets.
use worth_http::{append_query_param, matches_media_type};

#[test]
fn a_media_type_matches_case_insensitively_whatever_its_parameters() {
    for (value, expected) in [
        ("application/octet-stream", "application/octet-stream"),
        ("Application/Octet-Stream", "application/octet-stream"),
        ("application/json; charset=utf-8", "application/json"),
        (" multipart/form-data ;boundary=x", "multipart/form-data"),
        ("TEXT/EVENT-STREAM;q=1", "text/event-stream"),
    ] {
        assert!(matches_media_type(value, expected), "{value}");
    }
    for (value, expected) in [
        ("application/octet-streams", "application/octet-stream"),
        ("application/json", "application/octet-stream"),
        (
            "text/plain, application/octet-stream",
            "application/octet-stream",
        ),
        ("", "application/octet-stream"),
        ("; application/octet-stream", "application/octet-stream"),
    ] {
        assert!(!matches_media_type(value, expected), "{value}");
    }
}

#[test]
fn a_query_parameter_is_appended_with_the_right_separator_and_encoded() {
    for (url, key, value, expected) in [
        ("/f", "path", "routes/a b.py", "/f?path=routes%2Fa%20b.py"),
        ("/f?x=1", "k", "v", "/f?x=1&k=v"),
        ("/f?", "k", "v", "/f?k=v"),
        ("/f?x=1&", "k", "v", "/f?x=1&k=v"),
        ("/f#top", "k", "&=?#", "/f?k=%26%3D%3F%23#top"),
        (
            "https://idp/a?b=c#d",
            "state",
            "é~-._",
            "https://idp/a?b=c&state=%C3%A9~-._#d",
        ),
        ("/f", "a key", "", "/f?a%20key="),
    ] {
        assert_eq!(
            append_query_param(url, key, value),
            expected,
            "{url} {key} {value}"
        );
    }
}
