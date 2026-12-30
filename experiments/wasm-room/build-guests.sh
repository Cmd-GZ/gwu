#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
out=target/guests
mkdir -p "$out/hs"

build_c() {
    local source=$1 output=$2 entry=$3
    shift 3
    wasm32-wasi-clang -std=c17 -Wall -Wextra -Werror -O2 -mexec-model=reactor \
        -Wl,--export=malloc,--export=gwu_describe_v1,--export="$entry",--strip-all \
        "$@" "$source" -o "$out/$output.wasm"
}

build_c guests/vector.c set gwu_apply_v1 -DGWU_SET
build_c guests/vector.c advance gwu_apply_v1 -DGWU_SHIFT=1
build_c guests/vector.c retreat gwu_apply_v1 -DGWU_SHIFT=-1
build_c guests/vector.c rotate gwu_tick_v1
build_c guests/vector.c reverse gwu_tick_v1 -DGWU_REVERSE

build_haskell() {
    local source=$1 output=$2 entry=$3
    shift 3
    wasm32-wasi-ghc -O1 -Wall -iguests -i../wasm-host/haskell -outputdir "$out/hs" \
        -no-hs-main -optl-mexec-model=reactor \
        -optl-Wl,--export=malloc,--export=gwu_describe_v1,--export="$entry",--strip-all \
        "$@" "$source" ../wasm-host/haskell/start.c -o "$out/$output.wasm"
}

build_step() {
    build_haskell "guests/$1.hs" "$2" gwu_apply_v1 "${@:3}"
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

# 仅供两局验收，独立清单见 tests/match。普通房间不装载这些组件。
build_c tests/match/score.c squared gwu_apply_v1
build_haskell tests/match/Manhattan.hs manhattan gwu_apply_v1
build_haskell tests/match/RoundAuthority.hs round_authority gwu_apply_v1 -itests/match
build_haskell tests/match/PairDelivery.hs pair_delivery gwu_apply_v1 -itests/match
build_haskell tests/match/Start.hs start gwu_apply_v1 -itests/match
build_haskell tests/match/Launch.hs launch gwu_apply_v1 -itests/match -optl-Wl,--export=gwu_resume_v1
build_haskell tests/match/AdvanceRound.hs advance_round gwu_tick_v1 -itests/match -optl-Wl,--export=gwu_resume_v1
