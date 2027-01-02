use super::{format_code, short_device_id, short_fingerprint};

#[test]
fn short_fingerprint_breaks_after_eight_characters() {
    assert_eq!(short_fingerprint("12345678"), "12345678");
    assert_eq!(short_fingerprint("  12345678  "), "12345678");
    assert_eq!(short_fingerprint("123456789"), "1234·5678");
}

#[test]
fn short_device_id_truncates_after_fourteen_characters() {
    assert_eq!(short_device_id("12345678901234"), "12345678901234");
    assert_eq!(short_device_id("  12345678901234 "), "12345678901234");
    assert_eq!(short_device_id("123456789012345"), "123456789…2345");
}

#[test]
fn format_code_splits_only_six_ascii_digits() {
    assert_eq!(format_code(" 123456 \n"), "123 456");
    assert_eq!(format_code("12345"), "12345");
    assert_eq!(format_code("1234567"), "1234567");
    assert_eq!(format_code("12345a"), "12345a");
    assert_eq!(format_code("12 456"), "12 456");
}
