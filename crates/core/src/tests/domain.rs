use kg_domain::Timestamp;

#[test]
fn time_flags_name_exactly_one_time() {
    let now = Timestamp(1_000);
    let every = kg_domain::TimeFlags {
        every: Some(5),
        ..kg_domain::TimeFlags::default()
    };
    let twice = kg_domain::TimeFlags {
        in_minutes: Some(5),
        ..every.clone()
    };
    assert_eq!(
        crate::automation::time_flags(&every, now),
        Ok(kg_domain::AutomationTime::Every { minutes: 5 })
    );
    assert!(crate::automation::time_flags(&twice, now).is_err());
    assert!(crate::automation::time_flags(&kg_domain::TimeFlags::default(), now).is_err());
}
