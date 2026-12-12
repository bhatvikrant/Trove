use chrono::{Datelike, Local, NaiveDateTime, TimeZone};
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

/// Classify a file into a coarse asset kind from its lowercased extension.
pub fn classify(ext_lower: &str) -> &'static str {
    match ext_lower {
        "jpg" | "jpeg" | "jfif" | "png" | "gif" | "heic" | "heif" | "tif" | "tiff" | "bmp"
        | "webp" | "avif" | "psd" | "raw" | "cr2" | "cr3" | "nef" | "arw" | "dng" | "orf"
        | "rw2" | "raf" | "sr2" | "pef" | "nrw" => "image",
        "mp4" | "mov" | "m4v" | "avi" | "mkv" | "webm" | "wmv" | "flv" | "mpg" | "mpeg"
        | "3gp" | "3g2" | "m2ts" | "mts" | "ts" => "video",
        "mp3" | "wav" | "aac" | "flac" | "m4a" | "ogg" | "oga" | "opus" | "aiff" | "aif"
        | "alac" | "wma" | "aifc" => "audio",
        "pdf" => "pdf",
        _ => "other",
    }
}

/// Whether this kind is something the viewer indexes and shows.
pub fn is_media(kind: &str) -> bool {
    matches!(kind, "image" | "video" | "audio" | "pdf")
}


/// Derive local-calendar year/month/day from a unix timestamp.
pub fn ymd(ts: i64, fallback: i64) -> (i32, u32, u32) {
    let dt = Local
        .timestamp_opt(ts, 0)
        .single()
        .or_else(|| Local.timestamp_opt(fallback, 0).single());
    match dt {
        Some(d) => (d.year(), d.month(), d.day()),
        None => (1970, 1, 1),
    }
}

#[derive(Default)]
pub struct ImageExif {
    pub datetime: Option<i64>,
    pub camera: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    /// GPS altitude in metres above sea level (negative below it).
    pub alt: Option<f64>,
    /// The UTC offset the camera recorded with the capture time
    /// (`OffsetTimeOriginal`), in minutes. iPhones have written it since iOS 13.
    pub tz_min: Option<i32>,
}

/// Read capture time, camera make/model and pixel dimensions from an image's
/// EXIF in a single pass.
pub fn extract_exif(path: &Path) -> ImageExif {
    let mut out = ImageExif::default();
    let file = match File::open(path) {
        Ok(f) => f,
        Err(_) => return out,
    };
    let mut reader = BufReader::new(file);
    let exif = match exif::Reader::new().read_from_container(&mut reader) {
        Ok(e) => e,
        Err(_) => return out,
    };

    for tag in [
        exif::Tag::DateTimeOriginal,
        exif::Tag::DateTimeDigitized,
        exif::Tag::DateTime,
    ] {
        if let Some(field) = exif.get_field(tag, exif::In::PRIMARY) {
            if let exif::Value::Ascii(ref vec) = field.value {
                if let Some(ts) = vec.first().and_then(|b| parse_exif_dt(b)) {
                    out.datetime = Some(ts);
                    break;
                }
            }
        }
    }

    let make = str_field(&exif, exif::Tag::Make);
    let model = str_field(&exif, exif::Tag::Model);
    out.camera = match (make, model) {
        (Some(mk), Some(md)) => Some(combine_camera(&mk, &md)),
        (None, Some(md)) => Some(md),
        (Some(mk), None) => Some(mk),
        _ => None,
    };

    out.width = uint_field(&exif, exif::Tag::PixelXDimension)
        .or_else(|| uint_field(&exif, exif::Tag::ImageWidth));
    out.height = uint_field(&exif, exif::Tag::PixelYDimension)
        .or_else(|| uint_field(&exif, exif::Tag::ImageLength));

    out.lat = gps_decimal(&exif, exif::Tag::GPSLatitude, exif::Tag::GPSLatitudeRef);
    out.lon = gps_decimal(&exif, exif::Tag::GPSLongitude, exif::Tag::GPSLongitudeRef);
    // A 0,0 fix is a placeholder some apps write, not a photo off West Africa.
    if let (Some(la), Some(lo)) = (out.lat, out.lon) {
        if la.abs() > 90.0 || (la == 0.0 && lo == 0.0) {
            out.lat = None;
            out.lon = None;
        }
    }
    if out.lat.is_some() {
        out.alt = gps_altitude(&exif);
    }
    for tag in [
        exif::Tag::OffsetTimeOriginal,
        exif::Tag::OffsetTimeDigitized,
        exif::Tag::OffsetTime,
    ] {
        if let Some(m) = str_field(&exif, tag).and_then(|s| parse_offset(&s)) {
            out.tz_min = Some(m);
            break;
        }
    }
    out
}

