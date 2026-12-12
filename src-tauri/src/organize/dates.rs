//! The day a file was captured: from its metadata, else its name.
//!
//! Dates here are wall-clock dates where the photo was taken. A photo taken at
//! 11:40 PM in Tokyo stays on that day, wherever the library is opened later.

use crate::metadata;
use chrono::{Duration, FixedOffset, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};
use serde::Serialize;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DateSource {
    Metadata,
    FileName,
    Modified,
}

/// A date a camera could have written. Clocks that were never set say
/// 1 January 1970, 1980 or 2000 at midnight; those are no date at all.
pub fn believable(dt: NaiveDateTime) -> bool {
    use chrono::Timelike;
    let d = dt.date();
    let midnight = dt.hour() == 0 && dt.minute() == 0 && dt.second() == 0;
    let reset = midnight
        && [(1970, 1, 1), (1980, 1, 1), (2000, 1, 1)]
            .iter()
            .any(|&(y, m, dd)| NaiveDate::from_ymd_opt(y, m, dd) == Some(d));
    !reset && believable_day(d)
}

pub fn believable_day(d: NaiveDate) -> bool {
    let tomorrow = Local::now().date_naive() + Duration::days(1);
    d >= NaiveDate::from_ymd_opt(1990, 1, 1).unwrap() && d <= tomorrow
}

/// The capture day from a photo's EXIF or a video's `mvhd`.
pub fn from_metadata(path: &Path, kind: &str, ext: &str) -> Option<NaiveDate> {
    match kind {
        "image" => {
            let dt = exif_taken(path)?;
            believable(dt).then(|| dt.date())
        }
        "video" if matches!(ext, "mp4" | "mov" | "m4v" | "3gp" | "3g2" | "insv") => {
            let utc = Utc.timestamp_opt(metadata::mp4_creation(path)?, 0).single()?;
            // Videos store UTC. Use the zone where it was filmed when the
            // video says where; else this Mac's.
            let dt = match metadata::mp4_location(path) {
                Some((_, lon, _)) => {
                    let off = FixedOffset::east_opt(metadata::offset_from_lon(lon) * 60)?;
                    utc.with_timezone(&off).naive_local()
                }
                None => utc.with_timezone(&Local).naive_local(),
            };
            believable(dt).then(|| dt.date())
        }
        _ => None,
    }
}

/// The wall-clock time a photo was taken, read straight from EXIF. Not via a
/// timestamp: in this Mac's zone 2:30 AM on the night the clocks change is
/// ambiguous or doesn't exist, and the photo would lose its date.
pub fn exif_taken(path: &Path) -> Option<NaiveDateTime> {
    let f = std::fs::File::open(path).ok()?;
    let exif = exif::Reader::new().read_from_container(&mut std::io::BufReader::new(f)).ok()?;
    [exif::Tag::DateTimeOriginal, exif::Tag::DateTimeDigitized, exif::Tag::DateTime]
        .iter()
        .find_map(|t| match &exif.get_field(*t, exif::In::PRIMARY)?.value {
            exif::Value::Ascii(v) => parse_exif_time(v.first()?),
            _ => None,
        })
}

pub fn parse_exif_time(b: &[u8]) -> Option<NaiveDateTime> {
    let s = std::str::from_utf8(b).ok()?.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    NaiveDateTime::parse_from_str(s, "%Y:%m:%d %H:%M:%S").ok()
}

