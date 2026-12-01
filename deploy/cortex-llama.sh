#!/usr/bin/env bash
# Cortex-owned llama-server launcher (loopback only, bearer token required).
# Decouples cortex-llama.service from /home/imma/projects/llm/scripts/serve.sh.
#
# Usage:
#   cortex-llama.sh run        # foreground (what cortex-llama.service runs)
#   cortex-llama.sh download   # fetch the selected profile's GGUF via `hf`
set -euo pipefail

ENV_FILE="${CORTEX_LLAMA_ENV:-/etc/cortex/llama.env}"
if [[ -r "$ENV_FILE" ]]; then
  while IFS='=' read -r key value || [[ -n "$key" ]]; do
    [[ "$key" =~ ^[A-Z_][A-Z0-9_]*$ ]] || continue
    [[ -n "${!key+x}" ]] || export "$key=$value"
  done <"$ENV_FILE"
fi

LLAMA_SERVER="${LLAMA_SERVER:-/home/imma/projects/llm/.opt/llama.cpp/bin/llama-server}"
MODELS_DIR="${MODELS_DIR:-/opt/cortex/models}"
FALLBACK_MODELS_DIR="${FALLBACK_MODELS_DIR:-/home/imma/projects/llm/models}"
MODEL_PROFILE="${MODEL_PROFILE:-qwen3.8-27b-uncensored}"

case "$MODEL_PROFILE" in
  qwen3.8-27b-uncensored)
    # HauhauCS Aggressive MTP 4-bit imatrix quant (~16.7 GiB) with embedded NextN/MTP head.
    MODEL_REPO="${MODEL_REPO:-HauhauCS/Qwen3.8-27B-Uncensored-HauhauCS-Aggressive-MTP-GGUF}"
    MODEL_FILE="${MODEL_FILE:-Qwen3.8-27B-Uncensored-HauhauCS-Aggressive-Q4_K_P.gguf}"
    MODEL_SHA256="${MODEL_SHA256:-ba36dc3c2b2ff5e0aa5d71092a8894546996a6a119ae391803dda07cdc08516d}"
    MODEL_BYTES="${MODEL_BYTES:-17923393664}"
    ALIAS="${ALIAS:-Qwen3.8-27B-Uncensored}"
    PARALLEL="${PARALLEL:-1}"
    CTX="${CTX:-98304}"
    KV_TYPE="${KV_TYPE:-q8_0}"
    CACHE_RAM="${CACHE_RAM:-16384}"
    MTP_MAX="${MTP_MAX:-3}"
    SAMPLING=(--temp 0.7 --top-p 0.95 --top-k 20 --min-p 0 --presence-penalty 0)
    MODEL_FLAGS=(--jinja --spec-type draft-mtp --spec-draft-n-max "$MTP_MAX" --metrics)
    ;;
  qwen3.5-9b-uncensored)
    MODEL_REPO="${MODEL_REPO:-bowmanslayer/Qwen3.5-9B-Uncensored-GGUF}"
    MODEL_FILE="${MODEL_FILE:-Qwen3.5-9B-Uncensored-BF16.gguf}"
    MODEL_SHA256="${MODEL_SHA256:-d41cb54685118b4bfb00189c42154d7c2a14fbc6193a1bccf97f056812e79b71}"
    MODEL_BYTES="${MODEL_BYTES:-18407321440}"
    ALIAS="${ALIAS:-Qwen3.5-9B-Uncensored}"
    PARALLEL="${PARALLEL:-1}"
    CTX="${CTX:-196608}"
    KV_TYPE="${KV_TYPE:-f16}"
    CACHE_RAM="${CACHE_RAM:-16384}"
    MTP_MAX="${MTP_MAX:-2}"
    SAMPLING=(--temp 0.6 --top-p 0.95 --top-k 20 --min-p 0 --presence-penalty 0)
    MODEL_FLAGS=(--jinja --spec-type draft-mtp --spec-draft-n-max "$MTP_MAX" --metrics)
    ;;
  *)
    echo "error: MODEL_PROFILE must be qwen3.8-27b-uncensored or qwen3.5-9b-uncensored (got $MODEL_PROFILE)" >&2
    exit 1
    ;;
esac

HOST="${HOST:-127.0.0.1}"
PORT="${PORT:-8080}"
API_KEY_FILE="${API_KEY_FILE:-/etc/llm/api-key}"
THREADS="${THREADS:-8}"
BATCH="${BATCH:-2048}"
UBATCH="${UBATCH:-512}"
P_CPUS="${P_CPUS:-}"

log() { printf '[%s] %s\n' "$(date -u +%H:%M:%S)" "$*"; }
die() { echo "error: $*" >&2; exit 1; }

resolve_model_path() {
  if [[ -n "${MODEL_PATH:-}" ]]; then
    echo "$MODEL_PATH"
    return
  fi
  if [[ -f "$MODELS_DIR/$MODEL_FILE" ]]; then
    echo "$MODELS_DIR/$MODEL_FILE"
  elif [[ -f "$FALLBACK_MODELS_DIR/$MODEL_FILE" ]]; then
    echo "$FALLBACK_MODELS_DIR/$MODEL_FILE"
  else
    echo "$MODELS_DIR/$MODEL_FILE"
  fi
}

