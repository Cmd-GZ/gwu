// 只认识两种前缀词元。结合方向和括号已经由解析器处理完毕。
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

static bool power(uint32_t base, uint32_t exponent, uint32_t *result) {
    uint32_t value = 1;
    while (exponent) {
        if ((exponent & 1) && __builtin_mul_overflow(value, base, &value))
            return false;
        exponent >>= 1;
        if (exponent && __builtin_mul_overflow(base, base, &base))
            return false;
    }
    *result = value;
    return true;
}

// 成功写入十进制数值，失败写入诊断并返回其长度的相反数。
int gwu_eval_pow_prefix_v1(char *buf, int len, int capacity, int option) {
    if (len <= 0 || len > capacity || capacity != 2048 || option != 0)
        return 0;
    uint32_t stack[1024];
    int depth = 0;
    while (len > 0) {
        int end = len;
        while (len > 0 && buf[len - 1] != ' ')
            --len;
        if (end == len || len == 1)
            goto invalid;
        if (end - len == 3 && !memcmp(buf + len, "pow", 3)) {
            if (depth < 2)
                goto invalid;
            uint32_t base = stack[--depth];
            if (!power(base, stack[depth - 1], &stack[depth - 1]))
                return -snprintf(buf, capacity, "power exceeds u32");
        } else {
            uint32_t value = 0;
            for (int i = len; i < end; ++i) {
                unsigned digit = (unsigned)(buf[i] - '0');
                if (digit > 9 || value > (UINT32_MAX - digit) / 10)
                    goto invalid;
                value = value * 10 + digit;
            }
            if (depth == 1024)
                goto invalid;
            stack[depth++] = value;
        }
        --len;
    }
    if (depth == 1)
        return snprintf(buf, capacity, "%u", stack[0]);
invalid:
    return -snprintf(buf, capacity, "invalid pow-prefix/v1");
}