/// A date written in a file name: `IMG_20161016_…`, `PXL_20230105_…`,
/// `IMG-20161016-WA0001`, `Screenshot 2016-10-16 at …`, `2016.10.16 Beach`.
pub fn from_name(name: &str) -> Option<NaiveDate> {
    let b = name.as_bytes();
    let digit = |i: usize| b.get(i).is_some_and(|c| c.is_ascii_digit());
    let num = |i: usize, n: usize| -> Option<u32> {
        (0..n).all(|k| digit(i + k)).then(|| name[i..i + n].parse().ok()).flatten()
    };
    for i in 0..b.len() {
        if !digit(i) || (i > 0 && digit(i - 1)) {
            continue;
        }
        let Some(y) = num(i, 4) else { continue };
        let sep = b.get(i + 4).copied();
        let (m, d, end) = match sep {
            Some(s @ (b'-' | b'_' | b'.')) => {
                if b.get(i + 7) != Some(&s) {
                    continue;
                }
                match (num(i + 5, 2), num(i + 8, 2)) {
                    (Some(m), Some(d)) => (m, d, i + 10),
                    _ => continue,
                }
            }
            _ => {
                // No separator: a run of exactly YYYYMMDD, or followed by a
                // time (hhmm, hhmmss, hhmmssSSS).
                let run = (i..b.len()).take_while(|&k| digit(k)).count();
                if ![8, 12, 14, 17].contains(&run) {
                    continue;
                }
                match (num(i + 4, 2), num(i + 6, 2)) {
                    (Some(m), Some(d)) => (m, d, i + run),
                    _ => continue,
                }
            }
        };
        if digit(end) {
            continue;
        }
        if let Some(date) = NaiveDate::from_ymd_opt(y as i32, m, d) {
            if believable_day(date) {
                return Some(date);
            }
        }
    }
    None
}

/// The capture day, in order: metadata, file name, and (only when asked) the
/// modified time. None means undated.
pub fn capture_day(
    path: &Path,
    name: &str,
    kind: &str,
    ext: &str,
    mtime: Option<i64>,
    use_mtime: bool,
) -> Option<(NaiveDate, DateSource)> {
    if let Some(d) = from_metadata(path, kind, ext) {
        return Some((d, DateSource::Metadata));
    }
    if let Some(d) = from_name(name) {
        return Some((d, DateSource::FileName));
    }
    if use_mtime {
        let dt = Local.timestamp_opt(mtime?, 0).single()?.naive_local();
        if believable(dt) {
            return Some((dt.date(), DateSource::Modified));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, dd: u32) -> Option<NaiveDate> {
        NaiveDate::from_ymd_opt(y, m, dd)
    }

    #[test]
    fn reads_dates_in_common_file_names() {
        assert_eq!(from_name("IMG_20161016_120301.jpg"), d(2016, 10, 16));
        assert_eq!(from_name("PXL_20230105_123456789.jpg"), d(2023, 1, 5));
        assert_eq!(from_name("IMG-20190704-WA0012.jpg"), d(2019, 7, 4));
        assert_eq!(from_name("Screenshot 2016-10-16 at 9.41.03 PM.png"), d(2016, 10, 16));
        assert_eq!(from_name("WhatsApp Image 2020-02-29 at 18.01.22.jpeg"), d(2020, 2, 29));
        assert_eq!(from_name("2014.08.03 Beach.mov"), d(2014, 8, 3));
        assert_eq!(from_name("20150612_101500.mp4"), d(2015, 6, 12));
    }

    #[test]
    fn ignores_numbers_that_are_not_dates() {
        assert_eq!(from_name("IMG_1234.JPG"), None);
        assert_eq!(from_name("DSC01234567.JPG"), None);
        assert_eq!(from_name("scan 2021-13-40.png"), None);
        assert_eq!(from_name("receipt 1985-01-01.pdf"), None);
        assert_eq!(from_name("2016-10-16x2016"), d(2016, 10, 16));
        assert_eq!(from_name("ID 201610161.png"), None);
        assert_eq!(from_name("2016-10_16.jpg"), None);
    }

    #[test]
    fn exif_times_are_read_as_written() {
        let at = |s: &str| parse_exif_time(s.as_bytes());
        // The night clocks go back in Europe: a time that happens twice there.
        assert_eq!(at("2021:10:31 02:30:00").unwrap().date(), d(2021, 10, 31).unwrap());
        assert_eq!(at("2016:10:16 23:40:00\0").unwrap().date(), d(2016, 10, 16).unwrap());
        assert_eq!(at("    :  :     :  :  "), None);
        assert_eq!(at("0000:00:00 00:00:00"), None);
    }

    #[test]
    fn unset_camera_clocks_are_not_dates() {
        let at = |s: &str| NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S").unwrap();
        assert!(!believable(at("2000-01-01 00:00:00")));
        assert!(!believable(at("1970-01-01 00:00:00")));
        assert!(believable(at("2000-01-01 00:00:07")));
        assert!(!believable(at("1989-12-31 10:00:00")));
        assert!(believable(at("2016-10-16 23:40:00")));
    }
}
