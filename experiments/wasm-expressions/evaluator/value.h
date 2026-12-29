// 与原生实数求值器对照。仅对超出正常量程的中间值保存符号和绝对值的对数。
// 非法运算立即产生 NaN，调用者在下一条指令执行前拒绝它。
#pragma once
#include <math.h>
#include <stdbool.h>

typedef struct {
    double value;       // 普通实数，或对数表示中的符号 ±1
    double log_abs;
    bool scaled;
} Value;

static Value real(double n) { return (Value){n, 0, false}; }

static Value scaled(double sign, double logarithm) {
    if (isnan(logarithm)) return real(NAN);
    double n = sign * exp(logarithm);
    if (isnormal(n)) return real(n);
    return (Value){sign, logarithm, true};
}

static double finish(Value v) {
    return v.scaled ? v.value * exp(v.log_abs) : v.value;
}

static Value negate(Value v) {
    v.value = -v.value;
    return v;
}

// 仅对非零值调用。
static double magnitude(Value v) {
    return v.scaled ? v.log_abs : log(fabs(v.value));
}

static Value plus(Value a, Value b) {
    // 复合函数也会直接调用这些运算，不能让 fmax 或乘零吞掉前一步的 NaN。
    if (!isfinite(a.value) || !isfinite(b.value)) return real(NAN);
    if (!a.scaled && !b.scaled && isfinite(a.value + b.value)) return real(a.value + b.value);
    if (!a.value) return b;
    if (!b.value) return a;
    double x = magnitude(a), y = magnitude(b);
    double s = copysign(1, a.value), t = copysign(1, b.value);
    // 异号且量级完全相同时已无法可靠判断抵消的余量。
    if (x == y) return s == t ? scaled(s, x + log(2)) : real(NAN);
    double large = fmax(x, y), small = fmin(x, y);
    return scaled(x > y ? s : t, large + log1p(s * t * exp(small - large)));
}

static Value times(Value a, Value b, bool divide) {
    if (!isfinite(a.value) || !isfinite(b.value)) return real(NAN);
    if (!b.value) return real(divide ? NAN : 0);
    if (!a.value) return a;
    if (!a.scaled && !b.scaled) {
        double n = divide ? a.value / b.value : a.value * b.value;
        if (isnormal(n)) return real(n);
    }
    double x = magnitude(a), y = magnitude(b);
    return scaled(copysign(1, a.value) * copysign(1, b.value), divide ? x - y : x + y);
}

static Value raise_to(Value base, Value exponent) {
    if (!exponent.value) return real(1);
    if (exponent.scaled) {
        if (!base.value) return real(exponent.value > 0 ? 0 : NAN);
        if (base.value < 0) return real(NAN);
        double x = magnitude(base);
        if (!x) return real(1);
        return scaled(1, exponent.value * copysign(1, x) * exp(exponent.log_abs + log(fabs(x))));
    }
    double n = exponent.value;
    if (!base.scaled) {
        double v = pow(base.value, n);
        if (isnormal(v) || (v == 0 && !base.value)) return real(v);
        if (!base.value || isnan(v)) return real(NAN);
    }
    if (base.value < 0 && trunc(n) != n) return real(NAN);
    return scaled(base.value < 0 && fmod(n, 2) != 0 ? -1 : 1, magnitude(base) * n);
}

static Value rounded_down(Value a) {
    if (!a.scaled) return real(floor(a.value));
    // 极小负数即使舍入后为 -0，仍严格位于 (-1, 0)。
    if (a.log_abs < 0) return real(a.value < 0 ? -1 : 0);
    return a;
}

static Value less(Value a, Value b) {
    if ((!a.scaled && !b.scaled) || !a.value || !b.value || signbit(a.value) != signbit(b.value))
        return real(a.value < b.value);
    double x = magnitude(a), y = magnitude(b);
    // 两个同号数的对数都向同一方向溢出，大小关系已经丢失。
    if (x == y && !isfinite(x)) return real(NAN);
    return real(a.value < 0 ? x > y : x < y);
}

#ifdef GWU_EXTRA
static Value average(Value a, Value b) {
    // 尽量先相加，让一对相反的次正规数在转为对数之前抵消。
    if (!a.scaled && !b.scaled && !isfinite(a.value + b.value))
        return real(a.value * 0.5 + b.value * 0.5);
    return times(plus(a, b), real(0.5), false);
}

static Value interpolate(Value a, Value b, Value t) {
    if (!t.value) return a;
    if (!t.scaled && t.value == 1) return b;
    if (!t.scaled && t.value == 0.5) return average(a, b);
    // 区间内遇到超量程的端点或差值时用加权和，普通数仍按差值插值。
    bool interior = t.value > 0 && (t.scaled ? t.log_abs < 0 : t.value < 1);
    if (interior && (a.scaled || b.scaled || !isfinite(b.value - a.value)))
        return plus(times(a, plus(real(1), negate(t)), false), times(b, t, false));
    return plus(a, times(plus(b, negate(a)), t, false));
}
#endif