positive_int() {
  [[ "$2" =~ ^[1-9][0-9]*$ ]] || die "$1 must be a positive integer (got $2)"
}

p_cpus() {
  if [[ -n "$P_CPUS" ]]; then
    echo "$P_CPUS"
    return
  fi
  if [[ -r /sys/devices/cpu_core/cpus ]]; then
    tr -d '[:space:]' </sys/devices/cpu_core/cpus
    echo
    return
  fi
  local c max top=0 low=0 ids=()
  for c in /sys/devices/system/cpu/cpu[0-9]*; do
    [[ -f "$c/cpufreq/cpuinfo_max_freq" ]] || continue
    max="$(<"$c/cpufreq/cpuinfo_max_freq")"
    (( max > top )) && top="$max"
    (( low == 0 || max < low )) && low="$max"
  done
  (( top > low )) || { echo ""; return; }
  for c in /sys/devices/system/cpu/cpu[0-9]*; do
    [[ -f "$c/cpufreq/cpuinfo_max_freq" ]] || continue
    max="$(<"$c/cpufreq/cpuinfo_max_freq")"
    if (( max > low )); then
      ids+=("${c##*cpu}")
    fi
  done
  if ((${#ids[@]} == 0)); then
    echo ""
    return
  fi
  local IFS=,
  echo "${ids[*]}"
}

verify_model() {
  local path="$1"
  [[ -f "$path" ]] || die "model missing: $path (run: $0 download)"
  if [[ -n "$MODEL_BYTES" ]]; then
    local size
    size="$(stat -c %s "$path")"
    [[ "$size" == "$MODEL_BYTES" ]] || die "model size $size != $MODEL_BYTES"
  fi
  if [[ -n "$MODEL_SHA256" ]]; then
    echo "$MODEL_SHA256  $path" | sha256sum -c --quiet - || die "model sha256 mismatch for $path"
  fi
}

cmd_download() {
  command -v hf >/dev/null || die "hf not on PATH"
  mkdir -p "$MODELS_DIR"
  local path="$MODELS_DIR/$MODEL_FILE"
  log "downloading $MODEL_REPO $MODEL_FILE into $MODELS_DIR"
  hf download "$MODEL_REPO" "$MODEL_FILE" --local-dir "$MODELS_DIR"
  verify_model "$path"
  local size sha
  size="$(stat -c %s "$path")"
  sha="$(sha256sum "$path" | awk '{print $1}')"
  log "ready: $path"
  log "MODEL_BYTES=$size"
  log "MODEL_SHA256=$sha"
}

cmd_run() {
  [[ -x "$LLAMA_SERVER" ]] || die "llama-server missing: $LLAMA_SERVER"
  case "$HOST" in
    127.0.0.1|::1|localhost) ;;
    *) die "cortex-llama refuses non-loopback HOST=$HOST" ;;
  esac
  [[ -r "$API_KEY_FILE" && -s "$API_KEY_FILE" ]] || die "API_KEY_FILE $API_KEY_FILE missing or unreadable"
  positive_int CTX "$CTX"
  positive_int PARALLEL "$PARALLEL"
  positive_int BATCH "$BATCH"
  positive_int UBATCH "$UBATCH"

  local path pool cpus
  path="$(resolve_model_path)"
  verify_model "$path"
  pool=$((CTX * PARALLEL))

  local cmd=(
    "$LLAMA_SERVER"
    --model "$path"
    --alias "$ALIAS"
    "${MODEL_FLAGS[@]}"
    --no-kv-unified
    --parallel "$PARALLEL"
    --ctx-size "$pool"
    --cache-type-k "$KV_TYPE" --cache-type-v "$KV_TYPE"
    --cache-ram "$CACHE_RAM"
    --batch-size "$BATCH" --ubatch-size "$UBATCH"
    "${SAMPLING[@]}"
    --threads "$THREADS" --threads-batch "$THREADS"
    --host "$HOST" --port "$PORT"
    --api-key-file "$API_KEY_FILE"
  )

  if command -v nvidia-smi >/dev/null 2>&1 && nvidia-smi -L >/dev/null 2>&1; then
    cmd+=(--n-gpu-layers all --split-mode none --main-gpu 0 --flash-attn on --fit off)
  else
    cmd+=(--n-gpu-layers 0 --flash-attn off --fit off)
  fi

  cpus="$(p_cpus)"
  if [[ -n "$cpus" ]] && command -v taskset >/dev/null 2>&1 && taskset -c "$cpus" true >/dev/null 2>&1; then
    cmd=(taskset -c "$cpus" "${cmd[@]}")
  else
    cpus="cgroup"
  fi

  log "profile=$MODEL_PROFILE alias=$ALIAS slots=$PARALLEL ctx=$CTX kv=$KV_TYPE cache_ram=${CACHE_RAM}MiB cpus=$cpus"
  exec "${cmd[@]}"
}

case "${1:-}" in
  run) cmd_run ;;
  download) cmd_download ;;
  *) echo "usage: $0 {run|download}" >&2; exit 2 ;;
esac
