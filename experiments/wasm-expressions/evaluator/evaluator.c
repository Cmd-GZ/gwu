#include "functions.h"
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

enum { MAX_STEPS = 512, MAX_POINTS = 513, RECORD = 9 };

typedef struct {
    Operation apply;     // 字面量为 NULL
    unsigned slot;       // 第一个参数和运算结果共用这一格
    double literal;
} Instruction;

static int reply(char *buf, int capacity, const char *message) {
    int length = (int)strlen(message);
    if (length > capacity) return 0;
    memcpy(buf, message, length);
    return length;
}

static int failure(char *buf, int capacity, const char *message) {
    return -reply(buf, capacity, message);
}

static const Function *resolve(const char *token) {
    for (size_t i = 0; i < sizeof(functions) / sizeof(functions[0]); ++i) {
        if (!strcmp(token, functions[i].signature)) return functions + i;
    }
    return NULL;
}

// 玩家字面量只有数字和小数点，坐标另外允许符号和科学计数法。
// 先限制字符，避免 strtod 接受空白或十六进制数。
static bool number(const char *token, double *value, bool coordinate) {
    const char *allowed = coordinate ? "0123456789.+-eE" : "0123456789.";
    if (!token || !*token || token[strspn(token, allowed)]) return false;
    char *end;
    *value = strtod(token, &end);
    return end != token && !*end && isfinite(*value);
}

// 每次请求只做一次签名解析和栈检查，所有采样点共用同一条指令序列。
static int compile(char *token, Instruction *code, char *buf, int capacity) {
    unsigned depth = 0;
    int count = 0;
    for (; token; token = strtok(NULL, " ")) {
        Operation apply = NULL;
        double literal = 0;
        if (token[0] == '#') {
            if (!number(token + 1, &literal, false)) return failure(buf, capacity, "invalid number");
        } else {
            const Function *f = resolve(token);
            if (!f || depth < f->arity) return failure(buf, capacity, "invalid application");
            depth -= f->arity;
            apply = f->apply;
        }
        if (depth >= MAX_STEPS) return failure(buf, capacity, "stack full");
        if (count >= MAX_STEPS) return failure(buf, capacity, "too many instructions");
        code[count++] = (Instruction){apply, depth++, literal};
    }
    return depth == 1 ? count : failure(buf, capacity, "invalid final stack");
}

static double execute(const Instruction *code, int count, const double *point) {
    Value stack[MAX_STEPS];
    for (int i = 0; i < count; ++i) {
        Value *slot = stack + code[i].slot;
        *slot = code[i].apply ? code[i].apply(slot, point) : real(code[i].literal);
        if (!isfinite(slot->value)) return NAN;
    }
    return finish(stack[0]);
}

// option 0 校验实现与元数，1 执行单点文本请求，2 查询或执行 samples/v1。
int gwu_eval_postfix_v1(char *buf, int length, int capacity, int option) {
    if (length < 0 || length > capacity) return 0;
    double points[MAX_POINTS][2];
    uint32_t n = 1;
    if (option == 2) {
        if (!length) return reply(buf, capacity, "samples/v1");
        if (length < 4) return failure(buf, capacity, "missing sample count");
        // Wasm 的 u32 和 f64 都是小端，坐标起点和回复里的浮点数可能未对齐。
        memcpy(&n, buf, sizeof(n));
        if (n < 1 || n > MAX_POINTS) return failure(buf, capacity, "invalid sample count");
        int offset = (int)(sizeof(n) + n * sizeof(points[0]));
        if (length <= offset) return failure(buf, capacity, "truncated samples");
        memcpy(points, buf + sizeof(n), n * sizeof(points[0]));
        for (uint32_t i = 0; i < n; ++i) {
            if (!isfinite(points[i][0]) || !isfinite(points[i][1]))
                return failure(buf, capacity, "invalid point");
        }
        // 移走二进制前缀，满缓冲区的请求也能在后缀末尾补零。
        length -= offset;
        memmove(buf, buf + offset, (size_t)length);
    }
    if (length >= capacity || memchr(buf, '\0', (size_t)length)) return 0;
    buf[length] = '\0';
    if (option == 2 && (buf[0] == ' ' || buf[length - 1] == ' ' || strstr(buf, "  ")))
        return failure(buf, capacity, "invalid instruction separator");
    char *token = strtok(buf, " ");
    if (option == 0) {
        for (; token; token = strtok(NULL, " ")) {
            if (!resolve(token)) {
                char message[128];
                snprintf(message, sizeof(message), "unknown implementation %.80s", token);
                return failure(buf, capacity, message);
            }
        }
        return reply(buf, capacity, "real/v1");
    }
    if (option == 1) {
        if (!number(token, &points[0][0], true) || !number(strtok(NULL, " "), &points[0][1], true))
            return failure(buf, capacity, "invalid point");
        token = strtok(NULL, " ");
    } else if (option != 2) {
        return failure(buf, capacity, "invalid option");
    }

    Instruction code[MAX_STEPS];
    int count = compile(token, code, buf, capacity);
    if (count <= 0) return count;
    if (option == 2) {
        // 每个输入点占 16 字节，足够容纳对应的 9 字节回复。
        for (uint32_t i = 0; i < n; ++i) {
            double result = execute(code, count, points[i]);
            char *record = buf + RECORD * i;
            record[0] = !isfinite(result);
            if (record[0]) result = 0;
            memcpy(record + 1, &result, sizeof(result));
        }
        return (int)n * RECORD;
    }
    double result = execute(code, count, points[0]);
    if (!isfinite(result)) return failure(buf, capacity, "non-finite result");
    int bytes = snprintf(buf, (size_t)capacity, "%.17g", result);
    return bytes > 0 && bytes < capacity ? bytes : 0;
}