/// GPS altitude in metres: `GPSAltitude` with `GPSAltitudeRef` (1 = below sea
/// level). Values outside what a camera can plausibly report are dropped.
fn gps_altitude(exif: &exif::Exif) -> Option<f64> {
    let field = exif.get_field(exif::Tag::GPSAltitude, exif::In::PRIMARY)?;
    let mut alt = match &field.value {
        exif::Value::Rational(v) => v.first()?.to_f64(),
        _ => return None,
    };
    if let Some(rf) = exif.get_field(exif::Tag::GPSAltitudeRef, exif::In::PRIMARY) {
        if let exif::Value::Byte(b) = &rf.value {
            if b.first() == Some(&1) {
                alt = -alt;
            }
        }
    }
    (alt.is_finite() && (-500.0..=20_000.0).contains(&alt)).then_some(alt)
}

/// Parse an EXIF offset string like `+05:30` or `-08:00` into minutes.
pub fn parse_offset(s: &str) -> Option<i32> {
    let s = s.trim();
    let sign = match s.as_bytes().first()? {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let (h, m) = s[1..].split_once(':')?;
    let (h, m): (i32, i32) = (h.parse().ok()?, m.parse().ok()?);
    if h > 14 || m >= 60 {
        return None;
    }
    Some(sign * (h * 60 + m))
}

/// A rough UTC offset for a longitude, in minutes, rounded to the half hour.
/// Used to place a photo in real time when the camera recorded no offset; off
/// by an hour or so near zone borders, which is fine for splitting trips.
pub fn offset_from_lon(lon: f64) -> i32 {
    ((lon / 7.5).round() as i32) * 30
}

/// The capture time as a real UTC instant. EXIF stores wall-clock time, which
/// `parse_exif_dt` reads as if it were this Mac's zone; undo that and apply the
/// zone the photo was taken in (recorded, else guessed from longitude).
/// Returns the instant and the offset used.
pub fn utc_instant(local_ts: i64, tz_min: Option<i32>, lon: Option<f64>) -> Option<(i64, i32)> {
    let off = tz_min.or_else(|| lon.map(offset_from_lon))?;
    let mac_off = Local.timestamp_opt(local_ts, 0).single()?.offset().local_minus_utc() as i64;
    Some((local_ts + mac_off - off as i64 * 60, off))
}

/// Convert an EXIF GPS coordinate (deg/min/sec rational + N/S/E/W ref) to a
/// signed decimal degree.
fn gps_decimal(exif: &exif::Exif, coord: exif::Tag, coord_ref: exif::Tag) -> Option<f64> {
    let field = exif.get_field(coord, exif::In::PRIMARY)?;
    let dms = match &field.value {
        exif::Value::Rational(v) if v.len() >= 3 => v,
        _ => return None,
    };
    let mut deg = dms[0].to_f64() + dms[1].to_f64() / 60.0 + dms[2].to_f64() / 3600.0;
    if let Some(rf) = exif.get_field(coord_ref, exif::In::PRIMARY) {
        if let exif::Value::Ascii(a) = &rf.value {
            if let Some(b) = a.first().and_then(|s| s.first()) {
                if *b == b'S' || *b == b'W' {
                    deg = -deg;
                }
            }
        }
    }
    if deg.is_finite() && deg.abs() <= 180.0 {
        Some(deg)
    } else {
        None
    }
}

fn str_field(exif: &exif::Exif, tag: exif::Tag) -> Option<String> {
    let field = exif.get_field(tag, exif::In::PRIMARY)?;
    if let exif::Value::Ascii(ref v) = field.value {
        let s = v
            .first()
            .and_then(|b| std::str::from_utf8(b).ok())?
            .trim()
            .trim_end_matches('\0')
            .trim()
            .to_string();
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    } else {
        None
    }
}

fn uint_field(exif: &exif::Exif, tag: exif::Tag) -> Option<u32> {
    let field = exif.get_field(tag, exif::In::PRIMARY)?;
    match &field.value {
        exif::Value::Short(v) => v.first().map(|x| *x as u32),
        exif::Value::Long(v) => v.first().copied(),
        _ => None,
    }
}

fn combine_camera(make: &str, model: &str) -> String {
    if model.to_lowercase().starts_with(&make.to_lowercase()) {
        model.to_string()
    } else {
        format!("{make} {model}")
    }
}


fn parse_exif_dt(b: &[u8]) -> Option<i64> {
    let s = std::str::from_utf8(b).ok()?.trim();
    let naive = NaiveDateTime::parse_from_str(s, "%Y:%m:%d %H:%M:%S").ok()?;
    Local.from_local_datetime(&naive).single().map(|d| d.timestamp())
}

/// Read the creation time from an MP4/MOV `moov/mvhd` atom.
///
/// Values are seconds since 1904-01-01 UTC. We only read small atom headers and
/// seek across large payloads (like `mdat`), so this stays fast even for large
/// videos where `moov` sits at the end of the file.
pub fn mp4_creation(path: &Path) -> Option<i64> {
    const EPOCH_1904_TO_1970: i64 = 2_082_844_800;
    let mut f = File::open(path).ok()?;
    let flen = f.metadata().ok()?.len();

    let (moov_start, moov_end) = find_atom(&mut f, 0, flen, b"moov")?;
    let (mvhd_start, _) = find_atom(&mut f, moov_start, moov_end, b"mvhd")?;

    f.seek(SeekFrom::Start(mvhd_start)).ok()?;
    let mut version = [0u8; 1];
    f.read_exact(&mut version).ok()?;
    // skip remaining 3 flag bytes
    f.seek(SeekFrom::Current(3)).ok()?;

    let creation = if version[0] == 1 {
        let mut b = [0u8; 8];
        f.read_exact(&mut b).ok()?;
        u64::from_be_bytes(b) as i64
    } else {
        let mut b = [0u8; 4];
        f.read_exact(&mut b).ok()?;
        u32::from_be_bytes(b) as i64
    };
    if creation == 0 {
        return None;
    }
    let unix = creation - EPOCH_1904_TO_1970;
    if unix <= 0 {
        None
    } else {
        Some(unix)
    }
}

/// Scan atoms in [start, end) at one nesting level, returning the (content
/// start, content end) byte range of the first atom whose type matches.
fn find_atom(f: &mut File, start: u64, end: u64, target: &[u8; 4]) -> Option<(u64, u64)> {
    let mut off = start;
    while off + 8 <= end {
        f.seek(SeekFrom::Start(off)).ok()?;
        let mut hdr = [0u8; 8];
        if f.read_exact(&mut hdr).is_err() {
            break;
        }
        let mut size = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]) as u64;
        let typ = &hdr[4..8];
        let mut header_len = 8u64;
        if size == 1 {
            let mut ext = [0u8; 8];
            f.read_exact(&mut ext).ok()?;
            size = u64::from_be_bytes(ext);
            header_len = 16;
        } else if size == 0 {
            size = end - off;
        }
        if size < header_len || off + size > end {
            break;
        }
        if typ == target {
            return Some((off + header_len, off + size));
        }
        off += size;
    }
    None
}

