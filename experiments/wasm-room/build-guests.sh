#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
out=target/guests
mkdir -p "$out/hs"

build_vector() {
    local output=$1 entry=$2
    shift 2
    wasm32-wasi-clang -std=c17 -Wall -Wextra -Werror -O2 -mexec-model=reactor \
        -Wl,--export=malloc,--export=gwu_describe_v1,--export="$entry",--strip-all \
        "$@" guests/vector.c -o "$out/$output.wasm"
}

build_vector set gwu_apply_v1 -DGWU_SET
build_vector advance gwu_apply_v1 -DGWU_SHIFT=1
build_vector retreat gwu_apply_v1 -DGWU_SHIFT=-1
build_vector rotate gwu_tick_v1
build_vector reverse gwu_tick_v1 -DGWU_REVERSE

build_step() {
    wasm32-wasi-ghc -O1 -Wall -iguests -i../wasm-host/haskell -outputdir "$out/hs" \
        -no-hs-main -optl-mexec-model=reactor \
        -optl-Wl,--export=malloc,--export=gwu_describe_v1,--export=gwu_apply_v1,--strip-all \
        "${@:3}" "guests/$1.hs" ../wasm-host/haskell/start.c -o "$out/$2.wasm"
}

build_step Swap swap
build_step Point point
build_step Shift shift -optl-Wl,--export=gwu_resume_v1
build_step Receive receive
build_step Authorize authorize
build_step Send send
build_step Handoff handoff
build_step Configure configure
build_step CheckMotion check_motion
build_step LimitMotion limit_motion
