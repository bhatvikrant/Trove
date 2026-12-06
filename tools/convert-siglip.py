#!/usr/bin/env python3
"""Convert google/siglip-base-patch16-224 to two Core ML packages for Trove.

SigLIP is Apache-2.0, so unlike Apple's MobileCLIP it can ship in a product.
See docs/ai-roadmap.md "Layer 2" for why MobileCLIP was ruled out.

Produces, in --out:
    SiglipImage.mlpackage   image  -> L2-normalised embedding
    SiglipText.mlpackage    int32 token ids (1,64) -> L2-normalised embedding
    tokenizer.json          copied verbatim, for the Rust `tokenizers` crate
    manifest.json           dims, sha256, token length, provenance

Both graphs L2-normalise their output, so similarity at query time is a plain
dot product and Rust never needs to know the norm.

Run it in the venv built by tools/convert-siglip.sh, not system Python:
    tools/convert-siglip.sh
"""
import argparse, hashlib, json, pathlib, shutil, sys

import numpy as np
import torch
import coremltools as ct
from transformers import SiglipModel, SiglipProcessor, SiglipTokenizer

# SigLIP was trained with text padded to exactly this length. Shorter or
# longer sequences are off-distribution and measurably degrade retrieval, so
# the graph takes a fixed (1, 64) and Rust pads to match.
TEXT_LEN = 64
# SigLIP preprocessing is mean 0.5 / std 0.5 on 0..1 pixels, i.e.
# (x/255 - 0.5)/0.5 == x/127.5 - 1. Folded into the Core ML image input so
# the Swift side hands over a plain CVPixelBuffer and does no arithmetic.
IMG_SCALE = 1.0 / 127.5
IMG_BIAS = [-1.0, -1.0, -1.0]

# Core ML's modern `mlprogram` format requires macOS 12, and weight-only int8
# needs newer still, so semantic search sits above Trove's macOS 11 floor. That
# is deliberate: the feature is opt-in and downloads a model anyway, and the
# alternative (the legacy `neuralnetwork` format) gives up both the current
# quantization tooling and good Neural Engine scheduling. The app still runs on
# macOS 11 with the feature simply unavailable, exactly as it does without ffmpeg.
# Retrieval is a dot product, so what matters is whether a compressed tower
# still points the same way. 0.999 cosine is ~2.6 degrees of drift, below the
# gap between genuinely different photos.
MIN_COSINE = 0.999

# Fidelity MUST be measured on real photographs. Measured on this model:
# weight-only int8 scored 0.999042 against PyTorch on uniform random noise and
# 0.950347 (worst case 0.926168) on twelve real photos from a library. Random
# noise has activation statistics nothing like natural images, so it hides
# quantisation damage almost completely. A noise-only run therefore reports its
# numbers but is never allowed to approve compressed weights.

TARGETS = {
    "macos12": ct.target.macOS12,
    "macos13": ct.target.macOS13,
    "macos14": ct.target.macOS14,
}


def pooled(out):
    """The tower's embedding, whichever shape transformers hands back.

    Up to transformers 4.x `get_image_features` / `get_text_features` returned
    the pooled embedding itself; from 5.0 they return the sub-model's whole
    `BaseModelOutputWithPooling`, whose `pooler_output` is that same tensor.
    """
    return getattr(out, "pooler_output", out)


class ImageTower(torch.nn.Module):
    def __init__(self, m):
        super().__init__()
        self.m = m

    def forward(self, pixel_values):
        f = pooled(self.m.get_image_features(pixel_values=pixel_values))
        return f / f.norm(dim=-1, keepdim=True)


class TextTower(torch.nn.Module):
    def __init__(self, m):
        super().__init__()
        self.m = m

    def forward(self, input_ids):
        f = pooled(self.m.get_text_features(input_ids=input_ids))
        return f / f.norm(dim=-1, keepdim=True)


