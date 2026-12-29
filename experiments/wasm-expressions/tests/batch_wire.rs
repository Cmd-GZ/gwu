use gwu_wasm_host::{Cache, Guest};
use std::path::Path;

const CAPACITY: usize = 32 * 1024;
type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

fn evaluator() -> Result<Guest> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/guests/real.wasm");
    Cache::new().bind(&std::fs::read(path)?, "gwu_eval_postfix_v1")
}

fn request(points: &[(f64, f64)], program: &str) -> Vec<u8> {
    let mut bytes = (points.len() as u32).to_le_bytes().to_vec();
    for (x, y) in points {
        bytes.extend(x.to_le_bytes());
        bytes.extend(y.to_le_bytes());
    }
    bytes.extend_from_slice(program.as_bytes());
    bytes
}

fn finite(value: f64) -> [u8; 9] {
    let mut record = [0; 9];
    record[1..].copy_from_slice(&value.to_le_bytes());
    record
}

#[test]
fn non_finite_results_are_local_to_the_point() -> Result {
    let guest = evaluator()?;
    assert_eq!(guest.call_bytes(&[], 2, CAPACITY)?, b"samples/v1");
    // 1 + y/x。除零时栈里还剩常数 1，下一点必须从空栈开始。
    let input = request(
        &[(2., 5.), (0., 1.), (0.5, f64::MAX), (-2., 5.)],
        "#1 @coord_y/0 @coord_x/0 @quotient/2 @sum/2",
    );
    let invalid = [1, 0, 0, 0, 0, 0, 0, 0, 0];
    let expected = [finite(3.5), invalid, invalid, finite(-1.5)].concat();
    assert_eq!(guest.call_bytes(&input, 2, CAPACITY)?, expected);
    Ok(())
}

#[test]
fn smallest_and_largest_batches_preserve_order_and_record_size() -> Result {
    let guest = evaluator()?;
    for n in [1, 513] {
        let points: Vec<_> = (0..n).map(|i| (f64::from(i), 0.)).collect();
        let input = request(&points, "#1 @coord_x/0 @sum/2");
        let reply = guest.call_bytes(&input, 2, CAPACITY)?;
        assert_eq!(reply.len(), points.len() * 9);
        for (record, (x, _)) in reply.as_chunks::<9>().0.iter().zip(points) {
            assert_eq!(*record, finite(x + 1.));
        }
    }
    Ok(())
}

#[test]
fn malformed_batches_fail_as_a_whole() -> Result {
    let guest = evaluator()?;
    let point = [(1., 2.)];
    for bad in [
        vec![1, 0, 0],
        1u32.to_le_bytes().to_vec(),
        request(&[], "#1"),
        request(&[(0., 0.); 514], "#1"),
        request(&[(f64::NAN, 0.)], "#1"),
        request(&[(0., 0.), (1., f64::INFINITY)], "#1"),
        request(&point, ""),
        request(&point, "#1\0"),
        request(&point, "#1 @sum/2"),
        request(&point, "#1 #2"),
        request(&point, "@missing/0"),
    ] {
        assert!(guest.call_bytes(&bad, 2, CAPACITY).is_err(), "{bad:?}");
    }
    Ok(())
}
