use gpui_kit::Hsla;

fn ink(lightness: f32) -> Hsla {
    Hsla {
        h: 0.08,
        s: 0.75,
        l: lightness,
        a: 1.,
    }
}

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

#[test]
fn the_ember_sheen_handles_empty_and_multibyte_labels() {
    let base = ink(0.5);
    let bright = ink(0.9);
    assert!(crate::design::motion::ember_highlights("", base, bright, 0.5).is_empty());
    let text = "Thinking…";
    let runs = crate::design::motion::ember_highlights(text, base, bright, 0.5);
    assert_eq!(runs.len(), text.chars().count());
    let mut covered = 0;
    for (range, style) in runs {
        assert!(text.is_char_boundary(range.start));
        assert!(text.is_char_boundary(range.end));
        assert_eq!(range.start, covered);
        covered = range.end;
        let color = style.color.expect("each run carries a color");
        assert!((0.0..=1.0).contains(&color.l));
        assert!((0.0..=1.0).contains(&color.a));
    }
    assert_eq!(covered, text.len());
    let trough = crate::design::motion::ember_highlights("x", base, bright, 0.);
    let crest = crate::design::motion::ember_highlights("x", base, bright, 0.5);
    let trough = trough[0].1.color.expect("trough color");
    let crest = crest[0].1.color.expect("crest color");
    assert!(
        trough.a < base.a,
        "the resting trough is dimmer than the base"
    );
    assert!(
        crest.l > trough.l && crest.a > trough.a,
        "the moving crest lifts clearly above the trough"
    );
}
