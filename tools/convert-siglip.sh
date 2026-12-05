#!/usr/bin/env bash
# Build the Core ML embedding models for Trove's semantic search.
#
# Downloads google/siglip-base-patch16-224 (Apache-2.0) and converts it with
# tools/convert-siglip.py into an image encoder, a text encoder and the
# tokenizer the Rust side needs. Everything lands in --out (default
# ./siglip-coreml) and nothing is installed outside the throwaway venv.
#
#   tools/convert-siglip.sh --samples ~/Pictures/some-folder
#
# --samples should point at a few dozen real photographs. Fidelity measured on
# random noise is actively misleading: weight-only int8 scored 0.999 on noise
# and 0.92 on real photos, so without real samples the converter refuses to
# approve any compression. See docs/ai-roadmap.md "Layer 2".
set -euo pipefail

OUT="siglip-coreml"
SAMPLES=""
WORK="${TMPDIR:-/tmp}/trove-siglip-convert"
while [ $# -gt 0 ]; do
  case "$1" in
    --out) OUT="$2"; shift 2 ;;
    --samples) SAMPLES="$2"; shift 2 ;;
    --work) WORK="$2"; shift 2 ;;
    -h|--help) sed -n '2,15p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done

HERE="$(cd "$(dirname "$0")" && pwd)"
mkdir -p "$WORK"
cd "$WORK"

if [ ! -x venv/bin/python ]; then
  echo "==> creating venv in $WORK"
  python3 -m venv venv
  ./venv/bin/pip install -q --upgrade pip
  # coremltools 9.0 is tested against torch <= 2.7.0; newer torch warns and can
  # fail the trace. Pin rather than debug it later.
  ./venv/bin/pip install -q "coremltools>=9.0" "torch==2.7.0" transformers \
      huggingface_hub "numpy<2" sentencepiece pillow
fi

if [ ! -f model/config.json ]; then
  echo "==> downloading google/siglip-base-patch16-224 (Apache-2.0, ~816 MB)"
  ./venv/bin/python - <<'PY'
from huggingface_hub import snapshot_download
snapshot_download("google/siglip-base-patch16-224", local_dir="model",
                  allow_patterns=["*.json", "*.safetensors", "spiece.model"])
PY
fi

ARGS=(--model-dir model --out "$OUT" --target macos13)
if [ -n "$SAMPLES" ]; then
  ARGS+=(--quantize int8 --sample-images "$SAMPLES")
else
  echo "==> no --samples given: compression will not be evaluated"
  ARGS+=(--quantize none)
fi

echo "==> converting"
./venv/bin/python "$HERE/convert-siglip.py" "${ARGS[@]}"
echo "==> done; see $OUT/manifest.json"
