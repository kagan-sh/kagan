#[test]
fn the_ember_sheen_blend_stays_within_bounds() {
    for delta in [0., 0.1, 0.25, 0.5, 0.75, 0.9, 1.] {
        for count in 1..12 {
            for index in 0..count {
                let weight = crate::design::motion::sheen_weight(index, count, delta);
                assert!(
                    (0.0..=1.0).contains(&weight),
                    "weight {weight} for {index}/{count} at {delta}"
                );
            }
        }
        let alpha = crate::design::motion::rail_alpha(delta);
        assert!(
            (0.32..=0.55).contains(&alpha),
            "rail alpha {alpha} at {delta}"
        );
    }
    for index in 0..7 {
        assert_eq!(crate::design::motion::sheen_weight(index, 7, 0.0), 0.0);
        assert_eq!(crate::design::motion::sheen_weight(index, 7, 1.0), 0.0);
    }
    assert!(
        (crate::design::motion::sheen_weight(3, 7, 0.5) - 1.0).abs() < 1e-6,
        "the sweep peaks at the middle of the label"
    );
    assert!((crate::design::motion::rail_alpha(0.0) - 0.32).abs() < 1e-6);
    assert!((crate::design::motion::rail_alpha(0.5) - 0.55).abs() < 1e-6);
    for delta in [0., 0.1, 0.25, 0.5, 0.75, 0.9, 1.] {
        let core = crate::design::motion::seal_core_alpha(delta);
        assert!(
            (0.42..=0.95).contains(&core),
            "core alpha {core} at {delta}"
        );
        let glow = crate::design::motion::node_glow_alpha(delta);
        assert!((0.18..=0.5).contains(&glow), "node glow {glow} at {delta}");
    }
}
