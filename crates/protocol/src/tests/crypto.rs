use std::str::FromStr;

use ed25519_dalek::SigningKey;

use crate::{
    ApprovalReceipt, CryptoError, DeviceId, Domain, HostId, PairingUri, SigningKeypair,
    VerifyingPubkey, approval_digests, redeem_payload,
};

fn sample_keypair(seed: u8) -> SigningKeypair {
    SigningKeypair::from_seed([seed; 32])
}

#[test]
fn domain_prefixes_are_distinct_and_null_terminated() {
    let domains = [
        Domain::HostId,
        Domain::NoiseIk,
        Domain::PairRedeem,
        Domain::Approve,
        Domain::TrustStore,
    ];
    let mut seen = std::collections::BTreeSet::new();
    for domain in domains {
        let prefix = domain.prefix();
        assert!(prefix.starts_with(b"kagan.v1."));
        assert_eq!(prefix.last(), Some(&0));
        assert!(seen.insert(prefix));
    }
    assert_eq!(seen.len(), domains.len());
}

#[test]
fn host_and_device_ids_are_checksummed_base32() {
    let keypair = sample_keypair(7);
    let pubkey = keypair.verifying_key();
    let host = pubkey.host_id();
    let device = pubkey.device_id();
    let host_text = host.to_string();
    let device_text = device.to_string();
    assert!(host_text.starts_with("kg1_"));
    assert!(device_text.starts_with("kgd1_"));
    assert_eq!(host_text.len(), 4 + 58);
    assert_eq!(device_text.len(), 5 + 58);
    assert!(
        host_text[4..]
            .bytes()
            .all(|b| b.is_ascii_lowercase() || (b'2'..=b'7').contains(&b))
    );
    assert!(!host_text.contains('='));
    assert_eq!(HostId::from_str(&host_text).unwrap(), host);
    assert_eq!(DeviceId::from_str(&device_text).unwrap(), device);
    assert_eq!(host.as_pubkey_bytes(), pubkey.as_bytes());
    assert_eq!(HostId::from_pubkey_bytes(*pubkey.as_bytes()), host);
    let json = serde_json::to_string(&device).unwrap();
    assert_eq!(json, format!("\"{device_text}\""));
    let parsed: DeviceId = serde_json::from_str(&json).unwrap();
    assert_eq!(parsed, device);
}

#[test]
fn ids_reject_bad_checksum_prefix_and_alphabet() {
    let host_text = sample_keypair(7).verifying_key().host_id().to_string();
    let mut bytes = host_text.clone().into_bytes();
    let last = bytes.len() - 1;
    bytes[last] = if bytes[last] == b'a' { b'b' } else { b'a' };
    let tampered = String::from_utf8(bytes).unwrap();
    assert_eq!(
        HostId::from_str(&tampered).unwrap_err(),
        CryptoError::ChecksumMismatch
    );
    assert_eq!(
        DeviceId::from_str(&host_text).unwrap_err(),
        CryptoError::InvalidDeviceId
    );
    assert_eq!(
        HostId::from_str(&host_text.replacen("kg1_", "kg1_x", 1)).unwrap_err(),
        CryptoError::InvalidBase32
    );
    assert_eq!(
        HostId::from_str("kg1_").unwrap_err(),
        CryptoError::InvalidHostId
    );
    assert_eq!(
        HostId::from_str(&format!("kg1_{}", "a".repeat(57))).unwrap_err(),
        CryptoError::InvalidBase32
    );
    assert!(serde_json::from_str::<HostId>("\"not-an-id\"").is_err());
}

#[test]
fn signing_keypair_roundtrips_seed_and_redacts_debug() {
    let keypair = SigningKeypair::generate();
    let seed = *keypair.seed();
    let restored = SigningKeypair::from_seed(seed);
    assert_eq!(restored.seed(), &seed);
    assert_eq!(restored.verifying_key(), keypair.verifying_key());
    let debug = format!("{keypair:?}");
    assert!(debug.contains("redacted"));
    assert!(!debug.contains(&format!("{seed:?}")));
    assert_ne!(
        SigningKeypair::generate().verifying_key(),
        keypair.verifying_key()
    );
    let expected = SigningKey::from_bytes(&seed);
    assert_eq!(
        keypair.verifying_key().as_bytes(),
        &expected.verifying_key().to_bytes()
    );
    assert_eq!(keypair.x25519_private_bytes(), expected.to_scalar_bytes());
    assert_eq!(
        keypair.verifying_key().x25519_public_bytes().unwrap(),
        expected.verifying_key().to_montgomery().to_bytes()
    );
    let mut invalid_bytes = [0u8; 32];
    invalid_bytes[0] = 2;
    assert_eq!(
        VerifyingPubkey::from_bytes(invalid_bytes)
            .x25519_public_bytes()
            .unwrap_err(),
        CryptoError::InvalidPublicKey
    );
}

