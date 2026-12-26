use std::collections::BTreeMap;

use lenscore::{
    AnimatedBounds, AnimatedBoundsConfig, Annotation, AnnotationIntent, AnnotationSeverity,
    AnnotationStatus, BASELINE_FRAME_DURATION_MS, BorderRadii, CONVERGENCE_THRESHOLD_PX,
    DEFAULT_LERP_FACTOR, LensCommandError, LensCommandErrorCode, LensError, MAX_FRAME_DELTA_MS,
    MIN_FRAME_DELTA_MS, MessageRole, OUTSET_PADDING_PX, PROTOCOL_VERSION, Rect, SourceLocation,
    SurfaceKind, TargetDescriptor, ThreadMessage, exp_f64, frame_normalized_alpha, ln_f64,
};
#[cfg(feature = "serde")]
use lenscore::{
    CaptureArtifactRef, ControlEndpoint, LensCommand, LensCommandEnvelope, LensCommandPayload,
    LensCommandResult, LensEvent, LensEventEnvelope, Session, SessionStatus, TreeNodeSnapshot,
};

fn sample_target(metadata: BTreeMap<String, String>) -> TargetDescriptor {
    TargetDescriptor {
        surface_id: "win-main".into(),
        surface_kind: SurfaceKind::BlitzDom,
        node_id: 42,
        dom_id: Some("submit-btn".into()),
        tag: "button".into(),
        role: Some("button".into()),
        classes: vec!["btn".into(), "btn-primary".into()],
        text_preview: Some("Submit Order".into()),
        selector: Some("form#checkout > button#submit-btn.btn-primary".into()),
        ancestor_path: vec!["body".into(), "main".into(), "form#checkout".into()],
        bounds: Rect::new(120.0, 240.0, 160.0, 44.0),
        border_radii: BorderRadii::uniform(8.0),
        inlay_slot_id: None,
        source_location: Some(SourceLocation {
            file: "src/checkout.rs".into(),
            line: 88,
            column: Some(12),
            component_stack: vec!["App".into(), "CheckoutForm".into(), "PrimaryButton".into()],
        }),
        metadata,
    }
}

fn sample_annotation(status: AnnotationStatus) -> Annotation {
    Annotation {
        id: "ann-001".into(),
        session_id: "sess-001".into(),
        target: sample_target(BTreeMap::new()),
        pin_offset: [0.5, 0.25],
        comment: "Button contrast is too low on hover.".into(),
        intent: AnnotationIntent::Fix,
        severity: AnnotationSeverity::Important,
        status,
        thread: Vec::new(),
        screenshot_path: Some("captures/ann-001.png".into()),
        created_at_ms: 1_000,
        updated_at_ms: 1_000,
        resolved_by: None,
    }
}

#[test]
fn protocol_version_is_v1() {
    assert_eq!(PROTOCOL_VERSION, 1);
    assert_eq!(OUTSET_PADDING_PX, 4.0);
    assert_eq!(MIN_FRAME_DELTA_MS, 1.0);
    assert_eq!(MAX_FRAME_DELTA_MS, 64.0);
    assert_eq!(DEFAULT_LERP_FACTOR, 0.38);
    assert_eq!(CONVERGENCE_THRESHOLD_PX, 0.5);
}

#[test]
fn fm_1_1_initial_entry_snap() {
    let mut anim = AnimatedBounds::with_default_config();
    let initial = anim.state();
    assert!(!initial.visible);
    assert!(!initial.animating);

    let first_rect = Rect::new(100.0, 200.0, 180.0, 48.0);
    let first_radii = BorderRadii::new(4.0, 6.0, 8.0, 10.0);
    anim.set_target(first_rect, first_radii);

    let snapped = anim.state();
    assert!(snapped.visible);
    assert!(!snapped.animating);
    assert_eq!(snapped.current, first_rect);
    assert_eq!(snapped.radii, first_radii);

    // Stepping when already snapped is a no-op.
    let after_step = anim.step(BASELINE_FRAME_DURATION_MS);
    assert_eq!(after_step, snapped);

    // Retargeting while initialized animates from the previous target without jumping.
    let second_rect = Rect::new(300.0, 400.0, 240.0, 64.0);
    let second_radii = BorderRadii::uniform(16.0);
    anim.set_target(second_rect, second_radii);

    let retargeted = anim.state();
    assert!(retargeted.visible);
    assert!(retargeted.animating);
    assert_eq!(retargeted.current, first_rect);
    assert_eq!(retargeted.radii, first_radii);

    // After clear(), the next valid target snaps immediately again (no fly-in from stale rect).
    anim.clear();
    assert!(!anim.state().visible);
    assert!(!anim.state().animating);

    let third_rect = Rect::new(10.0, 20.0, 60.0, 30.0);
    let third_radii = BorderRadii::uniform(2.0);
    anim.set_target(third_rect, third_radii);
    let reentered = anim.state();
    assert!(reentered.visible);
    assert!(!reentered.animating);
    assert_eq!(reentered.current, third_rect);
    assert_eq!(reentered.radii, third_radii);
}

