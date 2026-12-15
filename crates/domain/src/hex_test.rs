use super::{decode, encode};

#[test]
fn round_trips_every_byte_value() {
    let all: Vec<u8> = (0..=255).collect();
    let text = encode(&all);
    assert_eq!(text.len(), 512);
    assert_eq!(decode(&text), Ok(all));
}

#[test]
fn encodes_lowercase_and_decodes_either_case() {
    assert_eq!(encode(&[0x00, 0x0f, 0xa5, 0xff]), "000fa5ff");
    assert_eq!(decode("000FA5ff"), Ok(vec![0x00, 0x0f, 0xa5, 0xff]));
    assert_eq!(encode(&[]), "");
    assert_eq!(decode(""), Ok(Vec::new()));
}

#[test]
fn rejects_odd_length_and_non_hex_characters() {
    assert!(decode("0").is_err());
    assert!(decode("0g").is_err());
    assert!(decode(" 0").is_err());
    assert!(decode("+0").is_err());
}