#[test]
fn signatures_are_domain_separated_and_strict() {
    let keypair = sample_keypair(1);
    let message = b"approve setup";
    let approve = keypair.sign(Domain::Approve, message);
    let pair = keypair.sign(Domain::PairRedeem, message);
    assert_ne!(approve, pair);
    let public = keypair.verifying_key();
    assert_eq!(
        public.verify_strict(Domain::Approve, message, &approve),
        Ok(())
    );
    assert_eq!(
        public.verify_strict(Domain::PairRedeem, message, &pair),
        Ok(())
    );
    assert_eq!(
        public.verify_strict(Domain::Approve, message, &pair),
        Err(CryptoError::InvalidSignature)
    );
    assert_eq!(
        public.verify_strict(Domain::Approve, b"other", &approve),
        Err(CryptoError::InvalidSignature)
    );
    let mut tampered = approve;
    tampered[0] ^= 1;
    assert_eq!(
        public.verify_strict(Domain::Approve, message, &tampered),
        Err(CryptoError::InvalidSignature)
    );
    let other = sample_keypair(2).verifying_key();
    assert_eq!(
        other.verify_strict(Domain::Approve, message, &approve),
        Err(CryptoError::InvalidSignature)
    );
    let mut invalid_bytes = [0u8; 32];
    invalid_bytes[0] = 2;
    let invalid = VerifyingPubkey::from_bytes(invalid_bytes);
    assert_eq!(
        invalid.verify_strict(Domain::Approve, message, &approve),
        Err(CryptoError::InvalidPublicKey)
    );
    let weak = VerifyingPubkey::from_bytes([0u8; 32]);
    assert_eq!(
        weak.verify_strict(Domain::Approve, message, &approve),
        Err(CryptoError::InvalidPublicKey)
    );
    assert_eq!(
        weak.x25519_public_bytes(),
        Err(CryptoError::InvalidPublicKey)
    );
}

fn sample_receipt(
    device: &SigningKeypair,
    host: &VerifyingPubkey,
    handshake: [u8; 32],
) -> ApprovalReceipt {
    let mut receipt = ApprovalReceipt {
        host_id: host.host_id(),
        handshake_hash: handshake,
        interaction_id: "interaction-1".into(),
        action: "answer".into(),
        thread_id: String::new(),
        prompt_digest: [9u8; 32],
        option_id: "approve".into(),
        fields_digest: [8u8; 32],
        detail_digest: crate::detail_digest(None),
        device_id: DeviceId::from_pubkey_bytes([0u8; 32]),
        signature: String::new(),
    };
    receipt.sign(device);
    receipt
}

