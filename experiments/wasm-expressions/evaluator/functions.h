// 这个样本的函数实现随求值模块一起编译。名字只供宿主做绑定。
// 玩家能用的记法和优先级完全来自函数包的 JSON。
#pragma once
#include "value.h"

typedef Value (*Operation)(const Value *args, const double *point);
typedef struct {
    const char *signature;
    unsigned arity;
    Operation apply;
} Function;

#define OP(name, value) \
    static Value name(const Value *a, const double *p) { \
        (void)a; (void)p; \
        return (value); \
    }

OP(coord_x, real(p[0]))
OP(coord_y, real(p[1]))
OP(euler, real(exp(1.0)))
OP(circle_pi, real(acos(-1.0)))
OP(negative, negate(a[0]))
OP(sum, plus(a[0], a[1]))
OP(difference, plus(a[0], negate(a[1])))
OP(product, times(a[0], a[1], false))
OP(quotient, times(a[0], a[1], true))
OP(power, raise_to(a[0], a[1]))
OP(sine, real(sin(finish(a[0]))))
OP(cosine, real(cos(finish(a[0]))))
OP(exponential, scaled(1, finish(a[0])))
OP(absolute, signbit(a[0].value) ? negate(a[0]) : a[0])
OP(round_down, rounded_down(a[0]))
OP(less_than, less(a[0], a[1]))

#ifdef GWU_EXTRA
OP(mix, interpolate(a[0], a[1], a[2]))
OP(mean, average(a[0], a[1]))
OP(square, times(a[0], a[0], false))
#endif

#define ENTRY(name, n) { "@" #name "/" #n, n, name }

static const Function functions[] = {
    ENTRY(coord_x, 0), ENTRY(coord_y, 0), ENTRY(euler, 0), ENTRY(circle_pi, 0),
    ENTRY(negative, 1), ENTRY(sum, 2), ENTRY(difference, 2),
    ENTRY(product, 2), ENTRY(quotient, 2), ENTRY(power, 2),
    ENTRY(sine, 1), ENTRY(cosine, 1), ENTRY(exponential, 1),
    ENTRY(absolute, 1), ENTRY(round_down, 1), ENTRY(less_than, 2),
#ifdef GWU_EXTRA
    ENTRY(mix, 3), ENTRY(mean, 2), ENTRY(square, 1),
#endif
};
