//! 练习场里常见的 (1 + exp(2000))^-1 在求倒数之前就超出了 f64。
//! 普通运算仍用 f64。只在中间结果超出量程时保留符号与绝对值的对数，
//! 不把无穷大当作普通数参与后续运算，也不对无定义的表达式做代数消去。

#[derive(Clone, Copy)]
pub(super) enum Value {
    Number(f64),
    Scaled { sign: f64, log: f64 },
}

impl Value {
    fn scaled(sign: f64, log: f64) -> Option<Self> {
        // 双重指数可能连对数都超出量程。保留方向，直到结果回到量程内；
        // 例如 exp(-exp(2000)) 在最终取值时舍入为 0。无法判断的抵消仍报错。
        if log.is_nan() {
            return None;
        }
        let value = sign * log.exp();
        Some(if value.is_normal() {
            Self::Number(value)
        } else {
            Self::Scaled { sign, log }
        })
    }

    pub fn exp(self) -> Option<Self> {
        let exponent = match self {
            Self::Number(n) => n,
            Self::Scaled { sign, log } => sign * log.exp(),
        };
        Self::scaled(1., exponent)
    }

    pub fn finish(self) -> Option<f64> {
        match self {
            Self::Number(n) => Some(n),
            Self::Scaled { sign, log } if log < 0. => Some(sign * log.exp()),
            _ => None,
        }
    }

    pub fn neg(self) -> Self {
        match self {
            Self::Number(n) => Self::Number(-n),
            Self::Scaled { sign, log } => Self::Scaled { sign: -sign, log },
        }
    }

    // 仅对非零值调用。
    fn parts(self) -> (f64, f64) {
        match self {
            Self::Number(n) => (n.signum(), n.abs().ln()),
            Self::Scaled { sign, log } => (sign, log),
        }
    }

    pub fn add(self, rhs: Self) -> Option<Self> {
        if let (Self::Number(a), Self::Number(b)) = (self, rhs) {
            let sum = a + b;
            if sum.is_finite() {
                return Some(Self::Number(sum));
            }
        }
        if matches!(self, Self::Number(0.)) {
            return Some(rhs);
        }
        if matches!(rhs, Self::Number(0.)) {
            return Some(self);
        }
        // 先提出绝对值较大的一项。异号且对数无法区分时，剩余量不可判定。
        let (mut big, mut small) = (self.parts(), rhs.parts());
        if small.1 > big.1 {
            std::mem::swap(&mut big, &mut small);
        }
        if big.1 == small.1 {
            return if big.0 == small.0 {
                Self::scaled(big.0, big.1 + std::f64::consts::LN_2)
            } else {
                None
            };
        }
        let ratio = big.0 * small.0 * (small.1 - big.1).exp();
        Self::scaled(big.0, big.1 + ratio.ln_1p())
    }

    pub fn product(self, rhs: Self, divide: bool) -> Option<Self> {
        if matches!(rhs, Self::Number(0.)) {
            return (!divide).then_some(Self::Number(0.));
        }
        if matches!(self, Self::Number(0.)) {
            return Some(self);
        }
        if let (Self::Number(a), Self::Number(b)) = (self, rhs) {
            let n = if divide { a / b } else { a * b };
            if n.is_normal() {
                return Some(Self::Number(n));
            }
        }
        let (s, a) = self.parts();
        let (t, b) = rhs.parts();
        Self::scaled(s * t, if divide { a - b } else { a + b })
    }

    pub fn pow(self, exponent: Self) -> Option<Self> {
        // 指数也可能超出 f64。特别小但非零的指数仍需按符号判断零底数。
        let exponent = match exponent {
            Self::Number(0.) => return Some(Self::Number(1.)),
            Self::Number(n) => n,
            Self::Scaled { sign, log } => {
                if matches!(self, Self::Number(0.)) {
                    return (sign > 0.).then_some(Self::Number(0.));
                }
                let (base_sign, base_log) = self.parts();
                if base_sign < 0. {
                    return None; // 无法确认指数是整数并判断奇偶性。
                }
                if base_log == 0. {
                    return Some(Self::Number(1.));
                }
                let product = sign * base_log.signum() * (log + base_log.abs().ln()).exp();
                return Self::scaled(1., product);
            }
        };
        if let Self::Number(base) = self {
            let power = base.powf(exponent);
            if power.is_normal() || power == 0. && base == 0. {
                return Some(Self::Number(power));
            }
            if base == 0. || power.is_nan() {
                return None;
            }
        }
        let (sign, log) = self.parts();
        if sign < 0. && exponent.fract() != 0. {
            return None;
        }
        let negative = sign < 0. && exponent % 2. != 0.;
        Self::scaled(if negative { -1. } else { 1. }, log * exponent)
    }
}
