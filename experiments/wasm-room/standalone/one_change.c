// 独立的无状态策略。所有玩家共享一次成功提交的机会。
// 不保存计数，由房间在提交后原子地关闭全部动作。无需 libc 或 WASI。
#define EXPORT(name) __attribute__((export_name(#name)))
EXPORT(_initialize) void initialize(void) {}
EXPORT(malloc) void *allocate(unsigned n) {
    static _Alignas(16) char bytes[16 * 1024];
    return n <= sizeof bytes ? bytes : (void *)0;
}

static int write_json(char *out, unsigned cap, const char *text) {
    unsigned i = 0;
    while (text[i]) {
        if (i == cap) return 0;
        out[i] = text[i];
        i++;
    }
    return (int)i;
}

EXPORT(gwu_describe_v1)
int describe(char *buf, unsigned len, unsigned cap, unsigned option) {
    if (len || option) return 0;
    return write_json(buf, cap,
        "{\"abi\":\"room-json/v1\",\"kind\":\"step\",\"preview\":true,"
        "\"input\":\"gwu.authorize/v1\",\"output\":\"gwu.decision/v1\"}");
}

EXPORT(gwu_apply_v1)
int apply(char *buf, unsigned len, unsigned cap, unsigned state_len) {
    if (state_len || !len || len > cap) return 0;
    return write_json(buf, cap, "{\"payload\":{\"allow\":true,\"actions\":[]}}");
}