#[test]
fn fm_1_2_frame_rate_invariance_and_stall_clamp() {
    // Verify pure no_std ln_f64 / exp_f64 precision against std f64 math.
    for &x in &[
        0.001_f64,
        0.1,
        0.38,
        0.62,
        1.0,
        1.5,
        core::f64::consts::E,
        10.0,
        123.456,
    ] {
        let err = (ln_f64(x) - x.ln()).abs();
        assert!(err < 1e-12, "ln_f64({x}) error {err} exceeded 1e-12");
    }
    for &x in &[-20.0_f64, -3.5, -0.4780358, -0.01, 0.0, 0.5, 2.0, 10.0] {
        let exact = x.exp();
        let rel_err = (exp_f64(x) - exact).abs() / exact.max(1e-15);
        assert!(rel_err < 1e-12, "exp_f64({x}) rel error {rel_err} exceeded 1e-12");
    }

    // 1x 33.3333ms step must match 2x 16.6667ms steps within 1e-3 across all 8 channels.
    let start_rect = Rect::new(10.0, 20.0, 100.0, 40.0);
    let start_radii = BorderRadii::new(2.0, 4.0, 6.0, 8.0);
    let target_rect = Rect::new(250.0, 180.0, 320.0, 120.0);
    let target_radii = BorderRadii::new(12.0, 16.0, 20.0, 24.0);

    let mut one_step = AnimatedBounds::with_default_config();
    one_step.set_target(start_rect, start_radii);
    one_step.set_target(target_rect, target_radii);
    let out_30fps = one_step.step(BASELINE_FRAME_DURATION_MS * 2.0);

    let mut two_steps = AnimatedBounds::with_default_config();
    two_steps.set_target(start_rect, start_radii);
    two_steps.set_target(target_rect, target_radii);
    two_steps.step(BASELINE_FRAME_DURATION_MS);
    let out_60fps = two_steps.step(BASELINE_FRAME_DURATION_MS);

    assert!((out_30fps.current.x - out_60fps.current.x).abs() < 1e-3);
    assert!((out_30fps.current.y - out_60fps.current.y).abs() < 1e-3);
    assert!((out_30fps.current.width - out_60fps.current.width).abs() < 1e-3);
    assert!((out_30fps.current.height - out_60fps.current.height).abs() < 1e-3);
    assert!((out_30fps.radii.top_left - out_60fps.radii.top_left).abs() < 1e-3);
    assert!((out_30fps.radii.top_right - out_60fps.radii.top_right).abs() < 1e-3);
    assert!((out_30fps.radii.bottom_right - out_60fps.radii.bottom_right).abs() < 1e-3);
    assert!((out_30fps.radii.bottom_left - out_60fps.radii.bottom_left).abs() < 1e-3);

    // Stall clamp: dt = 10_000.0ms clamps to MAX_FRAME_DELTA_MS (64.0ms) and never overshoots.
    let mut stalled = AnimatedBounds::with_default_config();
    stalled.set_target(start_rect, start_radii);
    stalled.set_target(target_rect, target_radii);
    let stall_out = stalled.step(10_000.0);

    let mut exact_max = AnimatedBounds::with_default_config();
    exact_max.set_target(start_rect, start_radii);
    exact_max.set_target(target_rect, target_radii);
    let max_out = exact_max.step(MAX_FRAME_DELTA_MS);

    assert_eq!(stall_out, max_out);
    assert!(stall_out.current.x > start_rect.x && stall_out.current.x < target_rect.x);
    assert!(stall_out.current.width > start_rect.width && stall_out.current.width < target_rect.width);
    assert!(stall_out.current.is_valid());

    // NaN / non-positive dt clamps to MIN_FRAME_DELTA_MS (1.0ms) and never produces NaN.
    for &bad_dt in &[f32::NAN, 0.0, -16.0, f32::NEG_INFINITY] {
        let mut guard = AnimatedBounds::with_default_config();
        guard.set_target(start_rect, start_radii);
        guard.set_target(target_rect, target_radii);
        let out = guard.step(bad_dt);

        let mut exact_min = AnimatedBounds::with_default_config();
        exact_min.set_target(start_rect, start_radii);
        exact_min.set_target(target_rect, target_radii);
        let min_out = exact_min.step(MIN_FRAME_DELTA_MS);

        assert_eq!(out, min_out, "bad_dt={bad_dt:?} must clamp to MIN_FRAME_DELTA_MS");
        assert!(out.current.is_valid());
    }

    // +inf dt clamps to MAX_FRAME_DELTA_MS and stays in [0, 1].
    assert_eq!(
        frame_normalized_alpha(DEFAULT_LERP_FACTOR, f32::INFINITY),
        frame_normalized_alpha(DEFAULT_LERP_FACTOR, MAX_FRAME_DELTA_MS)
    );

    // Interruptible retargeting preserves mid-flight position.
    let mut mid = AnimatedBounds::with_default_config();
    mid.set_target(start_rect, start_radii);
    mid.set_target(target_rect, target_radii);
    let mid_state = mid.step(BASELINE_FRAME_DURATION_MS);
    assert!(mid_state.animating);

    let new_target = Rect::new(50.0, 50.0, 80.0, 30.0);
    mid.set_target(new_target, BorderRadii::uniform(4.0));
    assert_eq!(mid.state().current, mid_state.current);
    assert!(mid.state().animating);
}

#[test]
fn fm_1_3_convergence_quiescence() {
    let mut anim = AnimatedBounds::with_default_config();
    let start_rect = Rect::new(0.0, 0.0, 40.0, 20.0);
    let target_rect = Rect::new(800.0, 600.0, 420.0, 180.0);
    let target_radii = BorderRadii::new(8.0, 12.0, 16.0, 20.0);

    anim.set_target(start_rect, BorderRadii::ZERO);
    anim.set_target(target_rect, target_radii);
    assert!(anim.state().animating);

    let mut steps = 0;
    while anim.state().animating && steps < 120 {
        anim.step(BASELINE_FRAME_DURATION_MS);
        steps += 1;
    }

    assert!(steps > 0 && steps < 60, "expected finite convergence, took {steps} steps");
    let settled = anim.state();
    assert!(settled.visible);
    assert!(!settled.animating);
    assert_eq!(settled.current, target_rect);
    assert_eq!(settled.radii, target_radii);

    // Subsequent steps remain quiescent and bit-exact.
    let post = anim.step(BASELINE_FRAME_DURATION_MS);
    assert_eq!(post, settled);
}

#[test]
fn fm_1_4_reduced_motion_and_zero_size_guard() {
    // Reduced motion enabled at construction snaps every target immediately.
    let mut reduced = AnimatedBounds::new(AnimatedBoundsConfig {
        reduced_motion: true,
        ..AnimatedBoundsConfig::default()
    });
    let r1 = Rect::new(10.0, 10.0, 100.0, 40.0);
    let r2 = Rect::new(220.0, 140.0, 300.0, 90.0);
    reduced.set_target(r1, BorderRadii::uniform(4.0));
    assert!(reduced.state().visible);
    assert!(!reduced.state().animating);
    assert_eq!(reduced.state().current, r1);

    reduced.set_target(r2, BorderRadii::uniform(12.0));
    assert!(reduced.state().visible);
    assert!(!reduced.state().animating);
    assert_eq!(reduced.state().current, r2);
    assert_eq!(reduced.state().radii, BorderRadii::uniform(12.0));

    // Toggling reduced_motion mid-animation snaps immediately and halts animation.
    let mut dynamic = AnimatedBounds::with_default_config();
    dynamic.set_target(r1, BorderRadii::uniform(4.0));
    dynamic.set_target(r2, BorderRadii::uniform(12.0));
    assert!(dynamic.state().animating);
    dynamic.set_reduced_motion(true);
    assert!(!dynamic.state().animating);
    assert_eq!(dynamic.state().current, r2);
    assert_eq!(dynamic.state().radii, BorderRadii::uniform(12.0));

    // Zero-size, negative, and NaN targets hide and reset initialization state.
    let invalid_rects = [
        Rect::new(10.0, 10.0, 0.0, 40.0),
        Rect::new(10.0, 10.0, 100.0, 0.0),
        Rect::new(10.0, 10.0, -5.0, 40.0),
        Rect::new(f32::NAN, 10.0, 100.0, 40.0),
        Rect::new(10.0, 10.0, f32::INFINITY, 40.0),
    ];

    for bad in invalid_rects {
        let mut anim = AnimatedBounds::with_default_config();
        anim.set_target(r1, BorderRadii::uniform(4.0));
        assert!(anim.state().visible);

        anim.set_target(bad, BorderRadii::uniform(4.0));
        assert!(!anim.state().visible, "invalid rect {bad:?} must hide overlay");
        assert!(!anim.state().animating);

        // Next valid target must snap (proving initialized was reset to false).
        anim.set_target(r2, BorderRadii::uniform(8.0));
        assert!(anim.state().visible);
        assert!(!anim.state().animating);
        assert_eq!(anim.state().current, r2);
    }
}

