#!/bin/bash
# bb.sh [cargo build args]: sync the workspace to the board (~/$DEST) and build there.
# bb.sh test [cargo test args]: same, but runs cargo test and prints the test summary.
# Env: BOARD (user@host, required), DEST (default risc95-src).
# Prints errors (short form) and a warning count. Full log: target/bb-$DEST.log
set -o pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
BOARD=${BOARD:?set BOARD=user@host}
DEST=${DEST:-risc95-src}
mkdir -p "$ROOT/target"
LOG="$ROOT/target/bb-$DEST.log"

tar -C "$ROOT" --exclude=./target --exclude=./vendor-ref --exclude=./notes --exclude=./.git \
    --exclude='*/target-snapshots' -cf - . |
  ssh "$BOARD" "mkdir -p ~/$DEST && cd ~/$DEST && find . -mindepth 1 -maxdepth 1 -exec rm -rf {} + && tar -xf -" ||
  { echo "SYNC FAILED"; exit 2; }

MODE=build
if [ "$1" = test ]; then MODE=test; shift; fi
start=$(date +%s)
ssh "$BOARD" ". ~/.cargo/env; cd ~/$DEST && CARGO_TARGET_DIR=~/risc95-target cargo $MODE $([ $MODE = build ] && echo --message-format=short) $* 2>&1" > "$LOG"
rc=$?
secs=$(( $(date +%s) - start ))
errors=$(grep -cE "^[^ ]+: error|^error" "$LOG")
warnings=$(grep -cE ": warning" "$LOG")
if [ $MODE = test ]; then
  grep -E "^test result|^test .*FAILED|^failures:|panicked" "$LOG" | head -40
  echo "TEST rc=$rc in ${secs}s, warnings=$warnings (log: $LOG)"
  exit $rc
fi
if [ $rc -eq 0 ]; then
  echo "BUILD OK in ${secs}s, warnings=$warnings (log: $LOG)"
else
  echo "BUILD FAILED rc=$rc in ${secs}s, errors=$errors warnings=$warnings (log: $LOG)"
  grep -E "error" "$LOG" | grep -v "^warning" | head -40
fi
exit $rc