/// Where a video was recorded, from its QuickTime metadata: the
/// `com.apple.quicktime.location.ISO6709` key iPhones write under `moov/meta`,
/// else the older `moov/udta/©xyz` atom. Returns (lat, lon, altitude).
pub fn mp4_location(path: &Path) -> Option<(f64, f64, Option<f64>)> {
    let mut f = File::open(path).ok()?;
    let flen = f.metadata().ok()?.len();
    let (moov_start, moov_end) = find_atom(&mut f, 0, flen, b"moov")?;

    if let Some((ms, me)) = find_atom(&mut f, moov_start, moov_end, b"meta") {
        // Metadata is small; anything bigger is not what we're after.
        if me - ms <= 1 << 20 {
            let mut buf = vec![0u8; (me - ms) as usize];
            f.seek(SeekFrom::Start(ms)).ok()?;
            f.read_exact(&mut buf).ok()?;
            if let Some(v) = mdta_value(&buf, "com.apple.quicktime.location.ISO6709") {
                if let Some(loc) = parse_iso6709(&v) {
                    return Some(loc);
                }
            }
        }
    }

    let (us, ue) = find_atom(&mut f, moov_start, moov_end, b"udta")?;
    let (xs, xe) = find_atom(&mut f, us, ue, b"\xa9xyz")?;
    if xe - xs > 256 {
        return None;
    }
    let mut buf = vec![0u8; (xe - xs) as usize];
    f.seek(SeekFrom::Start(xs)).ok()?;
    f.read_exact(&mut buf).ok()?;
    // A 2-byte length and a 2-byte language code come before the string.
    let text = String::from_utf8_lossy(buf.get(4..)?).to_string();
    parse_iso6709(&text)
}

