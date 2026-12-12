//! Which action, 360° or drone camera made a file, so its footage can have a
//! folder of its own inside the day: `16/GoPro HERO13 Black`, `16/Insta360 X4`.
//!
//! Phones and ordinary cameras aren't named: their photos and videos go in the
//! type folders as before. Only cameras whose footage people keep apart are:
//!
//! - **GoPro.** Photos say `Make: GoPro`, `Model: HERO13 Black` in EXIF. Videos
//!   name their tracks `GoPro H.265`, `GoPro AAC`, `GoPro MET`, and carry the
//!   model (`HERO13 Black`) in the GPMF block in `moov/udta`.
//! - **Insta360.** `.insp` photos are JPEGs with `Make: Arashi Vision`,
//!   `Model: Insta360 X4`. `.insv` videos are MP4s; the model is looked for in
//!   `moov` and in the trailer Insta360 appends after the video.
//! - **DJI.** Photos say `Make: DJI`. Videos are known by their `DJI_0001.MP4`
//!   name. The model is left out: DJI writes codes like `FC3582`.
//!
//! The model is used when the file says it. When it doesn't, the brand alone
//! is the folder, and the plan borrows the model from other files of the same
//! brand that day when there's only one (see `plan`).

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Camera {
    pub brand: &'static str,
    /// As the camera writes it, without the brand: `HERO13 Black`, `X4`.
    pub model: Option<String>,
}

impl Camera {
    /// The folder name: brand and model, safe to use as one path component.
    pub fn folder(&self) -> String {
        let name = match &self.model {
            Some(m) => format!("{} {m}", self.brand),
            None => self.brand.to_string(),
        };
        name.replace(['/', ':', '\\'], "-")
    }
}

/// The camera that made this file, if it's one that gets its own folder.
pub fn detect(path: &Path, name: &str, kind: &str, ext: &str) -> Option<Camera> {
    match kind {
        "image" if matches!(ext, "jpg" | "jpeg" | "insp" | "dng" | "gpr") => from_exif(path),
        "video" if matches!(ext, "mp4" | "mov" | "insv" | "360") => from_video(path, name, ext),
        _ => None,
    }
}

fn from_exif(path: &Path) -> Option<Camera> {
    let f = File::open(path).ok()?;
    let exif = exif::Reader::new().read_from_container(&mut BufReader::new(f)).ok()?;
    let text = |tag| -> Option<String> {
        match &exif.get_field(tag, exif::In::PRIMARY)?.value {
            exif::Value::Ascii(v) => {
                let s = String::from_utf8_lossy(v.first()?).trim_matches(|c: char| c == '\0' || c.is_whitespace()).to_string();
                (!s.is_empty()).then_some(s)
            }
            _ => None,
        }
    };
    from_make_model(text(exif::Tag::Make).as_deref(), text(exif::Tag::Model).as_deref())
}

/// The camera from EXIF `Make` and `Model`.
pub fn from_make_model(make: Option<&str>, model: Option<&str>) -> Option<Camera> {
    let make = make.unwrap_or("").trim();
    let model = model.map(str::trim).filter(|m| !m.is_empty());
    let lower = make.to_lowercase();
    if lower == "gopro" {
        return Some(Camera { brand: "GoPro", model: model.map(|m| strip_brand(m, "GoPro")) });
    }
    if lower.contains("arashi") || lower.contains("insta360") || model.is_some_and(|m| m.to_lowercase().starts_with("insta360")) {
        let m = model.map(|m| strip_brand(m, "Insta360")).filter(|m| !m.is_empty());
        return Some(Camera { brand: "Insta360", model: m });
    }
    if lower == "dji" {
        return Some(Camera { brand: "DJI", model: None });
    }
    None
}

/// `Insta360 X4` → `X4`; `HERO13 Black` stays.
fn strip_brand(model: &str, brand: &str) -> String {
    let m = model.trim();
    match m.get(..brand.len()) {
        Some(head) if head.eq_ignore_ascii_case(brand) => m[brand.len()..].trim().to_string(),
        _ => m.to_string(),
    }
}

/// How much of `moov` and of the end of a file is read. `moov` is a few
/// hundred KB for an hour of GoPro footage; Insta360's trailer keeps its
/// camera details near the end, after the gyro data.
const MOOV_LIMIT: u64 = 16 << 20;
const TAIL: u64 = 1 << 20;