def sha256(p: pathlib.Path) -> str:
    h = hashlib.sha256()
    if p.is_dir():
        # Hash the package's file list + contents, sorted, so it is stable.
        for f in sorted(x for x in p.rglob("*") if x.is_file()):
            h.update(str(f.relative_to(p)).encode())
            h.update(f.read_bytes())
    else:
        h.update(p.read_bytes())
    return h.hexdigest()


def cosine(a, b):
    a = np.asarray(a, dtype=np.float64).ravel()
    b = np.asarray(b, dtype=np.float64).ravel()
    return float(a @ b / (np.linalg.norm(a) * np.linalg.norm(b)))


def build_samples(model, model_dir, sample_dir):
    """(image samples, text samples, were_they_real) for fidelity measurement.

    Each sample is (model input, PyTorch reference embedding) so a Core ML
    tower can be scored against PyTorch on exactly the input it will see.
    """
    from PIL import Image
    img_mod, txt_mod = ImageTower(model).eval(), TextTower(model).eval()

    paths = []
    if sample_dir:
        exts = {".jpg", ".jpeg", ".png", ".heic", ".tif", ".tiff", ".webp"}
        paths = sorted(f for f in pathlib.Path(sample_dir).rglob("*")
                       if f.suffix.lower() in exts)[:24]

    imgs, real = [], bool(paths)
    if real:
        for f in paths:
            try:
                pil = Image.open(f).convert("RGB").resize((224, 224), Image.BICUBIC)
            except Exception:
                continue
            u8 = np.asarray(pil, dtype=np.uint8)
            t = torch.from_numpy(((u8.astype(np.float32) / 255.0) - 0.5) / 0.5)
            t = t.permute(2, 0, 1).unsqueeze(0).contiguous()
            with torch.no_grad():
                imgs.append((pil, img_mod(t).numpy()))
        real = len(imgs) > 0
    if not imgs:
        # Last resort, and never allowed to approve compression.
        u8 = (np.random.default_rng(0).random((224, 224, 3)) * 255).astype(np.uint8)
        t = torch.from_numpy(((u8.astype(np.float32) / 255.0) - 0.5) / 0.5)
        t = t.permute(2, 0, 1).unsqueeze(0).contiguous()
        with torch.no_grad():
            imgs.append((Image.fromarray(u8), img_mod(t).numpy()))
        real = False

    # Real phrases, not random ids: the token-embedding table is what int8 hurts
    # most, and random ids sample it uniformly instead of where queries land.
    tok = SiglipTokenizer.from_pretrained(model_dir)
    texts = []
    for phrase in ("a crowd of people", "a document or screenshot of text",
                   "food on a plate", "a city skyline at night",
                   "a beach with the sea", "a racing car"):
        ids = tok(phrase, padding="max_length", max_length=TEXT_LEN,
                  truncation=True, return_tensors="np")["input_ids"].astype(np.int32)
        with torch.no_grad():
            ref = txt_mod(torch.from_numpy(ids)).numpy()
        texts.append((ids, ref))
    return imgs, texts, real