/// Child atoms of an in-memory atom body: (type, body).
fn atoms(buf: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut out = Vec::new();
    let mut off = 0usize;
    while off + 8 <= buf.len() {
        let size = u32::from_be_bytes(buf[off..off + 4].try_into().unwrap()) as usize;
        if size < 8 || off + size > buf.len() {
            break;
        }
        let typ: [u8; 4] = buf[off + 4..off + 8].try_into().unwrap();
        out.push((typ, &buf[off + 8..off + size]));
        off += size;
    }
    out
}

/// Look up one `mdta` key's string value in a QuickTime `meta` atom body.
fn mdta_value(meta: &[u8], key: &str) -> Option<String> {
    // QuickTime writes `meta` as a plain atom; MP4 writes it as a full box with
    // 4 bytes of version and flags first. Try both.
    for skip in [0usize, 4] {
        let kids = atoms(meta.get(skip..)?);
        let keys = kids.iter().find(|(t, _)| t == b"keys").map(|(_, b)| *b);
        let ilst = kids.iter().find(|(t, _)| t == b"ilst").map(|(_, b)| *b);
        let (Some(keys), Some(ilst)) = (keys, ilst) else { continue };
        // keys: version/flags (4), count (4), then [size (4), namespace (4), name].
        let mut index = None;
        let mut off = 8usize;
        let mut n = 1u32;
        while off + 8 <= keys.len() {
            let size = u32::from_be_bytes(keys[off..off + 4].try_into().ok()?) as usize;
            if size < 8 || off + size > keys.len() {
                break;
            }
            if &keys[off + 8..off + size] == key.as_bytes() {
                index = Some(n);
                break;
            }
            off += size;
            n += 1;
        }
        let index = index?;
        for (typ, body) in atoms(ilst) {
            if u32::from_be_bytes(typ) != index {
                continue;
            }
            for (dt, data) in atoms(body) {
                // data: type indicator (4), locale (4), value.
                if &dt == b"data" && data.len() > 8 {
                    return Some(String::from_utf8_lossy(&data[8..]).to_string());
                }
            }
        }
    }
    None
}