#[test]
fn approval_receipts_verify_and_reject_tampering() {
    let host_key = sample_keypair(3).verifying_key();
    let device = sample_keypair(4);
    let device_pub = device.verifying_key();
    let handshake = [11u8; 32];
    let receipt = sample_receipt(&device, &host_key, handshake);
    assert_eq!(&receipt.host_id, &host_key.host_id());
    assert_eq!(&receipt.device_id, &device_pub.device_id());
    assert_eq!(receipt.signature.len(), 128);
    assert!(receipt.signature.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_eq!(
        receipt.verify(&device_pub, &host_key.host_id(), &handshake),
        Ok(())
    );
    assert_eq!(
        receipt.verify(
            &device_pub,
            &sample_keypair(5).verifying_key().host_id(),
            &handshake
        ),
        Err(CryptoError::HostMismatch)
    );
    assert_eq!(
        receipt.verify(&device_pub, &host_key.host_id(), &[12u8; 32]),
        Err(CryptoError::HandshakeMismatch)
    );
    assert_eq!(
        receipt.verify(
            &sample_keypair(6).verifying_key(),
            &host_key.host_id(),
            &handshake
        ),
        Err(CryptoError::DeviceMismatch)
    );
    let mut wrong_signer = receipt.clone();
    wrong_signer.signature = kg_domain::hex::encode(&device.sign(Domain::Approve, b"wrong"));
    assert_eq!(
        wrong_signer.verify(&device_pub, &host_key.host_id(), &handshake),
        Err(CryptoError::InvalidSignature)
    );
    let mut bad_hex = receipt.clone();
    bad_hex.signature = "zz".repeat(64);
    assert_eq!(
        bad_hex.verify(&device_pub, &host_key.host_id(), &handshake),
        Err(CryptoError::InvalidSignatureEncoding)
    );
    let mut short = receipt.clone();
    short.signature = "00".repeat(63);
    assert_eq!(
        short.verify(&device_pub, &host_key.host_id(), &handshake),
        Err(CryptoError::InvalidSignatureEncoding)
    );
    for mutate in [
        |r: &mut ApprovalReceipt| r.interaction_id.push('x'),
        |r: &mut ApprovalReceipt| r.prompt_digest[0] ^= 1,
        |r: &mut ApprovalReceipt| r.option_id.push('x'),
        |r: &mut ApprovalReceipt| r.fields_digest[0] ^= 1,
        |r: &mut ApprovalReceipt| r.detail_digest[0] ^= 1,
        |r: &mut ApprovalReceipt| r.action.push('x'),
        |r: &mut ApprovalReceipt| r.thread_id.push('x'),
    ] {
        let mut changed = receipt.clone();
        mutate(&mut changed);
        assert_eq!(
            changed.verify(&device_pub, &host_key.host_id(), &handshake),
            Err(CryptoError::InvalidSignature)
        );
    }
    let encoded = serde_json::to_string(&receipt).unwrap();
    let decoded: ApprovalReceipt = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded, receipt);
}

#[test]
fn redeem_payload_binds_hash_ticket_key_and_label() {
    let key = sample_keypair(7);
    let id = key.verifying_key().device_id();
    let payload = redeem_payload(&[1; 32], "00ff", &id, "phone");
    let mut expected = vec![1; 32];
    expected.extend_from_slice(id.as_pubkey_bytes());
    expected.extend_from_slice(&4_u32.to_be_bytes());
    expected.extend_from_slice(b"00ff");
    expected.extend_from_slice(b"phone");
    assert_eq!(payload, expected);
    let signature = key.sign(Domain::PairRedeem, &payload);
    assert!(
        key.verifying_key()
            .verify_strict(Domain::PairRedeem, &payload, &signature)
            .is_ok()
    );
    assert_ne!(payload, redeem_payload(&[2; 32], "00ff", &id, "phone"));
    assert_ne!(payload, redeem_payload(&[1; 32], "00fe", &id, "phone"));
    assert_ne!(payload, redeem_payload(&[1; 32], "00ff", &id, "tablet"));
}

#[test]
fn pairing_uri_encodes_and_parses() {
    let host_id = HostId::from_pubkey_bytes([2u8; 32]);
    let uri = PairingUri {
        host_id,
        ticket: "00ff10".into(),
        endpoints: vec!["192.168.1.10:8765".into(), "[::1]:8765".into()],
    };
    let text = uri.encode();
    assert_eq!(
        text,
        format!("kagan://pair?h={host_id}&t=00ff10&e=192.168.1.10:8765,[::1]:8765")
    );
    assert_eq!(PairingUri::parse(&text).unwrap(), uri);
    let empty = PairingUri {
        host_id,
        ticket: "ab".into(),
        endpoints: Vec::new(),
    };
    assert_eq!(PairingUri::parse(&empty.encode()).unwrap(), empty);
    for bad in [
        "http://pair?h=x&t=00&e=a",
        "kagan://pair?h=x&t=00",
        "kagan://pair?h=x&t=00&e=a&x=1",
        "kagan://pair?h=x&t=zz&e=a",
        "kagan://pair?h=x&t=&e=a",
        "kagan://pair?t=00&e=a",
        "kagan://pair?h=x&e=a",
        "kagan://pair?h=x&t=00",
        "kagan://pair?h=x&h=x&t=00&e=a",
        "kagan://pair?h=x&t=00&t=01&e=a",
        "kagan://pair?h=x&t=00&e=a&e=b",
    ] {
        assert!(PairingUri::parse(bad).is_err(), "should reject {bad}");
    }
}

