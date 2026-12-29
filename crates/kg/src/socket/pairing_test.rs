use super::*;

#[test]
fn signed_store_rejects_tampering_and_symlinks() {
    let dir = tempfile::tempdir().unwrap();
    let id = Arc::new(HostIdentity::load_or_create(dir.path()).unwrap());
    let mut store = HostTrustStore::load_or_create(dir.path(), Arc::clone(&id)).unwrap();
    let now = Instant::now();
    let challenge = store.start_pairing("phone", now).unwrap();
    let (device, token) = store.confirm_pairing(&challenge.code, now).unwrap();
    assert_eq!(device.scope, DeviceScope::Operator);
    store
        .redeem_pairing(
            &challenge.ticket,
            "tablet",
            &[7; 32],
            SigningKeypair::from_seed([9; 32]).verifying_key(),
            &[0; 64],
            now,
        )
        .unwrap_err();
    let path = dir.path().join(PAIRING_FILE);
    let mut raw: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    raw["devices"][0]["label"] = serde_json::json!("tampered");
    std::fs::write(&path, serde_json::to_vec(&raw).unwrap()).unwrap();
    let error = HostTrustStore::load(dir.path(), Arc::clone(&id)).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    std::fs::write(&path, b"not json").unwrap();
    let error = HostTrustStore::load(dir.path(), Arc::clone(&id)).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    let loaded = {
        std::fs::remove_file(&path).unwrap();
        HostTrustStore::load_or_create(dir.path(), Arc::clone(&id)).unwrap()
    };
    assert!(loaded.list().is_empty());
    assert!(loaded.verify_token(&token).is_none());
}

#[test]
fn pairing_tickets_are_bounded_single_use_and_expire_monotonically() {
    let dir = tempfile::tempdir().unwrap();
    let id = Arc::new(HostIdentity::load_or_create(dir.path()).unwrap());
    let mut store = HostTrustStore::load_or_create(dir.path(), id).unwrap();
    let start = Instant::now();
    for index in 0..MAX_PAIRING_TICKETS {
        let challenge = store
            .start_pairing(format!("device{index}"), start)
            .unwrap();
        assert_eq!(challenge.ticket.len(), 32);
        assert_eq!(challenge.code.len(), 6);
        assert_eq!(challenge.expires_at, start + PAIRING_TTL);
        let debug = format!("{challenge:?}");
        assert!(debug.contains("[redacted]"));
        assert!(!debug.contains(&challenge.ticket));
    }
    let error = store.start_pairing("overflow", start).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
    let expired = start + PAIRING_TTL + Duration::from_secs(1);
    let challenge = store.start_pairing("fresh", expired).unwrap();
    let key = SigningKeypair::from_seed([4; 32]);
    let label = "fresh";
    let payload = redeem_payload(
        &[1; 32],
        &challenge.ticket,
        &key.verifying_key().device_id(),
        label,
    );
    let signature = key.sign(Domain::PairRedeem, &payload);
    let device = store
        .redeem_pairing(
            &challenge.ticket,
            label,
            &[1; 32],
            key.verifying_key(),
            &signature,
            expired,
        )
        .unwrap();
    assert_eq!(device.id, key.verifying_key().device_id());
    assert_eq!(device.scope, DeviceScope::Viewer);
    assert!(store.verify_pubkey(&device.pubkey).is_none());
    assert!(
        store
            .redeem_pairing(
                &challenge.ticket,
                label,
                &[1; 32],
                key.verifying_key(),
                &signature,
                expired
            )
            .is_err()
    );
    assert!(store.list().is_empty());
    let (confirmed, token) = store.confirm_pairing(&challenge.code, expired).unwrap();
    assert_eq!(confirmed.id, device.id);
    assert_eq!(confirmed.scope, DeviceScope::Operator);
    assert!(token.is_empty());
    assert_eq!(store.list().len(), 1);
    let debug = format!("{store:?}");
    assert!(debug.contains("HostTrustStore"));
}

#[test]
fn five_failed_attempts_burn_a_ticket() {
    let dir = tempfile::tempdir().unwrap();
    let id = Arc::new(HostIdentity::load_or_create(dir.path()).unwrap());
    let mut store = HostTrustStore::load_or_create(dir.path(), id).unwrap();
    let now = Instant::now();
    let challenge = store.start_pairing("phone", now).unwrap();
    let key = SigningKeypair::from_seed([5; 32]);
    for attempt in 0..MAX_PAIRING_ATTEMPTS {
        let error = store
            .redeem_pairing(
                &challenge.ticket,
                "phone",
                &[attempt; 32],
                key.verifying_key(),
                &[0; 64],
                now,
            )
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }
    let payload = redeem_payload(
        &[1; 32],
        &challenge.ticket,
        &key.verifying_key().device_id(),
        "phone",
    );
    let signature = key.sign(Domain::PairRedeem, &payload);
    let error = store
        .redeem_pairing(
            &challenge.ticket,
            "phone",
            &[1; 32],
            key.verifying_key(),
            &signature,
            now,
        )
        .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    assert!(store.list().is_empty());
}

