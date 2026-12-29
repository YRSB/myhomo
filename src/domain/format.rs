//! 界面与统计共用的字节量、速率与计数格式化。

/// A throughput in bytes per second, as "1.2 MB/s".
pub fn format_speed(bytes_per_sec: f64) -> String {
    format!("{}/s", format_amount(bytes_per_sec))
}

/// An amount of bytes split into its figure and unit, for a figure set large
/// beside a small unit.
pub fn split_bytes(bytes: u64) -> (String, &'static str) {
    split_amount(bytes as f64)
}

/// An amount of bytes as "1.2 MB".
pub fn bytes_text(bytes: u64) -> String {
    let (value, unit) = split_bytes(bytes);
    format!("{value} {unit}")
}

/// A throughput split into its figure and unit ("MB/s").
pub fn split_speed(bytes_per_sec: f64) -> (String, String) {
    let (value, unit) = split_amount(bytes_per_sec);
    (value, format!("{unit}/s"))
}

const BYTE_UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];

fn split_amount(bytes: f64) -> (String, &'static str) {
    let mut value = bytes;
    let mut unit = 0usize;
    while value >= 1024.0 && unit < BYTE_UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    let text = if unit == 0 {
        format!("{value:.0}")
    } else {
        format!("{value:.1}")
    };
    (text, BYTE_UNITS[unit])
}

fn format_amount(bytes: f64) -> String {
    let (value, unit) = split_amount(bytes);
    format!("{value} {unit}")
}

/// Groups a count in threes with commas, as "68,312".
pub fn thousands(count: u64) -> String {
    let digits = count.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    // The glob import of `gpui` shadows the built-in `#[test]`.
    use core::prelude::v1::test;

    #[test]
    fn byte_and_speed_formatting_contract() {
        assert_eq!(split_bytes(0), ("0".to_string(), "B"));
        assert_eq!(split_bytes(1023), ("1023".to_string(), "B"));
        assert_eq!(split_bytes(1024), ("1.0".to_string(), "KB"));
        assert_eq!(split_bytes(1536), ("1.5".to_string(), "KB"));
        assert_eq!(split_bytes(3 * 1024u64.pow(4)), ("3.0".to_string(), "TB"));
        assert_eq!(format_speed(1024.0), "1.0 KB/s");
        assert_eq!(
            split_speed(1_048_576.0),
            ("1.0".to_string(), "MB/s".to_string())
        );
        assert_eq!(format_amount(0.0), "0 B");
        assert_eq!(format_amount(1536.0), "1.5 KB");
    }

    #[test]
    fn bytes_text_joins_figure_and_unit() {
        assert_eq!(bytes_text(0), "0 B");
        assert_eq!(bytes_text(1536), "1.5 KB");
    }

    #[test]
    fn thousands_groups_digits() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(68_312), "68,312");
        assert_eq!(thousands(1_234_567), "1,234,567");
    }
}