#[test]
fn fm_1_5_display_contents_union_rects() {
    // Skips zero-area, negative, NaN, and Inf rects and computes exact outer bounding box.
    let rects = [
        Rect::new(0.0, 0.0, 0.0, 100.0),
        Rect::new(50.0, 50.0, 20.0, 0.0),
        Rect::new(-10.0, -10.0, -5.0, 10.0),
        Rect::new(f32::NAN, 0.0, 10.0, 10.0),
        Rect::new(0.0, 0.0, f32::INFINITY, 10.0),
        Rect::new(20.0, 30.0, 40.0, 50.0),  // [20..60, 30..80]
        Rect::new(45.0, 10.0, 105.0, 25.0), // [45..150, 10..35]
        Rect::new(15.0, 70.0, 30.0, 40.0),  // [15..45, 70..110]
    ];

    let union = Rect::union_rects(rects).expect("expected valid union");
    assert_eq!(union, Rect::new(15.0, 10.0, 135.0, 100.0));

    // Empty or all-invalid collections return None.
    assert_eq!(Rect::union_rects(core::iter::empty()), None);
    assert_eq!(
        Rect::union_rects([
            Rect::new(0.0, 0.0, 0.0, 0.0),
            Rect::new(f32::NAN, 0.0, 10.0, 10.0),
        ]),
        None
    );

    // Outset expansion and minimum 1.0px dimension clamping.
    let expanded = Rect::new(10.0, 20.0, 30.0, 40.0).outset(OUTSET_PADDING_PX);
    assert_eq!(expanded, Rect::new(6.0, 16.0, 38.0, 48.0));

    let collapsed = Rect::new(10.0, 20.0, 4.0, 4.0).outset(-10.0);
    assert_eq!(collapsed, Rect::new(20.0, 30.0, 1.0, 1.0));

    // BorderRadii clamping for pill and asymmetric corners.
    let pill = BorderRadii::uniform(999.0).clamped_for(Rect::new(0.0, 0.0, 100.0, 20.0));
    assert_eq!(pill, BorderRadii::uniform(10.0));

    let invalid_radii = BorderRadii::new(-5.0, f32::NAN, 6.0, 8.0)
        .clamped_for(Rect::new(0.0, 0.0, 100.0, 40.0));
    assert_eq!(invalid_radii, BorderRadii::new(0.0, 0.0, 6.0, 8.0));

    assert_eq!(
        BorderRadii::uniform(8.0).clamped_for(Rect::new(0.0, 0.0, 0.0, 10.0)),
        BorderRadii::ZERO
    );
}

#[test]
fn fm_1_6_annotation_state_machine() {
    use AnnotationStatus::{Acknowledged, Dismissed, Pending, Resolved};

    let all_statuses = [Pending, Acknowledged, Resolved, Dismissed];
    let expected_allowed = |from: AnnotationStatus, to: AnnotationStatus| -> bool {
        matches!(
            (from, to),
            (Pending, Acknowledged | Resolved | Dismissed)
                | (Acknowledged, Resolved | Dismissed | Pending)
                | (Resolved, Pending)
                | (Dismissed, Pending)
        )
    };

    // Exhaustive 4x4 transition matrix verification.
    for &from in &all_statuses {
        for &to in &all_statuses {
            let mut ann = sample_annotation(from);
            if from == Resolved {
                ann.resolved_by = Some(MessageRole::Agent);
            }
            let allowed = expected_allowed(from, to);
            assert_eq!(
                ann.can_transition_to(to),
                allowed,
                "can_transition_to({from:?} -> {to:?}) mismatch"
            );

            let res = ann.transition_status(to, 5_000, Some(MessageRole::Human));
            if allowed {
                assert_eq!(res, Ok(()));
                assert_eq!(ann.status, to);
                assert_eq!(ann.updated_at_ms, 5_000);
                match to {
                    Resolved => assert_eq!(ann.resolved_by, Some(MessageRole::Human)),
                    Pending => assert_eq!(ann.resolved_by, None),
                    Acknowledged | Dismissed => {}
                }
            } else {
                assert_eq!(res, Err(LensError::InvalidTransition { from, to }));
                assert_eq!(ann.status, from);
                assert_eq!(ann.updated_at_ms, 1_000);
                if from == Resolved {
                    assert_eq!(ann.resolved_by, Some(MessageRole::Agent));
                }
            }
        }
    }

    // Full lifecycle walkthrough: Pending -> Acknowledged -> Resolved(Agent) -> Pending -> Dismissed -> Pending.
    let mut ann = sample_annotation(Pending);
    assert_eq!(ann.validate(), Ok(()));

    ann.transition_status(Acknowledged, 2_000, None).unwrap();
    assert_eq!(ann.status, Acknowledged);
    assert_eq!(ann.resolved_by, None);

    ann.transition_status(Resolved, 3_000, Some(MessageRole::Agent))
        .unwrap();
    assert_eq!(ann.status, Resolved);
    assert_eq!(ann.resolved_by, Some(MessageRole::Agent));
    assert_eq!(ann.updated_at_ms, 3_000);

    // Reopen clears resolved_by.
    ann.transition_status(Pending, 4_000, Some(MessageRole::Human))
        .unwrap();
    assert_eq!(ann.status, Pending);
    assert_eq!(ann.resolved_by, None);
    assert_eq!(ann.updated_at_ms, 4_000);

    ann.transition_status(Dismissed, 5_000, None).unwrap();
    assert_eq!(ann.status, Dismissed);

    // Validation & Error trait checks.
    let mut bad_bounds = sample_annotation(Pending);
    bad_bounds.target.bounds = Rect::new(0.0, 0.0, 0.0, 10.0);
    let err = bad_bounds.validate().unwrap_err();
    assert_eq!(err, LensError::InvalidTargetBounds);
    let err_obj: &dyn core::error::Error = &err;
    assert!(!err_obj.to_string().is_empty());

    let mut empty_comment = sample_annotation(Pending);
    empty_comment.comment = "   \n\t ".into();
    assert_eq!(empty_comment.validate(), Err(LensError::EmptyComment));
}

#[test]
fn markdown_formatting_deterministic() {
    let mut meta_a = BTreeMap::new();
    meta_a.insert("z_key".into(), "last".into());
    meta_a.insert("a_key".into(), "first".into());

    let mut meta_b = BTreeMap::new();
    meta_b.insert("a_key".into(), "first".into());
    meta_b.insert("z_key".into(), "last".into());

    let target_a = sample_target(meta_a);
    let target_b = sample_target(meta_b);

    let md_a = target_a.format_markdown();
    let md_b = target_b.format_markdown();
    assert_eq!(md_a, md_b);
    assert!(md_a.contains("`<button>` (`#submit-btn`) `.btn.btn-primary`"));
    assert!(md_a.contains("form#checkout > button#submit-btn.btn-primary"));
    assert!(md_a.contains("blitz-dom"));
    assert!(md_a.contains("x=120.00, y=240.00, w=160.00, h=44.00"));
    assert!(md_a.contains("src/checkout.rs:88:12"));
    assert!(md_a.contains("`App` > `CheckoutForm` > `PrimaryButton`"));

    // Verify deterministic sorted order for metadata keys.
    let idx_a = md_a.find("`a_key`: `first`").expect("a_key missing");
    let idx_z = md_a.find("`z_key`: `last`").expect("z_key missing");
    assert!(idx_a < idx_z, "metadata keys must render in sorted BTreeMap order");

    // Empty metadata and missing source_location omit those blocks.
    let mut minimal_target = sample_target(BTreeMap::new());
    minimal_target.source_location = None;
    let minimal_md = minimal_target.format_markdown();
    assert!(!minimal_md.contains("**Metadata**"));
    assert!(!minimal_md.contains("**Source**"));

    // Annotation markdown includes status/intent/severity, comment, target, screenshot, and thread.
    let mut ann = sample_annotation(AnnotationStatus::Resolved);
    ann.resolved_by = Some(MessageRole::Agent);
    ann.target = target_a;
    ann.thread.push(ThreadMessage {
        id: "msg-1".into(),
        role: MessageRole::Human,
        content: "Please check hover state too.".into(),
        timestamp_ms: 1_200,
    });
    ann.thread.push(ThreadMessage {
        id: "msg-2".into(),
        role: MessageRole::Agent,
        content: "Updated hover contrast ratio to 7.1:1.".into(),
        timestamp_ms: 1_500,
    });

    let ann_md_1 = ann.format_markdown();
    let ann_md_2 = ann.format_markdown();
    assert_eq!(ann_md_1, ann_md_2);
    assert!(ann_md_1.contains("### [resolved] (fix / important) `ann-001`"));
    assert!(ann_md_1.contains("Button contrast is too low on hover."));
    assert!(ann_md_1.contains("#### Target"));
    assert!(ann_md_1.contains("captures/ann-001.png"));
    assert!(ann_md_1.contains("Resolved By**: `agent`"));
    assert!(ann_md_1.contains("#### Thread"));
    assert!(ann_md_1.contains("Please check hover state too."));
    assert!(ann_md_1.contains("Updated hover contrast ratio to 7.1:1."));
}

