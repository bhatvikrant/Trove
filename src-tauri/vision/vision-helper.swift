// macOS Vision CLI for Trove. Three modes:
//   vision-helper <image-path>   → one JSON object for that image
//   vision-helper                → read image paths from stdin (one per line),
//                                  process them concurrently (all cores),
//                                  print one JSON line per image (any order)
//   vision-helper --embed-text   → read one JSON array of token ids per line,
//                                  print {"embedding":"<base64 f32>"} per line
// JSON: {"path":"…","labels":[{"label":"…","confidence":0.9}],"text":"…"}
// With TROVE_CLIP_MODEL set and loadable, each image object also carries
// "embedding" (see clip.swift). Without it, output is unchanged.
import CoreGraphics
import Foundation
import ImageIO
import Vision

let outLock = NSLock()
let MAX_DIM = 2560 // downsample cap — plenty for classification and most OCR
// OCR quality is chosen by the app: "accurate" (default, slower) or "fast".
let fastOCR = ProcessInfo.processInfo.environment["TROVE_OCR_MODE"] == "fast"

func emit(_ obj: [String: Any]) {
    guard let data = try? JSONSerialization.data(withJSONObject: obj),
        let s = String(data: data, encoding: .utf8)
    else { return }
    outLock.lock()
    print(s)
    // Flush every line, don't wait for exit.
    //
    // stdout is a pipe here, not a terminal, so libc block-buffers it: without
    // this the reply sits in the buffer until the process ends. That is
    // invisible in the one-shot modes, which exit straight afterwards, and a
    // deadlock in --embed-text, where the caller keeps one helper alive across
    // queries and waits for each answer before sending the next.
    fflush(stdout)
    outLock.unlock()
}

// Decode a downsampled image straight from disk via ImageIO — much cheaper than
// fully decoding a 12MP+ photo, and it applies the EXIF orientation.
func loadDownsampled(_ path: String) -> CGImage? {
    guard let src = CGImageSourceCreateWithURL(URL(fileURLWithPath: path) as CFURL, nil)
    else { return nil }
    let opts: [CFString: Any] = [
        kCGImageSourceCreateThumbnailFromImageAlways: true,
        kCGImageSourceThumbnailMaxPixelSize: MAX_DIM,
        kCGImageSourceCreateThumbnailWithTransform: true,
    ]
    return CGImageSourceCreateThumbnailAtIndex(src, 0, opts as CFDictionary)
}

// Each call builds its own requests so workers don't share Vision state.
func process(_ path: String) -> [String: Any] {
    guard let cg = loadDownsampled(path) else {
        return ["path": path, "labels": [], "text": ""]
    }
    let handler = VNImageRequestHandler(cgImage: cg, options: [:])
    let classify = VNClassifyImageRequest()
    let ocr = VNRecognizeTextRequest()
    // .accurate is best for text but ANE-bound (serializes); .fast is CPU-based
    // (parallelizes) and much quicker. Chosen via the app's setting.
    ocr.recognitionLevel = fastOCR ? .fast : .accurate
    ocr.usesLanguageCorrection = !fastOCR
    let faceReq = VNDetectFaceRectanglesRequest()

    var labels: [[String: Any]] = []
    var text = ""
    var faces: [[String: Any]] = []
    do {
        try handler.perform([classify, ocr, faceReq])
        if let results = classify.results {
            for o in results where o.confidence > 0.2 {
                labels.append(["label": o.identifier, "confidence": Double(o.confidence)])
                if labels.count >= 8 { break }
            }
        }
        if let results = ocr.results {
            text = results
                .compactMap { $0.topCandidates(1).first?.string }
                .joined(separator: " ")
        }
        // Score capture quality and drop poor faces before embedding/clustering.
        var observed = faceReq.results ?? []
        if !observed.isEmpty {
            let quality = VNDetectFaceCaptureQualityRequest()
            quality.inputFaceObservations = observed
            if (try? handler.perform([quality])) != nil, let q = quality.results {
                observed = q
            }
        }
        faces = detectFaces(observed, in: cg)
    } catch {}
    var out: [String: Any] = ["path": path, "labels": labels, "text": text, "faces": faces]
    // Reuse the CGImage the Vision passes already decoded — the marginal cost
    // of the embedding is the forward pass, not another decode of a 12MP photo.
    if let clip = ClipModel.shared, let v = clip.embed(image: cg) {
        out["embedding"] = base64Floats(v)
    }
    return out
}

