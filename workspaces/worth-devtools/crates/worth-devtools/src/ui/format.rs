//! Human-readable formatting helpers for bytes, session expiry, and IDs.

/// Formats a byte count cleanly (`1.49 MB`, `500.4 KB`, `57.1 KB`, `512 B`).
pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if b < MB {
        format!("{:.1} KB", b / KB)
    } else if b < GB {
        format!("{:.2} MB", b / MB)
    } else {
        format!("{:.2} GB", b / GB)
    }
}

/// Formats seconds into a compact human-readable duration (`59m 56s`, `1h 00m`, `42s`).
pub fn format_duration(secs: u64) -> String {
    if secs >= 3600 {
        let hours = secs / 3600;
        let mins = (secs % 3600) / 60;
        format!("{hours}h {mins:02}m")
    } else if secs >= 60 {
        let mins = secs / 60;
        let rem = secs % 60;
        format!("{mins}m {rem:02}s")
    } else {
        format!("{secs}s")
    }
}

/// Returns up to `max` characters of `text` with `…` appended when truncated.
pub fn short_prefix(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::{format_bytes, format_duration, short_prefix};

    #[test]
    fn formats_bytes_and_durations_human_readably() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(58_472), "57.1 KB");
        assert_eq!(format_bytes(512_368), "500.4 KB");
        assert_eq!(format_bytes(1_566_900), "1.49 MB");
        assert_eq!(format_duration(42), "42s");
        assert_eq!(format_duration(3596), "59m 56s");
        assert_eq!(format_duration(3600), "1h 00m");
        assert_eq!(short_prefix("abe08e6a23baef3e8", 8), "abe08e6a…");
        assert_eq!(short_prefix("short", 8), "short");
    }
}