#[cfg(feature = "serde")]
mod mini_json {
    use std::collections::BTreeMap;
    use std::fmt;

    use serde::de::{self, DeserializeSeed, IntoDeserializer, MapAccess, SeqAccess, Visitor};
    use serde::ser::{self, Serialize};

    #[derive(Debug, Clone, PartialEq)]
    pub enum Value {
        Null,
        Bool(bool),
        Int(i64),
        Uint(u64),
        Float(f64),
        Str(String),
        Array(Vec<Value>),
        Object(BTreeMap<String, Value>),
    }

    #[derive(Debug, Clone)]
    pub struct Error(String);

    impl fmt::Display for Error {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(&self.0)
        }
    }

    impl std::error::Error for Error {}

    impl ser::Error for Error {
        fn custom<T: fmt::Display>(msg: T) -> Self {
            Self(msg.to_string())
        }
    }

    impl de::Error for Error {
        fn custom<T: fmt::Display>(msg: T) -> Self {
            Self(msg.to_string())
        }
    }

    pub fn to_string<T: Serialize>(value: &T) -> Result<String, Error> {
        let json = value.serialize(ValueSerializer)?;
        Ok(format_value(&json))
    }

    pub fn from_str<T: de::DeserializeOwned>(input: &str) -> Result<T, Error> {
        let value = parse_value(input)?;
        T::deserialize(value)
    }

    fn escape_str(s: &str, out: &mut String) {
        out.push('"');
        for ch in s.chars() {
            match ch {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c => out.push(c),
            }
        }
        out.push('"');
    }

    fn format_value(v: &Value) -> String {
        let mut out = String::new();
        write_value(v, &mut out);
        out
    }

    fn write_value(v: &Value, out: &mut String) {
        match v {
            Value::Null => out.push_str("null"),
            Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Value::Int(n) => out.push_str(&n.to_string()),
            Value::Uint(n) => out.push_str(&n.to_string()),
            Value::Float(f) => {
                let s = format!("{f}");
                out.push_str(&s);
                if !s.contains('.') && !s.contains('e') && !s.contains('E') {
                    out.push_str(".0");
                }
            }
            Value::Str(s) => escape_str(s, out),
            Value::Array(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write_value(item, out);
                }
                out.push(']');
            }
            Value::Object(map) => {
                out.push('{');
                for (i, (k, val)) in map.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    escape_str(k, out);
                    out.push(':');
                    write_value(val, out);
                }
                out.push('}');
            }
        }
    }

    struct Parser<'a> {
        bytes: &'a [u8],
        pos: usize,
    }

    impl<'a> Parser<'a> {
        fn new(s: &'a str) -> Self {
            Self {
                bytes: s.as_bytes(),
                pos: 0,
            }
        }

        fn skip_ws(&mut self) {
            while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
                self.pos += 1;
            }
        }

        fn peek(&self) -> Option<u8> {
            self.bytes.get(self.pos).copied()
        }

        fn parse_value(&mut self) -> Result<Value, Error> {
            self.skip_ws();
            match self.peek() {
                Some(b'n') => self.parse_literal(b"null", Value::Null),
                Some(b't') => self.parse_literal(b"true", Value::Bool(true)),
                Some(b'f') => self.parse_literal(b"false", Value::Bool(false)),
                Some(b'"') => self.parse_string().map(Value::Str),
                Some(b'[') => self.parse_array(),
                Some(b'{') => self.parse_object(),
                Some(b'-' | b'0'..=b'9') => self.parse_number(),
                other => Err(Error(format!("unexpected byte {other:?} at {}", self.pos))),
            }
        }

        fn parse_literal(&mut self, lit: &[u8], val: Value) -> Result<Value, Error> {
            if self.bytes[self.pos..].starts_with(lit) {
                self.pos += lit.len();
                Ok(val)
            } else {
                Err(Error(format!("expected literal at {}", self.pos)))
            }
        }

        fn parse_string(&mut self) -> Result<String, Error> {
            self.pos += 1; // opening '"'
            let mut out = String::new();
            while self.pos < self.bytes.len() {
                let b = self.bytes[self.pos];
                self.pos += 1;
                match b {
                    b'"' => return Ok(out),
                    b'\\' => {
                        let esc = *self
                            .bytes
                            .get(self.pos)
                            .ok_or_else(|| Error("eof in escape".into()))?;
                        self.pos += 1;
                        match esc {
                            b'"' => out.push('"'),
                            b'\\' => out.push('\\'),
                            b'/' => out.push('/'),
                            b'n' => out.push('\n'),
                            b'r' => out.push('\r'),
                            b't' => out.push('\t'),
                            _ => return Err(Error(format!("unsupported escape {esc}"))),
                        }
                    }
                    _ => {
                        // Decode UTF-8 slice up to next special byte.
                        let start = self.pos - 1;
                        while self.pos < self.bytes.len()
                            && self.bytes[self.pos] != b'"'
                            && self.bytes[self.pos] != b'\\'
                        {
                            self.pos += 1;
                        }
                        let chunk = std::str::from_utf8(&self.bytes[start..self.pos])
                            .map_err(|e| Error(e.to_string()))?;
                        out.push_str(chunk);
                    }
                }
            }
            Err(Error("unterminated string".into()))
        }

        fn parse_number(&mut self) -> Result<Value, Error> {
            let start = self.pos;
            if self.peek() == Some(b'-') {
                self.pos += 1;
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
            let mut is_float = false;
            if self.peek() == Some(b'.') {
                is_float = true;
                self.pos += 1;
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            if matches!(self.peek(), Some(b'e' | b'E')) {
                is_float = true;
                self.pos += 1;
                if matches!(self.peek(), Some(b'+' | b'-')) {
                    self.pos += 1;
                }
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            let slice = std::str::from_utf8(&self.bytes[start..self.pos])
                .map_err(|e| Error(e.to_string()))?;
            if is_float {
                slice
                    .parse::<f64>()
                    .map(Value::Float)
                    .map_err(|e| Error(e.to_string()))
            } else if slice.starts_with('-') {
                slice
                    .parse::<i64>()
                    .map(Value::Int)
                    .map_err(|e| Error(e.to_string()))
            } else {
                slice
                    .parse::<u64>()
                    .map(Value::Uint)
                    .map_err(|e| Error(e.to_string()))
            }
        }

        fn parse_array(&mut self) -> Result<Value, Error> {
            self.pos += 1; // '['
            let mut items = Vec::new();
            loop {
                self.skip_ws();
                if self.peek() == Some(b']') {
                    self.pos += 1;
                    return Ok(Value::Array(items));
                }
                items.push(self.parse_value()?);
                self.skip_ws();
                match self.peek() {
                    Some(b',') => self.pos += 1,
                    Some(b']') => {
                        self.pos += 1;
                        return Ok(Value::Array(items));
                    }
                    other => return Err(Error(format!("expected ',' or ']', got {other:?}"))),
                }
            }
        }

        fn parse_object(&mut self) -> Result<Value, Error> {
            self.pos += 1; // '{'
            let mut map = BTreeMap::new();
            loop {
                self.skip_ws();
                if self.peek() == Some(b'}') {
                    self.pos += 1;
                    return Ok(Value::Object(map));
                }
                if self.peek() != Some(b'"') {
                    return Err(Error(format!("expected object key at {}", self.pos)));
                }
                let key = self.parse_string()?;
                self.skip_ws();
                if self.peek() != Some(b':') {
                    return Err(Error(format!("expected ':' at {}", self.pos)));
                }
                self.pos += 1;
                let val = self.parse_value()?;
                map.insert(key, val);
                self.skip_ws();
                match self.peek() {
                    Some(b',') => self.pos += 1,
                    Some(b'}') => {
                        self.pos += 1;
                        return Ok(Value::Object(map));
                    }
                    other => return Err(Error(format!("expected ',' or '}}', got {other:?}"))),
                }
            }
        }
    }

    fn parse_value(input: &str) -> Result<Value, Error> {
        let mut p = Parser::new(input);
        let v = p.parse_value()?;
        p.skip_ws();
        if p.pos != p.bytes.len() {
            return Err(Error(format!("trailing bytes at {}", p.pos)));
        }
        Ok(v)
    }

    struct ValueSerializer;

    struct SeqSer(Vec<Value>);
    struct MapSer {
        map: BTreeMap<String, Value>,
        next_key: Option<String>,
    }

    impl ser::SerializeSeq for SeqSer {
        type Ok = Value;
        type Error = Error;
        fn serialize_element<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Error> {
            self.0.push(value.serialize(ValueSerializer)?);
            Ok(())
        }
        fn end(self) -> Result<Value, Error> {
            Ok(Value::Array(self.0))
        }
    }

    impl ser::SerializeTuple for SeqSer {
        type Ok = Value;
        type Error = Error;
        fn serialize_element<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Error> {
            self.0.push(value.serialize(ValueSerializer)?);
            Ok(())
        }
        fn end(self) -> Result<Value, Error> {
            Ok(Value::Array(self.0))
        }
    }

    impl ser::SerializeTupleStruct for SeqSer {
        type Ok = Value;
        type Error = Error;
        fn serialize_field<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Error> {
            self.0.push(value.serialize(ValueSerializer)?);
            Ok(())
        }
        fn end(self) -> Result<Value, Error> {
            Ok(Value::Array(self.0))
        }
    }

    impl ser::SerializeTupleVariant for SeqSer {
        type Ok = Value;
        type Error = Error;
        fn serialize_field<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Error> {
            self.0.push(value.serialize(ValueSerializer)?);
            Ok(())
        }
        fn end(self) -> Result<Value, Error> {
            Ok(Value::Array(self.0))
        }
    }

    impl ser::SerializeMap for MapSer {
        type Ok = Value;
        type Error = Error;
        fn serialize_key<T: ?Sized + Serialize>(&mut self, key: &T) -> Result<(), Error> {
            match key.serialize(ValueSerializer)? {
                Value::Str(s) => {
                    self.next_key = Some(s);
                    Ok(())
                }
                _ => Err(Error("map key must be string".into())),
            }
        }
        fn serialize_value<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Error> {
            let k = self
                .next_key
                .take()
                .ok_or_else(|| Error("missing map key".into()))?;
            self.map.insert(k, value.serialize(ValueSerializer)?);
            Ok(())
        }
        fn end(self) -> Result<Value, Error> {
            Ok(Value::Object(self.map))
        }
    }

    impl ser::SerializeStruct for MapSer {
        type Ok = Value;
        type Error = Error;
        fn serialize_field<T: ?Sized + Serialize>(
            &mut self,
            key: &'static str,
            value: &T,
        ) -> Result<(), Error> {
            self.map
                .insert(key.to_string(), value.serialize(ValueSerializer)?);
            Ok(())
        }
        fn end(self) -> Result<Value, Error> {
            Ok(Value::Object(self.map))
        }
    }

    impl ser::SerializeStructVariant for MapSer {
        type Ok = Value;
        type Error = Error;
        fn serialize_field<T: ?Sized + Serialize>(
            &mut self,
            key: &'static str,
            value: &T,
        ) -> Result<(), Error> {
            self.map
                .insert(key.to_string(), value.serialize(ValueSerializer)?);
            Ok(())
        }
        fn end(self) -> Result<Value, Error> {
            Ok(Value::Object(self.map))
        }
    }

    impl ser::Serializer for ValueSerializer {
        type Ok = Value;
        type Error = Error;
        type SerializeSeq = SeqSer;
        type SerializeTuple = SeqSer;
        type SerializeTupleStruct = SeqSer;
        type SerializeTupleVariant = SeqSer;
        type SerializeMap = MapSer;
        type SerializeStruct = MapSer;
        type SerializeStructVariant = MapSer;

        fn serialize_bool(self, v: bool) -> Result<Value, Error> {
            Ok(Value::Bool(v))
        }
        fn serialize_i8(self, v: i8) -> Result<Value, Error> {
            Ok(Value::Int(v as i64))
        }
        fn serialize_i16(self, v: i16) -> Result<Value, Error> {
            Ok(Value::Int(v as i64))
        }
        fn serialize_i32(self, v: i32) -> Result<Value, Error> {
            Ok(Value::Int(v as i64))
        }
        fn serialize_i64(self, v: i64) -> Result<Value, Error> {
            Ok(Value::Int(v))
        }
        fn serialize_u8(self, v: u8) -> Result<Value, Error> {
            Ok(Value::Uint(v as u64))
        }
        fn serialize_u16(self, v: u16) -> Result<Value, Error> {
            Ok(Value::Uint(v as u64))
        }
        fn serialize_u32(self, v: u32) -> Result<Value, Error> {
            Ok(Value::Uint(v as u64))
        }
        fn serialize_u64(self, v: u64) -> Result<Value, Error> {
            Ok(Value::Uint(v))
        }
        fn serialize_f32(self, v: f32) -> Result<Value, Error> {
            Ok(Value::Float(v as f64))
        }
        fn serialize_f64(self, v: f64) -> Result<Value, Error> {
            Ok(Value::Float(v))
        }
        fn serialize_char(self, v: char) -> Result<Value, Error> {
            Ok(Value::Str(v.to_string()))
        }
        fn serialize_str(self, v: &str) -> Result<Value, Error> {
            Ok(Value::Str(v.to_string()))
        }
        fn serialize_bytes(self, v: &[u8]) -> Result<Value, Error> {
            Ok(Value::Array(v.iter().map(|&b| Value::Uint(b as u64)).collect()))
        }
        fn serialize_none(self) -> Result<Value, Error> {
            Ok(Value::Null)
        }
        fn serialize_some<T: ?Sized + Serialize>(self, value: &T) -> Result<Value, Error> {
            value.serialize(self)
        }
        fn serialize_unit(self) -> Result<Value, Error> {
            Ok(Value::Null)
        }
        fn serialize_unit_struct(self, _name: &'static str) -> Result<Value, Error> {
            Ok(Value::Null)
        }
        fn serialize_unit_variant(
            self,
            _name: &'static str,
            _idx: u32,
            variant: &'static str,
        ) -> Result<Value, Error> {
            Ok(Value::Str(variant.to_string()))
        }
        fn serialize_newtype_struct<T: ?Sized + Serialize>(
            self,
            _name: &'static str,
            value: &T,
        ) -> Result<Value, Error> {
            value.serialize(self)
        }
        fn serialize_newtype_variant<T: ?Sized + Serialize>(
            self,
            _name: &'static str,
            _idx: u32,
            variant: &'static str,
            value: &T,
        ) -> Result<Value, Error> {
            let mut map = BTreeMap::new();
            map.insert(variant.to_string(), value.serialize(self)?);
            Ok(Value::Object(map))
        }
        fn serialize_seq(self, len: Option<usize>) -> Result<SeqSer, Error> {
            Ok(SeqSer(Vec::with_capacity(len.unwrap_or(0))))
        }
        fn serialize_tuple(self, len: usize) -> Result<SeqSer, Error> {
            Ok(SeqSer(Vec::with_capacity(len)))
        }
        fn serialize_tuple_struct(self, _name: &'static str, len: usize) -> Result<SeqSer, Error> {
            Ok(SeqSer(Vec::with_capacity(len)))
        }
        fn serialize_tuple_variant(
            self,
            _name: &'static str,
            _idx: u32,
            _variant: &'static str,
            len: usize,
        ) -> Result<SeqSer, Error> {
            Ok(SeqSer(Vec::with_capacity(len)))
        }
        fn serialize_map(self, _len: Option<usize>) -> Result<MapSer, Error> {
            Ok(MapSer {
                map: BTreeMap::new(),
                next_key: None,
            })
        }
        fn serialize_struct(self, _name: &'static str, _len: usize) -> Result<MapSer, Error> {
            Ok(MapSer {
                map: BTreeMap::new(),
                next_key: None,
            })
        }
        fn serialize_struct_variant(
            self,
            _name: &'static str,
            _idx: u32,
            _variant: &'static str,
            _len: usize,
        ) -> Result<MapSer, Error> {
            Ok(MapSer {
                map: BTreeMap::new(),
                next_key: None,
            })
        }
    }

    struct VecSeqAccess(std::vec::IntoIter<Value>);

    impl<'de> SeqAccess<'de> for VecSeqAccess {
        type Error = Error;
        fn next_element_seed<T: DeserializeSeed<'de>>(
            &mut self,
            seed: T,
        ) -> Result<Option<T::Value>, Error> {
            match self.0.next() {
                Some(v) => seed.deserialize(v).map(Some),
                None => Ok(None),
            }
        }
    }

    struct BTreeMapAccess {
        iter: std::collections::btree_map::IntoIter<String, Value>,
        next_val: Option<Value>,
    }

    impl<'de> MapAccess<'de> for BTreeMapAccess {
        type Error = Error;
        fn next_key_seed<K: DeserializeSeed<'de>>(
            &mut self,
            seed: K,
        ) -> Result<Option<K::Value>, Error> {
            match self.iter.next() {
                Some((k, v)) => {
                    self.next_val = Some(v);
                    seed.deserialize(Value::Str(k)).map(Some)
                }
                None => Ok(None),
            }
        }
        fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, Error> {
            let v = self
                .next_val
                .take()
                .ok_or_else(|| Error("missing map value".into()))?;
            seed.deserialize(v)
        }
    }

    impl<'de> de::Deserializer<'de> for Value {
        type Error = Error;

        fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
            match self {
                Value::Null => visitor.visit_unit(),
                Value::Bool(b) => visitor.visit_bool(b),
                Value::Int(n) => visitor.visit_i64(n),
                Value::Uint(n) => visitor.visit_u64(n),
                Value::Float(f) => visitor.visit_f64(f),
                Value::Str(s) => visitor.visit_string(s),
                Value::Array(arr) => visitor.visit_seq(VecSeqAccess(arr.into_iter())),
                Value::Object(map) => visitor.visit_map(BTreeMapAccess {
                    iter: map.into_iter(),
                    next_val: None,
                }),
            }
        }

        fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
            match self {
                Value::Null => visitor.visit_none(),
                other => visitor.visit_some(other),
            }
        }

        fn deserialize_enum<V: Visitor<'de>>(
            self,
            _name: &'static str,
            _variants: &'static [&'static str],
            visitor: V,
        ) -> Result<V::Value, Error> {
            match self {
                Value::Str(s) => visitor.visit_enum(s.into_deserializer()),
                other => Err(Error(format!("expected enum string, got {other:?}"))),
            }
        }

        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 u8 u16 u32 u64 f32 f64 char str string bytes
            byte_buf unit unit_struct newtype_struct seq tuple tuple_struct
            map struct identifier ignored_any
        }
    }
}

