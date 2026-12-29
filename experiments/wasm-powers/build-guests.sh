#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"

out=target/guests
mkdir -p "$out/hs"

wasm32-wasi-ghc -O1 -Wall -iparser -i../wasm-host/haskell -outputdir "$out/hs" \
    -no-hs-main -optl-mexec-model=reactor \
    -optl-Wl,--export=malloc,--export=gwu_parse_pow_prefix_v1,--strip-all \
    parser/Export.hs ../wasm-host/haskell/start.c -o "$out/parser.wasm"

wasm32-wasi-clang -std=c17 -Wall -Wextra -O2 -mexec-model=reactor \
    -Wl,--export=malloc,--export=gwu_eval_pow_prefix_v1,--strip-all \
    evaluator.c -o "$out/evaluator.wasm"
