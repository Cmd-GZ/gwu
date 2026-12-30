#pragma once

#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

static int reply(char *buf, int capacity, const char *text, bool ok) {
    int size = (int)strlen(text);
    if (size > capacity)
        return 0;
    memcpy(buf, text, size);
    return ok ? size : -size;
}

// 宿主只传紧凑 JSON。按段校验全部字节，拒绝额外字段、小数和溢出。
static bool decimal(const char *s, int len, uint64_t *value) {
    if (len < 1 || (len > 1 && s[0] == '0'))
        return false;
    *value = 0;
    for (int i = 0; i < len; ++i) {
        unsigned digit = (unsigned)(s[i] - '0');
        if (digit > 9 || *value > (UINT64_MAX - digit) / 10)
            return false;
        *value = *value * 10 + digit;
    }
    return true;
}

static bool coordinate(const char *s, int len, int *value) {
    bool negative = len > 0 && s[0] == '-';
    uint64_t magnitude;
    if (!decimal(s + negative, len - negative, &magnitude) || magnitude > 1000000)
        return false;
    *value = negative ? -(int)magnitude : (int)magnitude;
    return true;
}

static bool vector(const char *s, int len, int *x, int *y) {
    if (len < 5 || s[0] != '[' || s[len - 1] != ']')
        return false;
    const char *comma = memchr(s, ',', len);
    return comma && coordinate(s + 1, comma - s - 1, x)
                 && coordinate(comma + 1, s + len - 2 - comma, y);
}