#[cfg(feature = "serde")]
#[test]
fn serde_roundtrip_and_metadata_extensibility() {
    // 1. Empty metadata must be omitted from serialized JSON (Addendum #433).
    let target_empty = sample_target(BTreeMap::new());
    let json_empty = mini_json::to_string(&target_empty).expect("serialize empty metadata");
    assert!(
        !json_empty.contains("\"metadata\""),
        "empty metadata must be omitted from JSON: {json_empty}"
    );
    assert!(json_empty.contains("\"surfaceKind\":\"blitzDom\""));
    assert!(json_empty.contains("\"domId\":\"submit-btn\""));
    let decoded_empty: TargetDescriptor =
        mini_json::from_str(&json_empty).expect("deserialize empty metadata");
    assert_eq!(decoded_empty, target_empty);
    assert!(decoded_empty.metadata.is_empty());

    // 2. Populated metadata roundtrips intact.
    let mut meta = BTreeMap::new();
    meta.insert("component.version".into(), "2".into());
    meta.insert("theme.token".into(), "surface.elevated".into());
    let target_meta = sample_target(meta);
    let json_meta = mini_json::to_string(&target_meta).expect("serialize populated metadata");
    assert!(json_meta.contains("\"metadata\":{"));
    assert!(json_meta.contains("\"component.version\":\"2\""));
    assert!(json_meta.contains("\"theme.token\":\"surface.elevated\""));
    let decoded_meta: TargetDescriptor =
        mini_json::from_str(&json_meta).expect("deserialize populated metadata");
    assert_eq!(decoded_meta, target_meta);

    // 3. LensEventEnvelope roundtrips for every LensEvent variant with tagged payload format.
    let session = Session {
        id: "sess-001".into(),
        title: "Checkout Audit".into(),
        surface_kind: SurfaceKind::EmbeddedInlay,
        host_pid: Some(4242),
        url_or_window: "MainWindow".into(),
        status: SessionStatus::Active,
        created_at_ms: 1_000,
        updated_at_ms: 1_500,
        capabilities: Vec::new(),
        control_endpoint: None,
    };

    let mut ann = sample_annotation(AnnotationStatus::Acknowledged);
    ann.target = target_meta.clone();

    let msg = ThreadMessage {
        id: "msg-01".into(),
        role: MessageRole::Agent,
        content: "Investigating hover token.".into(),
        timestamp_ms: 2_000,
    };

    let events = vec![
        LensEvent::SessionCreated(session.clone()),
        LensEvent::SessionUpdated(Session {
            status: SessionStatus::Approved,
            host_pid: None,
            ..session
        }),
        LensEvent::PickerModeChanged { enabled: true },
        LensEvent::TargetSelected {
            target: Some(target_meta),
        },
        LensEvent::TargetSelected { target: None },
        LensEvent::AnnotationCreated(ann.clone()),
        LensEvent::AnnotationUpdated(ann),
        LensEvent::AnnotationDeleted {
            annotation_id: "ann-001".into(),
        },
        LensEvent::ThreadMessageAdded {
            annotation_id: "ann-001".into(),
            message: msg,
        },
    ];

    for (idx, event) in events.into_iter().enumerate() {
        let env = LensEventEnvelope::new(idx as u64 + 1, "sess-001".into(), 3_000 + idx as u64, event);
        let encoded = mini_json::to_string(&env).expect("serialize envelope");
        assert!(encoded.contains("\"protocolVersion\":1"));
        assert!(encoded.contains("\"type\":"));
        assert!(encoded.contains("\"payload\":"));
        let decoded: LensEventEnvelope =
            mini_json::from_str(&encoded).expect("deserialize envelope");
        assert_eq!(decoded, env);
    }

    // Verify camelCase struct-variant field naming explicitly.
    let del_env = LensEventEnvelope::new(
        99,
        "sess-001".into(),
        9_999,
        LensEvent::AnnotationDeleted {
            annotation_id: "ann-009".into(),
        },
    );
    let del_json = mini_json::to_string(&del_env).expect("serialize deleted");
    assert!(del_json.contains("\"type\":\"annotationDeleted\""));
    assert!(del_json.contains("\"annotationId\":\"ann-009\""));
}

