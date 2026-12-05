// SigLIP image/text embeddings via Core ML, for Trove's semantic search.
//
// Loaded lazily and only when TROVE_CLIP_MODEL points at a directory holding
// SiglipImage.mlpackage and SiglipText.mlpackage (produced by
// tools/convert-siglip.py). When it is unset, missing, or fails to load — an
// older macOS, a partial download, a corrupt package — every entry point here
// returns nil and the helper carries on doing scenes/OCR/faces exactly as
// before. Semantic search is additive; it must never be able to break indexing.
//
// Both graphs L2-normalise their own output, so similarity downstream is a
// plain dot product and nothing here or in Rust needs to track norms.
import CoreGraphics
import CoreML
import Foundation

// SigLIP's trained text length. The Core ML graph has it baked in as a fixed
// shape; Rust pads/truncates token ids to match.
let CLIP_TEXT_TOKENS = 64

final class ClipModel {
    let image: MLModel
    let text: MLModel
    let imageConstraint: MLImageConstraint

    /// nil whenever embeddings are unavailable for any reason.
    static let shared: ClipModel? = {
        guard let dir = ProcessInfo.processInfo.environment["TROVE_CLIP_MODEL"],
            !dir.isEmpty
        else { return nil }
        return ClipModel(dir: URL(fileURLWithPath: dir, isDirectory: true))
    }()

    private init?(dir: URL) {
        let cfg = MLModelConfiguration()
        // .all lets Core ML put the vision tower on the Neural Engine, which is
        // the whole reason this is affordable over a large library.
        cfg.computeUnits = .all
        guard
            let img = ClipModel.load(dir.appendingPathComponent("SiglipImage.mlpackage"), cfg),
            let txt = ClipModel.load(dir.appendingPathComponent("SiglipText.mlpackage"), cfg),
            let desc = img.modelDescription.inputDescriptionsByName["image"],
            let constraint = desc.imageConstraint
        else { return nil }
        image = img
        text = txt
        imageConstraint = constraint
    }

    /// Compile-and-load, caching the compiled .mlmodelc beside the package.
    /// Compiling a ViT takes seconds, and the helper is launched per batch, so
    /// recompiling every time would dominate the cost of indexing.
    private static func load(_ pkg: URL, _ cfg: MLModelConfiguration) -> MLModel? {
        let fm = FileManager.default
        guard fm.fileExists(atPath: pkg.path) else { return nil }
        let cached = pkg.deletingPathExtension().appendingPathExtension("mlmodelc")
        // Only reuse the cache if it is newer than the package it came from.
        // Without this check a re-downloaded or replaced model keeps serving
        // embeddings from the old compiled copy — silently, and in a way that
        // would mix two models' vectors in one index.
        if fm.fileExists(atPath: cached.path) {
            let date = { (u: URL) in
                (try? fm.attributesOfItem(atPath: u.path)[.modificationDate]) as? Date
            }
            if let c = date(cached), let p = date(pkg), c >= p,
                let m = try? MLModel(contentsOf: cached, configuration: cfg)
            {
                return m
            }
            try? fm.removeItem(at: cached)
        }
        guard let compiled = try? MLModel.compileModel(at: pkg) else { return nil }
        // Move it next to the package so the next launch skips compilation. If
        // the move fails (read-only dir, race with another helper) just use the
        // temporary copy for this run.
        if (try? fm.replaceItemAt(cached, withItemAt: compiled)) == nil {
            _ = try? fm.moveItem(at: compiled, to: cached)
        }
        let use = fm.fileExists(atPath: cached.path) ? cached : compiled
        return try? MLModel(contentsOf: use, configuration: cfg)
    }

    /// Embed an already-decoded image.
    ///
    /// The 224x224 scaling is done here rather than left to Core ML. Handing
    /// MLFeatureValue an arbitrary-sized CGImage and letting it fit the input
    /// constraint measured 0.948 cosine against SiglipImageProcessor's own
    /// output — roughly 18 degrees of drift, which is large next to a
    /// text-to-image signal that peaks around 0.08. Its default scaler and
    /// colour handling simply aren't SigLIP's. So: stretch to exactly 224x224
    /// in sRGB, matching SiglipImageProcessor (a plain resize, no aspect
    /// preservation and no centre crop — the model is trained on squashed
    /// images, and cropping would silently discard the edges of every photo).
    /// Passing an image that already matches the constraint leaves Core ML
    /// nothing to rescale.
    func embed(image cg: CGImage) -> [Float]? {
        guard let square = ClipModel.scaleToInput(cg, side: 224),
            let value = try? MLFeatureValue(
                cgImage: square, constraint: imageConstraint, options: nil),
            let input = try? MLDictionaryFeatureProvider(dictionary: ["image": value]),
            let out = try? image.prediction(from: input)
        else { return nil }
        return ClipModel.floats(out)
    }

