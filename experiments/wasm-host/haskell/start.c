#include <HsFFI.h>

// 随 WASI reactor 的 _initialize 一起执行。宿主无须认识 Haskell 的 RTS。
__attribute__((constructor)) static void start_haskell(void) {
    hs_init(0, 0);
}