#[test]
fn surface_kind_and_command_error_code_display() {
    assert_eq!(SurfaceKind::BlitzDom.as_str(), "blitz-dom");
    assert_eq!(SurfaceKind::WebDom.as_str(), "web-dom");
    assert_eq!(SurfaceKind::CustomSurface.as_str(), "custom-surface");
    assert_eq!(SurfaceKind::EmbeddedInlay.as_str(), "embedded-inlay");
    assert_eq!(SurfaceKind::Unknown.as_str(), "unknown");
    assert_eq!(SurfaceKind::CustomSurface.to_string(), "custom-surface");
    assert_eq!(SurfaceKind::EmbeddedInlay.to_string(), "embedded-inlay");
    assert_eq!(SurfaceKind::Unknown.to_string(), "unknown");

    let codes = [
        (LensCommandErrorCode::Unsupported, "unsupported"),
        (LensCommandErrorCode::NotFound, "not-found"),
        (LensCommandErrorCode::InvalidParams, "invalid-params"),
        (LensCommandErrorCode::Busy, "busy"),
        (LensCommandErrorCode::Timeout, "timeout"),
        (LensCommandErrorCode::Disconnected, "disconnected"),
        (LensCommandErrorCode::Internal, "internal"),
        (LensCommandErrorCode::Unknown, "unknown"),
    ];
    for (code, expected) in codes {
        assert_eq!(code.as_str(), expected);
        assert_eq!(code.to_string(), expected);
    }

    let err = LensCommandError::new(LensCommandErrorCode::Busy, "document locked");
    assert_eq!(err.to_string(), "busy: document locked");
    let err_obj: &dyn core::error::Error = &err;
    assert_eq!(err_obj.to_string(), "busy: document locked");
}