/// Parse an ISO 6709 point like `+01.2834+103.8607+012.345/` (latitude,
/// longitude, optional altitude in metres).
pub fn parse_iso6709(s: &str) -> Option<(f64, f64, Option<f64>)> {
    let s = s.trim().trim_end_matches('\0').trim_end_matches('/');
    let mut parts = Vec::new();
    let mut start = None;
    for (i, c) in s.char_indices() {
        if c == '+' || c == '-' {
            if let Some(st) = start {
                parts.push(&s[st..i]);
            }
            start = Some(i);
        }
    }
    if let Some(st) = start {
        let tail = &s[st..];
        // Drop a trailing CRS suffix such as "CRSWGS_84".
        let tail = tail.split("CRS").next().unwrap_or(tail);
        parts.push(tail);
    }
    let lat: f64 = parts.first()?.parse().ok()?;
    let lon: f64 = parts.get(1)?.parse().ok()?;
    if !(lat.abs() <= 90.0 && lon.abs() <= 180.0) || (lat == 0.0 && lon == 0.0) {
        return None;
    }
    let alt = parts.get(2).and_then(|a| a.parse::<f64>().ok()).filter(|a| a.is_finite());
    Some((lat, lon, alt))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_iso6709_points() {
        assert_eq!(
            parse_iso6709("+01.2834+103.8607+012.345/"),
            Some((1.2834, 103.8607, Some(12.345)))
        );
        assert_eq!(parse_iso6709("-33.8688+151.2093/"), Some((-33.8688, 151.2093, None)));
        assert_eq!(parse_iso6709("+00.0000+000.0000/"), None);
        assert_eq!(parse_iso6709("garbage"), None);
    }

    #[test]
    fn parses_exif_offsets() {
        assert_eq!(parse_offset("+05:30"), Some(330));
        assert_eq!(parse_offset("-08:00"), Some(-480));
        assert_eq!(parse_offset("05:30"), None);
    }

    #[test]
    fn guesses_offset_from_longitude() {
        assert_eq!(offset_from_lon(77.2), 300); // Delhi: real +5:30, guess within the hour
        assert_eq!(offset_from_lon(-122.4), -480); // San Francisco
        assert_eq!(offset_from_lon(0.0), 0);
    }

    /// A minimal `moov/meta` with one mdta key, the way an iPhone writes it.
    #[test]
    fn reads_iphone_video_location() {
        fn atom(t: &[u8; 4], body: &[u8]) -> Vec<u8> {
            let mut v = ((body.len() + 8) as u32).to_be_bytes().to_vec();
            v.extend_from_slice(t);
            v.extend_from_slice(body);
            v
        }
        let key = b"com.apple.quicktime.location.ISO6709";
        let mut keys = vec![0, 0, 0, 0, 0, 0, 0, 1];
        keys.extend(((key.len() + 8) as u32).to_be_bytes());
        keys.extend_from_slice(b"mdta");
        keys.extend_from_slice(key);
        let mut data = vec![0, 0, 0, 1, 0, 0, 0, 0];
        data.extend_from_slice(b"+28.6139+077.2090+216.000/");
        let item = atom(&1u32.to_be_bytes(), &atom(b"data", &data));
        let mut meta = atom(b"hdlr", &[0; 24]);
        meta.extend(atom(b"keys", &keys));
        meta.extend(atom(b"ilst", &item));
        let file = [atom(b"ftyp", b"qt  "), atom(b"moov", &atom(b"meta", &meta))].concat();

        let dir = std::env::temp_dir().join(format!("trove_mov_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("a.mov");
        std::fs::write(&p, file).unwrap();
        assert_eq!(mp4_location(&p), Some((28.6139, 77.2090, Some(216.0))));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