#[test]
fn approval_digests_bind_the_prompt_and_fields_canonically() {
    let empty = std::collections::BTreeMap::new();
    let first = approval_digests("Approve the install?", &empty);
    let same = approval_digests("Approve the install?", &empty);
    assert_eq!(first, same);
    let other_prompt = approval_digests("Approve the removal?", &empty);
    assert_ne!(first.prompt_digest, other_prompt.prompt_digest);
    assert_eq!(first.fields_digest, other_prompt.fields_digest);
    let fields = std::collections::BTreeMap::from([
        ("answer".to_string(), serde_json::json!("yes")),
        ("count".to_string(), serde_json::json!(2)),
    ]);
    let with_fields = approval_digests("Approve the install?", &fields);
    assert_eq!(first.prompt_digest, with_fields.prompt_digest);
    assert_ne!(first.fields_digest, with_fields.fields_digest);
    let mut receipt = ApprovalReceipt {
        host_id: HostId::from_pubkey_bytes([2u8; 32]),
        handshake_hash: [3u8; 32],
        interaction_id: "appr_1".into(),
        action: "answer".into(),
        thread_id: String::new(),
        prompt_digest: with_fields.prompt_digest,
        option_id: "approve".into(),
        fields_digest: with_fields.fields_digest,
        detail_digest: crate::detail_digest(None),
        device_id: sample_keypair(5).verifying_key().device_id(),
        signature: String::new(),
    };
    receipt.sign(&sample_keypair(5));
    assert_eq!(
        receipt.check_digests("Approve the install?", &fields, None),
        Ok(())
    );
    assert_eq!(
        receipt.check_digests("Another prompt", &fields, None),
        Err(CryptoError::PromptMismatch)
    );
    let mut tampered = fields.clone();
    tampered.insert("answer".into(), serde_json::json!("no"));
    assert_eq!(
        receipt.check_digests("Approve the install?", &tampered, None),
        Err(CryptoError::FieldsMismatch)
    );
    let nested = std::collections::BTreeMap::from([(
        "meta".to_string(),
        serde_json::json!({"b": 1, "a": 2}),
    )]);
    let reordered = std::collections::BTreeMap::from([(
        "meta".to_string(),
        serde_json::json!({"a": 2, "b": 1}),
    )]);
    assert_eq!(
        approval_digests("Nested", &nested),
        approval_digests("Nested", &reordered)
    );
}

#[test]
fn approval_receipts_bind_detail_action_and_thread() {
    use kg_domain::ApprovalDetail;
    let empty = std::collections::BTreeMap::new();
    let detail = ApprovalDetail {
        command: Some("rm -rf build".into()),
        powers: vec!["writes files".into()],
        caution: Some("destructive".into()),
        ..ApprovalDetail::default()
    };
    let digests = approval_digests("Approve?", &empty);
    let mut receipt = ApprovalReceipt {
        host_id: HostId::from_pubkey_bytes([2u8; 32]),
        handshake_hash: [3u8; 32],
        interaction_id: "appr_1".into(),
        action: "answer".into(),
        thread_id: "thr_1".into(),
        prompt_digest: digests.prompt_digest,
        option_id: "approve".into(),
        fields_digest: digests.fields_digest,
        detail_digest: crate::detail_digest(Some(&detail)),
        device_id: sample_keypair(5).verifying_key().device_id(),
        signature: String::new(),
    };
    receipt.sign(&sample_keypair(5));
    assert_eq!(
        receipt.check_digests("Approve?", &empty, Some(&detail)),
        Ok(())
    );
    assert_eq!(
        receipt.check_scope("answer", Some(&kg_domain::ThreadId("thr_1".into()))),
        Ok(())
    );
    assert_eq!(
        receipt.check_scope("setup", None),
        Err(CryptoError::ActionMismatch)
    );
    assert_eq!(
        receipt.check_scope("answer", Some(&kg_domain::ThreadId("thr_2".into()))),
        Err(CryptoError::ThreadMismatch)
    );
    let tampered = ApprovalDetail {
        command: Some("rm -rf /".into()),
        ..detail.clone()
    };
    assert_eq!(
        receipt.check_digests("Approve?", &empty, Some(&tampered)),
        Err(CryptoError::DetailMismatch)
    );
    assert_eq!(
        receipt.check_digests("Approve?", &empty, None),
        Err(CryptoError::DetailMismatch)
    );
}