def convert(model_dir: pathlib.Path, out: pathlib.Path, quantize: str,
            target: str = "macos13", sample_dir=None):
    dep = TARGETS[target]
    print(f"[1/6] loading {model_dir}")
    model = SiglipModel.from_pretrained(model_dir).eval()
    proc = SiglipProcessor.from_pretrained(model_dir)
    dim = model.config.text_config.hidden_size
    print(f"      embedding dim: {dim}")

    out.mkdir(parents=True, exist_ok=True)
    report = {}
    samples, text_samples, real_samples = build_samples(model, model_dir, sample_dir)

    # ---- image tower -------------------------------------------------------
    print("[2/6] tracing + converting image tower")
    img_u8 = (np.random.default_rng(0).random((224, 224, 3)) * 255).astype(np.uint8)
    img_ex = torch.from_numpy(
        ((img_u8.astype(np.float32) / 255.0) - 0.5) / 0.5
    ).permute(2, 0, 1).unsqueeze(0).contiguous()
    img_mod = ImageTower(model).eval()
    with torch.no_grad():
        img_ref = img_mod(img_ex).numpy()
    traced = torch.jit.trace(img_mod, img_ex, strict=False)
    img_ml = ct.convert(
        traced,
        inputs=[ct.ImageType(name="image", shape=(1, 3, 224, 224),
                             scale=IMG_SCALE, bias=IMG_BIAS,
                             color_layout=ct.colorlayout.RGB)],
        outputs=[ct.TensorType(name="embedding")],
        minimum_deployment_target=dep,
        compute_precision=ct.precision.FLOAT16,
        convert_to="mlprogram",
    )

    # ---- text tower --------------------------------------------------------
    print("[3/6] tracing + converting text tower")
    txt_ex = torch.randint(0, model.config.text_config.vocab_size,
                           (1, TEXT_LEN), dtype=torch.int32)
    txt_mod = TextTower(model).eval()
    with torch.no_grad():
        txt_ref = txt_mod(txt_ex).numpy()
    traced_t = torch.jit.trace(txt_mod, txt_ex, strict=False)
    txt_ml = ct.convert(
        traced_t,
        inputs=[ct.TensorType(name="input_ids", shape=(1, TEXT_LEN), dtype=np.int32)],
        outputs=[ct.TensorType(name="embedding")],
        minimum_deployment_target=dep,
        compute_precision=ct.precision.FLOAT16,
        convert_to="mlprogram",
    )

    # ---- save the fp16 packages before validating --------------------------
    # Conversion is the expensive part and prediction runs the Core ML runtime,
    # which can take the whole process down. Get the artifacts on disk first.
    img_p = out / "SiglipImage.mlpackage"
    txt_p = out / "SiglipText.mlpackage"
    for p_ in (img_p, txt_p):
        if p_.exists():
            shutil.rmtree(p_)
    img_ml.save(str(img_p))
    txt_ml.save(str(txt_p))
    print(f"      saved fp16: {_dirsize(img_p)/1e6:.1f} MB image, {_dirsize(txt_p)/1e6:.1f} MB text")

    # ---- fidelity against PyTorch -----------------------------------------
    # The question is not "did it convert" but "does it still point the same
    # way": retrieval is a dot product, so a few degrees of drift reorders
    # results. Measure it on real photographs (see the note on MIN_COSINE).
    print(f"[4/6] checking fidelity on {len(samples)} "
          f"{'real photo(s)' if real_samples else 'RANDOM NOISE sample(s)'}", flush=True)
    if not real_samples:
        print("      WARNING: no --sample-images given. Noise cannot detect")
        print("               quantisation damage; compression stays off.")

    def tower_fidelity(mdl, kind):
        """Mean/min cosine of a Core ML tower against PyTorch over the samples."""
        cs = []
        for pil, ref in samples if kind == "image" else text_samples:
            feed = {"image": pil} if kind == "image" else {"input_ids": pil}
            got = list(mdl.predict(feed).values())[0]
            cs.append(cosine(ref, got))
        return float(np.mean(cs)), float(np.min(cs))

    try:
        for kind, mdl in (("image", img_ml), ("text", txt_ml)):
            mean, lo = tower_fidelity(mdl, kind)
            report[f"{kind}_cosine_vs_torch_mean"] = mean
            report[f"{kind}_cosine_vs_torch_min"] = lo
            print(f"      {kind} fp16: mean {mean:.6f}  min {lo:.6f}")
            if lo < MIN_COSINE:
                print(f"      WARNING: {kind} below {MIN_COSINE} — conversion lost accuracy")
    except Exception as e:  # noqa: BLE001
        report["fidelity_error"] = f"{type(e).__name__}: {e}"
        print(f"      could not validate in-process ({e}); artifacts are saved")

    kept = {"image": "fp16", "text": "fp16"}
    if quantize == "int8" and not real_samples:
        print("[5/6] skipping int8: it cannot be approved without real samples")
        quantize = "fp16 (int8 not evaluated: no real samples)"
    elif quantize == "int8":
        print("[5/6] trying int8 weights, per tower")
        # Decide per tower, not globally, and on real photos. Both towers of
        # SigLIP base fail this on real data even though noise says they pass.
        try:
            from coremltools.optimize.coreml import (
                OpLinearQuantizerConfig, OptimizationConfig, linear_quantize_weights)
            cfg = OptimizationConfig(
                global_config=OpLinearQuantizerConfig(mode="linear_symmetric", dtype="int8"))
            for kind in ("image", "text"):
                base = img_ml if kind == "image" else txt_ml
                q = linear_quantize_weights(base, config=cfg)
                mean, lo = tower_fidelity(q, kind)
                report[f"{kind}_cosine_int8_mean"] = mean
                report[f"{kind}_cosine_int8_min"] = lo
                ok = lo >= MIN_COSINE
                print(f"      {kind}: int8 mean {mean:.6f} min {lo:.6f}"
                      f" -> {'keep' if ok else 'reject, stay fp16'}")
                if ok:
                    kept[kind] = "int8"
                    if kind == "image":
                        img_ml = q
                    else:
                        txt_ml = q
            quantize = f"image={kept['image']},text={kept['text']}"
        except Exception as e:  # noqa: BLE001 - the fp16 models are already saved
            print(f"      int8 unavailable ({type(e).__name__}: {e}); keeping fp16")
            quantize = "fp16 (int8 failed)"
    else:
        print("[5/6] keeping fp16 weights (--quantize int8 to try shrinking)")
    report["weights_per_tower"] = kept

    # ---- save --------------------------------------------------------------
    print("[6/6] saving final weights + manifest")
    # Only rewrite a tower whose weights actually changed; the fp16 copies from
    # step 3 are already correct for any tower that stayed fp16.
    for name, path, mdl in (("image", img_p, img_ml), ("text", txt_p, txt_ml)):
        if report.get("weights_per_tower", {}).get(name) == "int8":
            shutil.rmtree(path)
            mdl.save(str(path))
    shutil.copy(model_dir / "tokenizer.json", out / "tokenizer.json")

    manifest = {
        "source_model": "google/siglip-base-patch16-224",
        "source_license": "apache-2.0",
        "validated_on": ("%d real photos" % len(samples)) if real_samples
                        else "RANDOM NOISE (not trustworthy for compression)",
        "minimum_macos": target,
        "embedding_dim": dim,
        "text_tokens": TEXT_LEN,
        "image_size": 224,
        "weights": quantize,
        "outputs_are_l2_normalised": True,
        "fidelity": report,
        "sha256": {
            "SiglipImage.mlpackage": sha256(img_p),
            "SiglipText.mlpackage": sha256(txt_p),
            "tokenizer.json": sha256(out / "tokenizer.json"),
        },
        "sizes_bytes": {
            "SiglipImage.mlpackage": _dirsize(img_p),
            "SiglipText.mlpackage": _dirsize(txt_p),
        },
    }
    (out / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
    print(json.dumps(manifest["sizes_bytes"], indent=2))
    print(f"wrote {out}")
    return manifest


def _dirsize(p: pathlib.Path) -> int:
    return sum(f.stat().st_size for f in p.rglob("*") if f.is_file())


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--model-dir", required=True, type=pathlib.Path)
    ap.add_argument("--out", required=True, type=pathlib.Path)
    ap.add_argument("--quantize", choices=["none", "int8"], default="int8")
    ap.add_argument("--target", choices=sorted(TARGETS), default="macos13",
                    help="Core ML minimum deployment target (default macos13)")
    ap.add_argument("--sample-images", type=pathlib.Path, default=None,
                    help="directory of real photos to measure fidelity on. "
                         "Without it, compression is never approved: random "
                         "noise cannot detect quantisation damage.")
    a = ap.parse_args()
    convert(a.model_dir, a.out, a.quantize, a.target, a.sample_images)