#[cfg(feature = "serde")]
#[test]
fn forward_compat_surface_kind_and_legacy_session_serde() {
    // 1. Unknown surfaceKind string deserializes to SurfaceKind::Unknown (forward-safe replay).
    let unknown_surface: SurfaceKind =
        mini_json::from_str("\"future-surface\"").expect("deserialize unknown surfaceKind");
    assert_eq!(unknown_surface, SurfaceKind::Unknown);

    // Known neutral surface kinds roundtrip in camelCase.
    for kind in [
        SurfaceKind::BlitzDom,
        SurfaceKind::WebDom,
        SurfaceKind::CustomSurface,
        SurfaceKind::EmbeddedInlay,
        SurfaceKind::Unknown,
    ] {
        let encoded = mini_json::to_string(&kind).expect("serialize surfaceKind");
        let decoded: SurfaceKind = mini_json::from_str(&encoded).expect("deserialize surfaceKind");
        assert_eq!(decoded, kind);
    }

    // 2. Unknown LensCommandErrorCode string deserializes to LensCommandErrorCode::Unknown.
    let unknown_code: LensCommandErrorCode =
        mini_json::from_str("\"futureErrorCode\"").expect("deserialize unknown error code");
    assert_eq!(unknown_code, LensCommandErrorCode::Unknown);

    // 3. Legacy v0.1.1 Session JSON omitting capabilities and controlEndpoint deserializes cleanly.
    let legacy_session_json = concat!(
        "{",
        "\"id\":\"sess-legacy\",",
        "\"title\":\"Legacy App\",",
        "\"surfaceKind\":\"blitzDom\",",
        "\"urlOrWindow\":\"Main\",",
        "\"status\":\"active\",",
        "\"createdAtMs\":100,",
        "\"updatedAtMs\":200",
        "}"
    );
    let legacy: Session =
        mini_json::from_str(legacy_session_json).expect("deserialize legacy Session");
    assert_eq!(legacy.id, "sess-legacy");
    assert_eq!(legacy.surface_kind, SurfaceKind::BlitzDom);
    assert!(legacy.capabilities.is_empty());
    assert!(legacy.control_endpoint.is_none());

    // Empty capabilities and None control_endpoint are omitted when serializing.
    let minimal_json = mini_json::to_string(&legacy).expect("serialize minimal Session");
    assert!(
        !minimal_json.contains("\"capabilities\""),
        "empty capabilities must be omitted: {minimal_json}"
    );
    assert!(
        !minimal_json.contains("\"controlEndpoint\""),
        "None controlEndpoint must be omitted: {minimal_json}"
    );

    // 4. Populated capabilities and ControlEndpoint roundtrip intact.
    let full_session = Session {
        capabilities: vec!["inspect".into(), "capture".into()],
        control_endpoint: Some(ControlEndpoint {
            kind: "blitz-host".into(),
            address: Some("/tmp/blitz-host/inst-1.sock".into()),
            instance_id: Some("inst-1".into()),
            renderer: Some("custom-renderer".into()),
            pid: Some(9876),
        }),
        ..legacy
    };
    let full_json = mini_json::to_string(&full_session).expect("serialize full Session");
    assert!(full_json.contains("\"capabilities\":[\"inspect\",\"capture\"]"));
    assert!(full_json.contains("\"controlEndpoint\":{"));
    assert!(full_json.contains("\"instanceId\":\"inst-1\""));
    let decoded_full: Session =
        mini_json::from_str(&full_json).expect("deserialize full Session");
    assert_eq!(decoded_full, full_session);

    // ControlEndpoint with only required `kind` omits optional fields and deserializes cleanly.
    let sparse_ep = ControlEndpoint {
        kind: "cdp".into(),
        address: None,
        instance_id: None,
        renderer: None,
        pid: None,
    };
    let sparse_ep_json = mini_json::to_string(&sparse_ep).expect("serialize sparse endpoint");
    assert_eq!(sparse_ep_json, "{\"kind\":\"cdp\"}");
    let decoded_ep: ControlEndpoint =
        mini_json::from_str(&sparse_ep_json).expect("deserialize sparse endpoint");
    assert_eq!(decoded_ep, sparse_ep);
}

