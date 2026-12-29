//! GWX 复数轨迹原型。两个求值器都接受复平面上的函数，调用方可以
//! 共用一次解析得到的函数，也可以直接提供自己的映射。
//!
//! 例如，给速度场提供 V(z) = Re(z)，从 (2, 3) 出发时解析解为 (2eᵗ, 3)。
//! 这条调用路径无需给表达式语法添加 Re。
//!
//! ```
//! use gwu_complex_fields::{Complex64, Stop, velocity};
//!
//! let origin = Complex64::new(2.0, 3.0);
//! let path = velocity(origin, |z| Complex64::from(z.re));
//! assert_eq!(path.stop, Stop::ParameterLimit);
//! for point in path.samples {
//!     let expected = Complex64::new(2.0 * point.t.exp(), 3.0);
//!     assert!((point.position - expected).norm() < 1e-10);
//! }
//! ```

mod expression;
mod trajectory;

pub use expression::{Unary, parse, parse_with, valid_function_name};
pub use num_complex::Complex64;
pub use trajectory::{STEPS, Sample, Stop, Trajectory, displacement, velocity};