    /// Stretch to side x side by exact area averaging.
    ///
    /// Measured against SiglipImageProcessor on a real 5712x4284 photo:
    ///   CGContext .high draw      0.9873
    ///   vImageScale high quality  0.9725
    ///   ImageIO 448 then stretch  0.9821
    ///   aspect-preserve, stretch  0.9056
    /// None of Apple's scalers antialias well at an 11x reduction, and the
    /// aspect-preserving variants are worst because SigLIP is trained on
    /// squashed images: the resample has to be anisotropic, reducing each axis
    /// at its own factor (25.5x and 19.1x for that photo). Area averaging is
    /// the ideal filter for a reduction of this size, is separable and exact,
    /// and depends on no framework behaviour. Embeddings are computed once and
    /// stored, so a scaler that quietly degrades them means re-indexing the
    /// whole library to undo it — worth doing by hand.
    ///
    /// Upscaling (a source smaller than `side`) degenerates to nearest
    /// neighbour, which is fine: such images carry no detail to preserve.
    static func scaleToInput(_ cg: CGImage, side: Int) -> CGImage? {
        let w = cg.width, h = cg.height
        guard w > 0, h > 0, side > 0,
            let space = CGColorSpace(name: CGColorSpace.sRGB),
            let ctx = CGContext(
                data: nil, width: w, height: h, bitsPerComponent: 8,
                bytesPerRow: w * 4, space: space,
                bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)
        else { return nil }
        // Draw at native size: no scaling here, so no quality is lost yet.
        ctx.draw(cg, in: CGRect(x: 0, y: 0, width: w, height: h))
        guard let base = ctx.data else { return nil }
        let src = base.bindMemory(to: UInt8.self, capacity: w * h * 4)

        // Horizontal pass: w -> side, fractional coverage weights.
        var mid = [Float](repeating: 0, count: h * side * 3)
        let sx = Double(w) / Double(side)
        for y in 0..<h {
            let row = y * w
            for ox in 0..<side {
                let x0 = Double(ox) * sx, x1 = x0 + sx
                var r: Float = 0, g: Float = 0, b: Float = 0, wsum: Float = 0
                var xi = Int(x0)
                while Double(xi) < x1 && xi < w {
                    let wt = Float(min(x1, Double(xi + 1)) - max(x0, Double(xi)))
                    let p = (row + xi) * 4
                    r += Float(src[p]) * wt
                    g += Float(src[p + 1]) * wt
                    b += Float(src[p + 2]) * wt
                    wsum += wt
                    xi += 1
                }
                if wsum <= 0 { wsum = 1 }
                let o = (y * side + ox) * 3
                mid[o] = r / wsum
                mid[o + 1] = g / wsum
                mid[o + 2] = b / wsum
            }
        }

        // Vertical pass: h -> side, straight into RGBX bytes.
        var outBytes = [UInt8](repeating: 255, count: side * side * 4)
        let sy = Double(h) / Double(side)
        for oy in 0..<side {
            let y0 = Double(oy) * sy, y1 = y0 + sy
            for ox in 0..<side {
                var r: Float = 0, g: Float = 0, b: Float = 0, wsum: Float = 0
                var yi = Int(y0)
                while Double(yi) < y1 && yi < h {
                    let wt = Float(min(y1, Double(yi + 1)) - max(y0, Double(yi)))
                    let o = (yi * side + ox) * 3
                    r += mid[o] * wt
                    g += mid[o + 1] * wt
                    b += mid[o + 2] * wt
                    wsum += wt
                    yi += 1
                }
                if wsum <= 0 { wsum = 1 }
                let d = (oy * side + ox) * 4
                outBytes[d] = UInt8(clamping: Int((r / wsum).rounded()))
                outBytes[d + 1] = UInt8(clamping: Int((g / wsum).rounded()))
                outBytes[d + 2] = UInt8(clamping: Int((b / wsum).rounded()))
            }
        }

        // Data(outBytes) owns its own copy, so the provider cannot outlive its
        // pixels. Handing CGDataProvider a pointer into a local buffer and
        // relying on CGImage.copy() to deep-copy is a use-after-free: copy()
        // may share the backing store, and the result reads freed memory —
        // which showed up as a plausible-looking 0.965 cosine rather than an
        // obvious crash.
        let pixels = Data(outBytes)
        guard let provider = CGDataProvider(data: pixels as CFData) else { return nil }
        return CGImage(
            width: side, height: side, bitsPerComponent: 8, bitsPerPixel: 32,
            bytesPerRow: side * 4, space: space,
            bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.noneSkipLast.rawValue),
            provider: provider, decode: nil, shouldInterpolate: false,
            intent: .defaultIntent)
    }

    /// Embed pre-tokenised text. Ids are padded/truncated to the fixed length
    /// the graph was converted with.
    func embed(tokens: [Int32]) -> [Float]? {
        guard
            let arr = try? MLMultiArray(
                shape: [1, NSNumber(value: CLIP_TEXT_TOKENS)], dataType: .int32)
        else { return nil }
        for i in 0..<CLIP_TEXT_TOKENS {
            arr[i] = NSNumber(value: i < tokens.count ? tokens[i] : 0)
        }
        guard
            let input = try? MLDictionaryFeatureProvider(dictionary: ["input_ids": arr]),
            let out = try? text.prediction(from: input)
        else { return nil }
        return ClipModel.floats(out)
    }

    /// Pull the single embedding output out, whatever Core ML named it.
    private static func floats(_ out: MLFeatureProvider) -> [Float]? {
        for name in out.featureNames {
            guard let m = out.featureValue(for: name)?.multiArrayValue else { continue }
            var v = [Float](repeating: 0, count: m.count)
            for i in 0..<m.count { v[i] = m[i].floatValue }
            return v
        }
        return nil
    }
}

/// Little-endian float32 bytes, base64'd — the same shape as the existing face
/// embeddings, so the Rust side already knows how to read it. Rust narrows to
/// f16 for storage; keeping the wire format f32 avoids depending on Float16,
/// which isn't available on all the targets build.rs compiles for.
func base64Floats(_ v: [Float]) -> String {
    var data = Data(capacity: v.count * 4)
    for f in v {
        var le = f.bitPattern.littleEndian
        withUnsafeBytes(of: &le) { data.append(contentsOf: $0) }
    }
    return data.base64EncodedString()
}
