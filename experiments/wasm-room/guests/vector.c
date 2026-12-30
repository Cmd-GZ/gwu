#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

#if defined(GWU_SET) || defined(GWU_SHIFT)
#define ENTRY gwu_apply_v1
static const char description[] =
    "{\"abi\":\"room-json/v1\",\"kind\":\"step\",\"state\":\"vec2i/v1\","
    "\"input\":\"vec2i/v1\",\"output\":\"vec2i/v1\",\"preview\":true}";
#else
#define ENTRY gwu_tick_v1
static const char description[] =
    "{\"abi\":\"room-json/v1\",\"kind\":\"task\",\"state\":\"vec2i/v1\","
    "\"output\":\"vec2i/v1\"}";
#endif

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

int gwu_describe_v1(char *buf, int len, int capacity, int option) {
    int x, y;
    if (len > capacity || option != 0 || !vector(buf, len, &x, &y))
        return reply(buf, capacity, "invalid vec2i/v1 initial state", false);
    return reply(buf, capacity, description, true);
}

int ENTRY(char *buf, int len, int capacity, int split) {
    int x, y;
    if (len > capacity || split <= 0 || split >= len || !vector(buf, split, &x, &y))
        return reply(buf, capacity, "invalid vec2i/v1 state", false);
#ifdef GWU_SET
    if (!vector(buf + split, len - split, &x, &y))
        return reply(buf, capacity, "invalid vec2i/v1 input", false);
#elif defined(GWU_SHIFT)
    int dx, dy;
    if (!vector(buf + split, len - split, &dx, &dy))
        return reply(buf, capacity, "invalid vec2i/v1 input", false);
    x += GWU_SHIFT * dx;
    y += GWU_SHIFT * dy;
    if (x < -1000000 || x > 1000000 || y < -1000000 || y > 1000000)
        return reply(buf, capacity, "vec2i/v1 result out of range", false);
#else
    uint64_t tick;
    if (!decimal(buf + split, len - split, &tick) || tick == 0)
        return reply(buf, capacity, "invalid tick", false);
    int old_x = x;
#ifdef GWU_REVERSE
    x = y;
    y = -old_x;
#else
    x = -y;
    y = old_x;
#endif
#endif
    char result[64];
    int n = snprintf(result, sizeof result, "{\"next\":[%d,%d],\"payload\":[%d,%d]}", x, y, x, y);
    return n > 0 && n < (int)sizeof result ? reply(buf, capacity, result, true) : 0;
}