#[cfg(feature = "serde")]
#[test]
fn command_protocol_serde_roundtrip() {
    let target = sample_target(BTreeMap::new());
    let mut child = sample_target(BTreeMap::new());
    child.node_id = 43;
    child.tag = "span".into();
    child.surface_kind = SurfaceKind::CustomSurface;

    // 1. All 6 LensCommand variants wrapped in LensCommandEnvelope roundtrip via mini_json.
    let commands = vec![
        LensCommand::InspectTree {
            root_node_id: Some(1),
            surface_id: Some("win-main".into()),
            max_depth: Some(4),
            max_nodes: Some(256),
        },
        LensCommand::InspectTree {
            root_node_id: None,
            surface_id: None,
            max_depth: None,
            max_nodes: None,
        },
        LensCommand::QueryTargets {
            selector: Some("button.btn-primary".into()),
            text: Some("Submit".into()),
            role: Some("button".into()),
            tag: Some("button".into()),
            surface_id: Some("win-main".into()),
            limit: Some(10),
        },
        LensCommand::HitTest { x: 140.5, y: 260.25 },
        LensCommand::Highlight {
            node_id: Some(42),
            surface_id: Some("win-main".into()),
            inlay_slot_id: Some("slot-0".into()),
        },
        LensCommand::Highlight {
            node_id: None,
            surface_id: None,
            inlay_slot_id: None,
        },
        LensCommand::SelectTarget {
            node_id: Some(42),
            surface_id: Some("win-main".into()),
            inlay_slot_id: None,
        },
        LensCommand::Capture {
            node_id: Some(42),
            surface_id: Some("win-main".into()),
            inlay_slot_id: Some("slot-0".into()),
            clip: Some(Rect::new(10.0, 20.0, 300.0, 200.0)),
            include_overlay: true,
        },
        LensCommand::Capture {
            node_id: None,
            surface_id: None,
            inlay_slot_id: None,
            clip: None,
            include_overlay: false,
        },
    ];

    for (idx, cmd) in commands.into_iter().enumerate() {
        let env = LensCommandEnvelope::new(
            format!("req-{idx}"),
            "sess-001".into(),
            10_000 + idx as u64,
            if idx % 2 == 0 { Some(5_000) } else { None },
            cmd,
        );
        assert_eq!(env.protocol_version, PROTOCOL_VERSION);
        let encoded = mini_json::to_string(&env).expect("serialize LensCommandEnvelope");
        assert!(encoded.contains("\"protocolVersion\":1"));
        assert!(encoded.contains("\"requestId\":"));
        assert!(encoded.contains("\"type\":"));
        assert!(encoded.contains("\"payload\":"));
        let decoded: LensCommandEnvelope =
            mini_json::from_str(&encoded).expect("deserialize LensCommandEnvelope");
        assert_eq!(decoded, env);
    }

    // Verify camelCase tag and field naming on Capture.
    let capture_env = LensCommandEnvelope::new(
        "req-cap".into(),
        "sess-001".into(),
        12_345,
        Some(8_000),
        LensCommand::Capture {
            node_id: Some(42),
            surface_id: None,
            inlay_slot_id: Some("slot-1".into()),
            clip: None,
            include_overlay: false,
        },
    );
    let capture_json = mini_json::to_string(&capture_env).expect("serialize capture command");
    assert!(capture_json.contains("\"type\":\"capture\""));
    assert!(capture_json.contains("\"nodeId\":42"));
    assert!(capture_json.contains("\"inlaySlotId\":\"slot-1\""));
    assert!(
        !capture_json.contains("\"includeOverlay\""),
        "default false includeOverlay should be omitted: {capture_json}"
    );

    // 2. All 6 LensCommandPayload variants wrapped in LensCommandResult::ok roundtrip via mini_json.
    let artifact = CaptureArtifactRef {
        artifact_id: "art-1700000000-1-abcd".into(),
        file_path: "/tmp/lens-hub/artifacts/art-1700000000-1-abcd.png".into(),
        width: 1280,
        height: 720,
        bytes: 48_192,
    };
    let artifact_json = mini_json::to_string(&artifact).expect("serialize CaptureArtifactRef");
    assert!(artifact_json.contains("\"artifactId\":\"art-1700000000-1-abcd\""));
    assert!(artifact_json.contains("\"filePath\":"));
    let decoded_artifact: CaptureArtifactRef =
        mini_json::from_str(&artifact_json).expect("deserialize CaptureArtifactRef");
    assert_eq!(decoded_artifact, artifact);

    let tree_root = TreeNodeSnapshot::new(
        target.clone(),
        vec![TreeNodeSnapshot::new(child.clone(), Vec::new())],
    );

    let payloads = vec![
        LensCommandPayload::Tree {
            roots: vec![tree_root],
            truncated: true,
        },
        LensCommandPayload::Tree {
            roots: Vec::new(),
            truncated: false,
        },
        LensCommandPayload::Targets {
            targets: vec![target.clone(), child],
        },
        LensCommandPayload::Hit {
            target: Some(target.clone()),
        },
        LensCommandPayload::Hit { target: None },
        LensCommandPayload::Highlight {
            target: Some(target.clone()),
        },
        LensCommandPayload::Highlight { target: None },
        LensCommandPayload::Selection {
            target: Some(target),
        },
        LensCommandPayload::Selection { target: None },
        LensCommandPayload::Capture(artifact),
    ];

    for (idx, payload) in payloads.into_iter().enumerate() {
        let res = LensCommandResult::ok(
            format!("req-ok-{idx}"),
            "sess-001".into(),
            20_000 + idx as u64,
            payload,
        );
        assert!(res.ok);
        assert_eq!(res.protocol_version, PROTOCOL_VERSION);
        assert!(res.payload.is_some());
        assert!(res.error.is_none());

        let encoded = mini_json::to_string(&res).expect("serialize LensCommandResult::ok");
        assert!(encoded.contains("\"ok\":true"));
        assert!(!encoded.contains("\"error\""));
        let decoded: LensCommandResult =
            mini_json::from_str(&encoded).expect("deserialize LensCommandResult::ok");
        assert_eq!(decoded, res);
    }

    // 3. LensCommandResult::err roundtrips cleanly for every LensCommandErrorCode.
    for code in [
        LensCommandErrorCode::Unsupported,
        LensCommandErrorCode::NotFound,
        LensCommandErrorCode::InvalidParams,
        LensCommandErrorCode::Busy,
        LensCommandErrorCode::Timeout,
        LensCommandErrorCode::Disconnected,
        LensCommandErrorCode::Internal,
        LensCommandErrorCode::Unknown,
    ] {
        let res = LensCommandResult::err(
            "req-err".into(),
            "sess-001".into(),
            30_000,
            LensCommandError::new(code, format!("failed: {code}")),
        );
        assert!(!res.ok);
        assert!(res.payload.is_none());
        assert!(res.error.is_some());

        let encoded = mini_json::to_string(&res).expect("serialize LensCommandResult::err");
        assert!(encoded.contains("\"ok\":false"));
        assert!(!encoded.contains("\"payload\""));
        let decoded: LensCommandResult =
            mini_json::from_str(&encoded).expect("deserialize LensCommandResult::err");
        assert_eq!(decoded, res);
    }
}
