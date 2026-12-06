use base64::Engine;
use serde::Deserialize;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};

#[derive(Deserialize)]
struct RawLabel {
    label: String,
}

#[derive(Deserialize)]
struct RawFace {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    embedding: String, // base64 of little-endian f32 bytes
}

#[derive(Deserialize)]
struct RawResult {
    path: String,
    #[serde(default)]
    labels: Vec<RawLabel>,
    #[serde(default)]
    text: String,
    #[serde(default)]
    faces: Vec<RawFace>,
    /// base64 of little-endian f32s. Absent unless the CLIP model is installed,
    /// which is the normal case — it is a ~405 MB opt-in download.
    #[serde(default)]
    embedding: Option<String>,
}

pub struct Face {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub embedding: Vec<u8>, // raw f32 bytes
}

pub struct VisionData {
    pub labels: Vec<String>,
    pub text: String,
    pub faces: Vec<Face>,
    /// The semantic embedding, when the CLIP model is installed.
    pub embedding: Option<Vec<f32>>,
}

/// Decode base64'd little-endian f32s into a vector of the expected width.
fn decode_floats(b64: &str, dim: usize) -> Option<Vec<f32>> {
    let raw = base64::engine::general_purpose::STANDARD
        .decode(b64.as_bytes())
        .ok()?;
    if raw.len() != dim * 4 {
        return None; // not our shape; ignore rather than misread
    }
    Some(
        raw.chunks_exact(4)
            .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect(),
    )
}

/// Run the macOS Vision helper over a batch of image paths (piped via stdin,
/// one per line) and collect path → {labels, text}. A writer thread feeds
/// stdin while we read stdout, so large batches can't deadlock on pipe buffers.
pub fn run_batch(
    helper: &Path,
    paths: &[String],
    accurate: bool,
    clip_model: Option<&Path>,
) -> HashMap<String, VisionData> {
    let mut out = HashMap::new();
    if paths.is_empty() {
        return out;
    }
    let mut cmd = Command::new(helper);
    // Only ask for embeddings when the model is actually installed. The helper
    // ignores an unset variable and produces its usual output.
    if let Some(m) = clip_model {
        cmd.env("TROVE_CLIP_MODEL", m);
    }
    let mut child = match cmd
        .env("TROVE_OCR_MODE", if accurate { "accurate" } else { "fast" })
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(c) => c,
        Err(_) => return out,
    };

    if let Some(mut stdin) = child.stdin.take() {
        let owned: Vec<String> = paths.to_vec();
        std::thread::spawn(move || {
            for p in &owned {
                if writeln!(stdin, "{p}").is_err() {
                    break;
                }
            }
            // stdin dropped here → EOF for the helper
        });
    }

    if let Some(stdout) = child.stdout.take() {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if line.trim().is_empty() {
                continue;
            }
            if let Ok(r) = serde_json::from_str::<RawResult>(&line) {
                let faces = r
                    .faces
                    .into_iter()
                    .filter_map(|f| {
                        base64::engine::general_purpose::STANDARD
                            .decode(f.embedding.as_bytes())
                            .ok()
                            .map(|embedding| Face {
                                x: f.x,
                                y: f.y,
                                w: f.w,
                                h: f.h,
                                embedding,
                            })
                    })
                    .collect();
                let embedding = r
                    .embedding
                    .as_deref()
                    .and_then(|b| decode_floats(b, crate::embed::DIM));
                out.insert(
                    r.path,
                    VisionData {
                        labels: r.labels.into_iter().map(|l| l.label).collect(),
                        text: r.text,
                        faces,
                        embedding,
                    },
                );
            }
        }
    }
    let _ = child.wait();
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_text_and_labels() {
        let img = match std::env::var("AV_VISION_IMG") {
            Ok(p) => p,
            _ => return, // no fixture provided
        };
        let helper = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("bin/vision-helper");
        if !helper.exists() {
            return;
        }
        let res = super::run_batch(&helper, std::slice::from_ref(&img), true, None);
        let d = res.get(&img).expect("result for image");
        assert!(
            !d.text.is_empty() || !d.labels.is_empty(),
            "expected some labels or text"
        );
    }
}
