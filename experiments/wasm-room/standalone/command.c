// 无 libc 或 WASI 导入。当前宿主的每个实例只申请一次缓冲区。
#define EXPORT(name) __attribute__((export_name(#name)))
EXPORT(_initialize) void initialize(void) {}
EXPORT(malloc) void *allocate(unsigned n) {
    static _Alignas(16) char bytes[16 * 1024];
    return n <= sizeof bytes ? bytes : (void *)0;
}

static int write_text(char *out, unsigned cap, const char *text, int sign) {
    unsigned n = 0;
    while (text[n]) {
        if (n == cap) return 0;
        out[n] = text[n];
        n++;
    }
    return sign * (int)n;
}

static int equals(const char *p, unsigned n, const char *text) {
    for (unsigned i = 0; i < n; i++)
        if (!text[i] || p[i] != text[i]) return 0;
    return text[n] == 0;
}

// 本例只读取当前向量组件使用的紧凑 JSON 整数对。
static int number(const char **p, const char *end, int *out) {
    const char *s = *p;
    int negative = s < end && *s == '-';
    if (negative) ++s;
    if (s == end || *s < '0' || *s > '9') return 0;
    int n = 0;
    do {
        n = n * 10 + (*s++ - '0');
        if (n > 1000000) return 0;
    } while (s < end && *s >= '0' && *s <= '9');
    *p = s;
    *out = negative ? -n : n;
    return 1;
}

static int vector(const char *p, unsigned len, int *x, int *y) {
    const char *end = p + len;
    return p < end && *p++ == '[' && number(&p, end, x) &&
           p < end && *p++ == ',' && number(&p, end, y) &&
           p < end && *p++ == ']' && p == end;
}

static char *decimal(char *p, int n) {
    if (n < 0) {
        *p++ = '-';
        n = -n;
    }
    if (n >= 10) p = decimal(p, n / 10);
    *p++ = (char)('0' + n % 10);
    return p;
}

EXPORT(gwu_describe_v1)
int describe(char *buf, unsigned len, unsigned cap, unsigned option) {
    int x, y;
    if (option || len > cap || !vector(buf, len, &x, &y))
        return write_text(buf, cap, "invalid vec2i/v1 initial state", -1);
    return write_text(buf, cap,
        "{\"abi\":\"room-json/v1\",\"kind\":\"step\",\"state\":\"vec2i/v1\","
        "\"input\":\"command/v1\",\"output\":\"vec2i/v1\",\"preview\":true,"
        "\"meta\":{\"commands\":[\"/swap\",\"/negate\"]}}", 1);
}

EXPORT(gwu_apply_v1)
int apply(char *buf, unsigned len, unsigned cap, unsigned state_len) {
    int x, y;
    if (len > cap || state_len > len || !vector(buf, state_len, &x, &y))
        return write_text(buf, cap, "invalid vec2i/v1 state", -1);
    const char *cmd = buf + state_len;
    unsigned size = len - state_len;
    if (equals(cmd, size, "\"/swap\"")) {
        int tmp = x;
        x = y;
        y = tmp;
    } else if (equals(cmd, size, "\"/negate\"")) {
        x = -x;
        y = -y;
    } else {
        return write_text(buf, cap, "expected /swap or /negate", -1);
    }

    // 每个分量最多七位数字加负号。仅返回 payload，仍由后续的 store 写入状态。
    char result[32] = "{\"payload\":[";
    char *p = result;
    while (*p) ++p;
    p = decimal(p, x);
    *p++ = ',';
    p = decimal(p, y);
    *p++ = ']';
    *p++ = '}';
    *p = 0;
    return write_text(buf, cap, result, 1);
}