#[test]
fn confirm_pairs_a_device_and_revocation_survives_reload() {
    let dir = tempfile::tempdir().unwrap();
    let id = Arc::new(HostIdentity::load_or_create(dir.path()).unwrap());
    let mut store = HostTrustStore::load_or_create(dir.path(), Arc::clone(&id)).unwrap();
    let now = Instant::now();
    let challenge = store.start_pairing("phone", now).unwrap();
    let (device, token) = store.confirm_pairing(&challenge.code, now).unwrap();
    assert_eq!(token.len(), 64);
    assert_eq!(store.verify_token(&token), Some(&device));
    assert!(store.verify_token(&device.id.to_string()).is_none());
    assert!(
        store
            .verify_token(&kg_domain::hex::encode(device.pubkey.as_bytes()))
            .is_none()
    );
    assert!(store.verify_token(&"0".repeat(64)).is_none());
    let raw = std::fs::read_to_string(dir.path().join(PAIRING_FILE)).unwrap();
    assert!(!raw.contains(&token));
    assert!(raw.contains(&kg_domain::hex::encode(device.pubkey.as_bytes())));
    let mut loaded = HostTrustStore::load(dir.path(), Arc::clone(&id)).unwrap();
    assert_eq!(loaded.verify_token(&token), Some(&device));
    assert!(loaded.revoke(&device.id, SystemTime::now()).unwrap());
    assert!(!loaded.revoke(&device.id, SystemTime::now()).unwrap());
    assert!(loaded.verify_token(&token).is_none());
    let reloaded = HostTrustStore::load(dir.path(), id).unwrap();
    assert!(reloaded.verify_token(&token).is_none());
    assert!(reloaded.list()[0].revoked_at.is_some());
}

#[test]
fn pending_redeemed_device_confirms_by_device_id_or_auto_confirms() {
    let dir = tempfile::tempdir().unwrap();
    let id = Arc::new(HostIdentity::load_or_create(dir.path()).unwrap());
    let mut store = HostTrustStore::load_or_create(dir.path(), id).unwrap();
    let now = Instant::now();
    let challenge = store.start_pairing("phone", now).unwrap();
    let key = SigningKeypair::from_seed([8; 32]);
    let device_id = key.verifying_key().device_id();
    let payload = redeem_payload(&[3; 32], &challenge.ticket, &device_id, "phone");
    let signature = key.sign(Domain::PairRedeem, &payload);
    let device = store
        .redeem_pairing(
            &challenge.ticket,
            "phone",
            &[3; 32],
            key.verifying_key(),
            &signature,
            now,
        )
        .unwrap();
    assert_eq!(device.id, device_id);
    assert_eq!(device.scope, DeviceScope::Viewer);
    assert!(store.verify_pubkey(&key.verifying_key()).is_none());
    let (confirmed, token) = store.confirm_pairing(&device_id.to_string(), now).unwrap();
    assert_eq!(confirmed.id, device_id);
    assert_eq!(confirmed.scope, DeviceScope::Operator);
    assert!(token.is_empty());
    assert_eq!(store.verify_pubkey(&key.verifying_key()), Some(&confirmed));

    let auto = store.start_pairing_with("auto", true, now).unwrap();
    let auto_key = SigningKeypair::from_seed([9; 32]);
    let auto_id = auto_key.verifying_key().device_id();
    let payload = redeem_payload(&[4; 32], &auto.ticket, &auto_id, "auto");
    let signature = auto_key.sign(Domain::PairRedeem, &payload);
    let redeemed = store
        .redeem_pairing(
            &auto.ticket,
            "auto",
            &[4; 32],
            auto_key.verifying_key(),
            &signature,
            now,
        )
        .unwrap();
    assert_eq!(redeemed.scope, DeviceScope::Operator);
    assert_eq!(
        store.verify_pubkey(&auto_key.verifying_key()),
        Some(&redeemed)
    );
}

#[test]
fn public_device_id_and_pubkey_are_not_tokens() {
    let dir = tempfile::tempdir().unwrap();
    let id = Arc::new(HostIdentity::load_or_create(dir.path()).unwrap());
    let mut store = HostTrustStore::load_or_create(dir.path(), id).unwrap();
    let now = Instant::now();
    let challenge = store.start_pairing("phone", now).unwrap();
    let (device, token) = store.confirm_pairing(&challenge.code, now).unwrap();
    assert_eq!(store.verify_token(&token), Some(&device));
    assert!(store.verify_token(&device.id.to_string()).is_none());
    assert!(
        store
            .verify_token(&kg_domain::hex::encode(device.pubkey.as_bytes()))
            .is_none()
    );
}
