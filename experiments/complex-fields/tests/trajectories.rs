use gwu_complex_fields::{Complex64, STEPS, Stop, Trajectory, displacement, parse, velocity};

// 在相同的数学参数上逐点比较，包含发射点与终点。
fn check(trace: &Trajectory, expected: impl Fn(f64) -> Complex64, tolerance: f64) {
    assert_eq!(trace.stop, Stop::ParameterLimit);
    assert_eq!(trace.samples.len(), STEPS + 1);
    let mut max_error = 0.0_f64;
    for (n, sample) in trace.samples.iter().enumerate() {
        let t = n as f64 / STEPS as f64;
        assert_eq!(sample.t, t);
        let error = (sample.position - expected(t)).norm();
        assert!(error <= tolerance, "t={t} 时位置误差为 {error:e}");
        max_error = max_error.max(error);
    }
    println!("{} 点最大位置误差 {max_error:e}", trace.samples.len());
}

#[test]
fn same_i_stays_put_or_moves_up() {
    let field = parse("i").unwrap();
    check(
        &displacement(Complex64::ZERO, &field),
        |_| Complex64::ZERO,
        0.0,
    );
    check(
        &velocity(Complex64::ZERO, &field),
        |t| Complex64::new(0.0, t),
        0.0,
    );
}

#[test]
fn constant_velocity_preserves_speed_and_origin() {
    let a = Complex64::new(2.0, -3.0);
    let field = parse("1 + 2*i").unwrap();
    check(&displacement(a, &field), |_| a, 0.0);
    check(
        &velocity(a, &field),
        |t| Complex64::new(2.0 + t, -3.0 + 2.0 * t),
        0.0,
    );
}

#[test]
fn same_rotation_maps_a_ray_or_integrates_a_circle() {
    let field = parse("i*z").unwrap();
    check(
        &displacement(Complex64::ONE, &field),
        |t| Complex64::new(1.0, t),
        0.0,
    );
    check(
        &velocity(Complex64::ONE, &field),
        |t| Complex64::new(t.cos(), t.sin()),
        1e-10,
    );
    check(&velocity(Complex64::ZERO, &field), |_| Complex64::ZERO, 0.0);
}

#[test]
fn translating_the_mapping_preserves_the_anchored_path() {
    let a = Complex64::new(2.0, 3.0);
    for text in ["i*z", "i*z + 7"] {
        let field = parse(text).unwrap();
        check(
            &displacement(a, field),
            |t| Complex64::new(2.0, 3.0 + t),
            0.0,
        );
    }
}

#[test]
fn a_turning_point_does_not_end_or_reorder_the_path() {
    let a = Complex64::new(-0.5, 0.0);
    let field = parse("z*z").unwrap();
    check(&displacement(a, field), |t| a + (t * t - t), 0.0);
}

#[test]
fn disagreeing_steps_stop_before_the_pole() {
    // Z' = Z²，Z(0) = 2 的解 2/(1-2t) 在 t = 0.5 发散。
    let field = parse("z*z").unwrap();
    let trace = velocity(Complex64::from(2.0), field);
    assert_eq!(trace.stop, Stop::StepMismatch);
    assert!(trace.samples.len() > 1);
    for point in trace.samples {
        assert!(point.t < 0.5);
        let expected = 2.0 / (1.0 - 2.0 * point.t);
        assert!((point.position - expected).norm() < 1e-6 * expected);
    }
}

#[test]
fn large_finite_coordinates_do_not_mask_step_disagreement() {
    let origin = Complex64::new(1.4e308, 1.4e308);
    let trace = velocity(origin, |z| {
        if z.re <= origin.re {
            Complex64::from(1e308)
        } else {
            Complex64::ZERO
        }
    });
    assert_eq!(trace.stop, Stop::StepMismatch);
    assert_eq!(trace.samples.len(), 1);
    assert_eq!(trace.samples[0].position, origin);
}

#[test]
fn non_finite_values_never_enter_the_output() {
    let a = Complex64::new(f64::MAX, 0.0);
    let field = parse("z*z").unwrap();
    let mapped = displacement(a, &field);
    assert_eq!(mapped.stop, Stop::NonFinite);
    assert!(mapped.samples.is_empty());
    let integrated = velocity(a, &field);
    assert_eq!(integrated.stop, Stop::NonFinite);
    assert_eq!(integrated.samples.len(), 1);
    assert_eq!(integrated.samples[0].position, a);
}

#[test]
fn field_grammar_supports_grouping_and_signed_decimals() {
    let field = parse(" -0.5 * (z - i) + 2 ").unwrap();
    assert_eq!(field(Complex64::new(2.0, 3.0)), Complex64::new(1.0, -1.0));
    for text in ["", "2i", "i*", "i+()", "(z", "i)", "NaN", "2.3.4"] {
        assert!(parse(text).is_err(), "{text}");
    }
    assert!(parse(&"-".repeat(257)).is_err());
    assert_eq!(
        parse("i+　π").err().unwrap(),
        "第 4 个字符处预期为实数、i、z 或左括号 ("
    );
}
