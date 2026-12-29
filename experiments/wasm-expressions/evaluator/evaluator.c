#include "functions.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static int failure(char *buf, int capacity, const char *message) {
    int length = (int)strlen(message);
    if (length > capacity) return 0;
    memcpy(buf, message, length);
    return -length;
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

// option 0 校验实现与元数，1 在指定点执行已由宿主按有效词表绑定的后缀指令。
int gwu_eval_postfix_v1(char *buf, int length, int capacity, int option) {
    if (length < 0 || length >= capacity || memchr(buf, '\0', (size_t)length)) return 0;
    buf[length] = '\0';
    char *token = strtok(buf, " ");
    if (option == 0) {
        for (; token; token = strtok(NULL, " ")) {
            if (!resolve(token)) {
                char message[128];
                snprintf(message, sizeof(message), "unknown implementation %.80s", token);
                return failure(buf, capacity, message);
            }
        }
        if (capacity < 7) return 0;
        memcpy(buf, "real/v1", 7);
        return 7;
    }
    double point[2];
    Value stack[512];
    if (option != 1 || !number(token, &point[0], true) || !number(strtok(NULL, " "), &point[1], true)) {
        return failure(buf, capacity, "invalid point");
    }
    size_t depth = 0;
    while ((token = strtok(NULL, " "))) {
        Value value;
        if (token[0] == '#') {
            double n;
            if (!number(token + 1, &n, false)) return failure(buf, capacity, "invalid number");
            value = real(n);
        } else {
            const Function *f = resolve(token);
            if (!f || depth < f->arity) return failure(buf, capacity, "invalid application");
            depth -= f->arity;
            value = f->apply(stack + depth, point);
        }
        if (!isfinite(value.value)) return failure(buf, capacity, "non-finite result");
        if (depth >= sizeof(stack) / sizeof(stack[0])) return failure(buf, capacity, "stack full");
        stack[depth++] = value;
    }
    if (depth != 1) return failure(buf, capacity, "invalid final stack");
    double result = finish(stack[0]);
    if (!isfinite(result)) return failure(buf, capacity, "non-finite result");
    int bytes = snprintf(buf, (size_t)capacity, "%.17g", result);
    return bytes > 0 && bytes < capacity ? bytes : 0;
}