fn from_video(path: &Path, name: &str, ext: &str) -> Option<Camera> {
    let mut f = File::open(path).ok()?;
    let moov = read_moov(&mut f).unwrap_or_default();
    if let Some(cam) = from_moov(&moov) {
        return Some(cam);
    }
    if ext == "insv" {
        let tail = read_tail(&mut f).unwrap_or_default();
        return Some(Camera { brand: "Insta360", model: insta360_model(&tail) });
    }
    is_dji_name(name).then_some(Camera { brand: "DJI", model: None })
}

/// The camera from the bytes of an MP4's `moov` box.
pub fn from_moov(moov: &[u8]) -> Option<Camera> {
    // GoPro names every track after itself.
    let gopro = [&b"GoPro H.26"[..], b"GoPro AVC", b"GoPro AAC", b"GoPro MET", b"GoPro TCD"]
        .iter()
        .any(|needle| find(moov, needle).is_some());
    if gopro {
        return Some(Camera { brand: "GoPro", model: gopro_model(moov) });
    }
    insta360_model(moov).map(|m| Camera { brand: "Insta360", model: Some(m) })
}

/// `HERO13 Black` from GoPro's metadata, as a NUL-terminated string.
fn gopro_model(b: &[u8]) -> Option<String> {
    let mut from = 0;
    while let Some(i) = find(&b[from..], b"HERO").map(|i| i + from) {
        from = i + 4;
        if !b.get(i + 4).is_some_and(u8::is_ascii_digit) {
            continue;
        }
        let s = printable_run(&b[i..], 24)?;
        if b.get(i + s.len()) == Some(&0) {
            return Some(s);
        }
    }
    None
}

/// `X4` from `Insta360 X4` written anywhere in these bytes.
fn insta360_model(b: &[u8]) -> Option<String> {
    let mut from = 0;
    while let Some(i) = find(&b[from..], b"Insta360").map(|i| i + from) {
        from = i + 8;
        let Some(run) = printable_run(&b[i..], 32) else { continue };
        let model = strip_brand(&run, "Insta360");
        // A model is short and starts with a letter or digit: X4, ONE RS, GO 3.
        if !model.is_empty() && model.len() <= 16 && model.chars().next().is_some_and(|c| c.is_ascii_alphanumeric()) {
            return Some(model);
        }
    }
    None
}

/// Letters, digits, spaces, dots and dashes from the start of `b`, trimmed.
fn printable_run(b: &[u8], max: usize) -> Option<String> {
    let n = b.iter().take(max).take_while(|c| c.is_ascii_alphanumeric() || matches!(c, b' ' | b'.' | b'-')).count();
    let s = String::from_utf8_lossy(&b[..n]).trim().to_string();
    (!s.is_empty()).then_some(s)
}

