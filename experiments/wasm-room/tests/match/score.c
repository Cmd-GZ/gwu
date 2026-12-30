// 测试用的独立计分步骤。输入是最终位置，返回距离平方。
#include "../../guests/vector.h"
#include <inttypes.h>

int gwu_describe_v1(char *buf, int len, int cap, int option) {
    if (len || option)
        return 0;
    return reply(buf, cap,
        "{\"abi\":\"room-json/v1\",\"kind\":\"step\","
        "\"input\":\"vec2i/v1\",\"output\":\"points/v1\"}", true);
}

int gwu_apply_v1(char *buf, int len, int cap, int split) {
    int x, y;
    if (split || len > cap || !vector(buf, len, &x, &y))
        return reply(buf, cap, "expected final position", false);
    int64_t points = (int64_t)x * x + (int64_t)y * y;
    int n = snprintf(buf, cap, "{\"payload\":%" PRId64 "}", points);
    return n > 0 && n < cap ? n : 0;
}