// For each detected face: a top-left-origin normalized box plus an embedding
// (Vision feature print of a tight crop, base64 of its float bytes). Low
// capture-quality faces are skipped so they don't pollute clusters.
func detectFaces(_ observations: [VNFaceObservation], in cg: CGImage) -> [[String: Any]] {
    let W = CGFloat(cg.width)
    let H = CGFloat(cg.height)
    var out: [[String: Any]] = []
    for f in observations {
        if let q = f.faceCaptureQuality, q < 0.3 { continue }
        let b = f.boundingBox // normalized, origin bottom-left
        // Stored box (top-left origin) for the thumbnail.
        let sx = Double(b.origin.x)
        let sw = Double(b.width)
        let sh = Double(b.height)
        let sy = Double(1 - (b.origin.y + b.height))

        // Crop with margin (still bottom-left) → pixel rect (top-left) for print.
        let m: CGFloat = 0.25
        let cx = max(0, b.origin.x - b.width * m)
        let cyb = max(0, b.origin.y - b.height * m)
        let cw = min(1 - cx, b.width * (1 + 2 * m))
        let ch = min(1 - cyb, b.height * (1 + 2 * m))
        let rect = CGRect(
            x: Int(cx * W),
            y: Int((1 - (cyb + ch)) * H),
            width: max(1, Int(cw * W)),
            height: max(1, Int(ch * H))
        )
        guard let crop = cg.cropping(to: rect) else { continue }

        let fpReq = VNGenerateImageFeaturePrintRequest()
        let fh = VNImageRequestHandler(cgImage: crop, options: [:])
        do {
            try fh.perform([fpReq])
            if let fp = fpReq.results?.first as? VNFeaturePrintObservation {
                out.append([
                    "x": sx, "y": sy, "w": sw, "h": sh,
                    "embedding": fp.data.base64EncodedString(),
                ])
            }
        } catch {}
    }
    return out
}

// Swift only allows top-level statements in a file called main.swift, and this
// binary is built from two files (see build.rs), so the entry point is explicit
// and swiftc is passed -parse-as-library.
@main
struct Helper {
    static func main() {
        let args = CommandLine.arguments
        if args.count >= 2 && args[1] == "--embed-text" {
            embedTextLoop()
        } else if args.count >= 2 {
            emit(process(args[1]))
        } else {
            batchFromStdin()
        }
    }

    /// One query per line, as a JSON array of token ids. Rust owns tokenisation
    /// (it has the tokenizer.json), so this stays a thin Core ML shim. Emits an
    /// "error" key rather than an empty embedding when the model is
    /// unavailable, so the caller can tell "not configured" from "no result".
    static func embedTextLoop() {
        while let line = readLine(strippingNewline: true) {
            if line.isEmpty { continue }
            guard let data = line.data(using: .utf8),
                let ids = (try? JSONSerialization.jsonObject(with: data)) as? [Any]
            else {
                emit(["error": "bad token array"])
                continue
            }
            let tokens = ids.compactMap { ($0 as? NSNumber)?.int32Value }
            if let clip = ClipModel.shared, let v = clip.embed(tokens: tokens) {
                emit(["embedding": base64Floats(v)])
            } else {
                emit(["error": "clip model unavailable"])
            }
        }
        fflush(stdout)
    }

    static func batchFromStdin() {
        var paths: [String] = []
        while let line = readLine(strippingNewline: true) {
            if !line.isEmpty { paths.append(line) }
        }
        DispatchQueue.concurrentPerform(iterations: paths.count) { i in
            emit(process(paths[i]))
        }
        fflush(stdout)
    }
}