/// `DJI_0001.MP4`, `DJI_20240512123000_0001_D.MP4`.
fn is_dji_name(name: &str) -> bool {
    let up = name.to_ascii_uppercase();
    up.strip_prefix("DJI_").is_some_and(|rest| rest.chars().next().is_some_and(|c| c.is_ascii_digit()))
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// The `moov` box, wherever it sits among the top-level boxes.
fn read_moov(f: &mut File) -> Option<Vec<u8>> {
    let len = f.metadata().ok()?.len();
    let mut pos = 0u64;
    while pos + 8 <= len {
        f.seek(SeekFrom::Start(pos)).ok()?;
        let mut h = [0u8; 16];
        f.read_exact(&mut h[..8]).ok()?;
        let mut size = u32::from_be_bytes(h[..4].try_into().ok()?) as u64;
        let mut header = 8;
        if size == 1 {
            f.read_exact(&mut h[8..16]).ok()?;
            size = u64::from_be_bytes(h[8..16].try_into().ok()?);
            header = 16;
        } else if size == 0 {
            size = len - pos;
        }
        if size < header {
            return None;
        }
        if &h[4..8] == b"moov" {
            let body = (size - header).min(MOOV_LIMIT);
            let mut buf = vec![0u8; body as usize];
            f.read_exact(&mut buf).ok()?;
            return Some(buf);
        }
        pos += size;
    }
    None
}

fn read_tail(f: &mut File) -> Option<Vec<u8>> {
    let len = f.metadata().ok()?.len();
    let start = len.saturating_sub(TAIL);
    f.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = Vec::with_capacity((len - start) as usize);
    f.take(TAIL).read_to_end(&mut buf).ok()?;
    Some(buf)
}

/// Low-resolution proxies whose name differs from their clip's: the names
/// the clip may have, without extension, in the order to try them.
///
/// - GoPro HERO5 and later: `GL010001.LRV` belongs to `GX010001.MP4` (HEVC)
///   or `GH010001.MP4` (H.264).
/// - Insta360: `LRV_20240512_103000_01_001.lrv` belongs to
///   `VID_20240512_103000_00_001.insv`; the two-digit lens code differs.
pub fn proxy_partners(stem: &str) -> Vec<String> {
    let up = stem.to_ascii_uppercase();
    if up.len() == 8 && up.starts_with("GL") && up[2..].bytes().all(|b| b.is_ascii_digit()) {
        return ["GX", "GH"].iter().map(|p| format!("{p}{}", &stem[2..])).collect();
    }
    if let Some(rest) = up.strip_prefix("LRV_") {
        // date _ time _ lens _ sequence
        let parts: Vec<&str> = rest.split('_').collect();
        if parts.len() == 4 {
            return ["00", "10", "01", "11"]
                .iter()
                .map(|lens| format!("VID_{}_{}_{lens}_{}", parts[0], parts[1], parts[3]))
                .collect();
        }
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_from_exif() {
        let go = from_make_model(Some("GoPro"), Some("HERO13 Black")).unwrap();
        assert_eq!(go.folder(), "GoPro HERO13 Black");
        let insta = from_make_model(Some("Arashi Vision"), Some("Insta360 X4")).unwrap();
        assert_eq!(insta.folder(), "Insta360 X4");
        assert_eq!(from_make_model(Some("Arashi Vision"), None).unwrap().folder(), "Insta360");
        assert_eq!(from_make_model(Some("DJI"), Some("FC3582")).unwrap().folder(), "DJI");
        assert_eq!(from_make_model(Some("Apple"), Some("iPhone 15 Pro")), None);
        assert_eq!(from_make_model(None, None), None);
    }

    #[test]
    fn gopro_from_moov() {
        // Shaped like a HERO13's udta: serial, then the model, NUL-terminated.
        let mut moov = b"....hdlr....vide....GoPro H.265\0....".to_vec();
        moov.extend_from_slice(b"\x84\xed\xc3C3534250599797\0HERO13 Black\0\0\0");
        assert_eq!(from_moov(&moov).unwrap().folder(), "GoPro HERO13 Black");
        // A track name alone still says GoPro.
        assert_eq!(from_moov(b"..GoPro AAC\0..").unwrap().folder(), "GoPro");
        // "HERO" not followed by a number, or not ending in NUL, isn't a model.
        assert_eq!(from_moov(b"GoPro MET\0HEROIC\0HERO9 Black").unwrap().folder(), "GoPro");
        assert_eq!(from_moov(b"plain old video"), None);
    }

    #[test]
    fn insta360_model_anywhere() {
        assert_eq!(insta360_model(b"\x12\x0bInsta360 X4\x1a\x08IAQEJ123"), Some("X4".into()));
        assert_eq!(insta360_model(b"..Insta360 ONE RS\0.."), Some("ONE RS".into()));
        assert_eq!(insta360_model(b"..Insta360\0.."), None);
    }

    #[test]
    fn dji_names() {
        assert!(is_dji_name("DJI_0001.MP4"));
        assert!(is_dji_name("dji_20240512123000_0001_D.mp4"));
        assert!(!is_dji_name("DJI_Logo.png"));
        assert!(!is_dji_name("IMG_0001.MP4"));
    }

    #[test]
    fn proxies_find_their_clip() {
        assert_eq!(proxy_partners("GL010001"), vec!["GX010001", "GH010001"]);
        assert_eq!(proxy_partners("LRV_20240512_103000_01_001")[0], "VID_20240512_103000_00_001");
        assert!(proxy_partners("GX010001").is_empty());
        assert!(proxy_partners("IMG_0001").is_empty());
    }
}
