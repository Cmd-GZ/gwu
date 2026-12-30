#include "vector.h"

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
