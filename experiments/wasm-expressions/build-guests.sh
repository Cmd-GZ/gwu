#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
out=target/guests
mkdir -p "$out/hs"

wasm32-wasi-ghc -O1 -Wall -iparser -i../wasm-host/haskell -outputdir "$out/hs" \
    -no-hs-main -optl-mexec-model=reactor \
    -optl-Wl,--export=malloc,--export=gwu_parse_postfix_v1,--strip-all \
    parser/Export.hs ../wasm-host/haskell/start.c -o "$out/parser.wasm"

build_evaluator() {
    local output=$1
    shift
    wasm32-wasi-clang -std=c17 -Wall -Wextra -Werror -O2 -mexec-model=reactor \
        -Wl,--export=malloc,--export=gwu_eval_postfix_v1,--strip-all \
        "$@" evaluator/evaluator.c -o "$out/$output.wasm"
}

build_evaluator real
build_evaluator extended -DGWU_EXTRA
