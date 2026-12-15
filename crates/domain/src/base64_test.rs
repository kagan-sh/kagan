use super::{decode, decode_url_safe_no_pad, encode, encode_url_safe_no_pad};

#[test]
fn encodes_padding_for_each_remainder() {
    assert_eq!(encode(b""), "");
    assert_eq!(encode(&[0x66]), "Zg==");
    assert_eq!(encode(&[0x66, 0x6f]), "Zm8=");
    assert_eq!(encode(&[0x66, 0x6f, 0x6f]), "Zm9v");
    assert_eq!(encode(&[0x66, 0x6f, 0x6f, 0x62]), "Zm9vYg==");
    assert_eq!(encode(&[0x66, 0x6f, 0x6f, 0x62, 0x61]), "Zm9vYmE=");
    assert_eq!(encode(&[0x66, 0x6f, 0x6f, 0x62, 0x61, 0x72]), "Zm9vYmFy");
}

#[test]
fn round_trips_all_single_bytes_and_a_long_blob() {
    for byte in 0..=255u8 {
        let encoded = encode(&[byte]);
        assert_eq!(decode(&encoded), Ok(vec![byte]), "{byte}");
    }
    let blob: Vec<u8> = (0..1024).map(|i| u8::try_from(i % 251).unwrap()).collect();
    assert_eq!(decode(&encode(&blob)), Ok(blob));
}

#[test]
fn url_safe_is_unpadded_and_round_trips() {
    let bytes = [0xfb, 0xff, 0xfe];
    assert_eq!(encode(&bytes), "+//+");
    assert_eq!(encode_url_safe_no_pad(&bytes), "-__-");
    assert_eq!(decode_url_safe_no_pad("-__-"), Ok(bytes.to_vec()));
    let blob: Vec<u8> = (0..1000).map(|i| u8::try_from(i % 251).unwrap()).collect();
    let text = encode_url_safe_no_pad(&blob);
    assert!(!text.contains('='));
    assert_eq!(decode_url_safe_no_pad(&text), Ok(blob));
}

#[test]
fn rejects_invalid_characters_padding_and_lengths() {
    assert!(decode("Zm9v!").is_err());
    assert!(decode("Zm9").is_err());
    assert!(decode("Zg=").is_err());
    assert!(decode("Zg====").is_err());
    assert!(decode("Zm=8").is_err());
    assert!(decode("Zg==Zg==").is_err());
    assert!(decode("Zh==").is_err());
    assert!(decode("Zm9").is_err());
    assert!(decode_url_safe_no_pad("Zg==").is_err());
    assert!(decode_url_safe_no_pad("+//+").is_err());
    assert!(decode_url_safe_no_pad("Z").is_err());
    assert!(decode("=").is_err());
}
