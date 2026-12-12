use reverse_geocoder::ReverseGeocoder;
use std::sync::OnceLock;

static GEO: OnceLock<ReverseGeocoder> = OnceLock::new();

/// A coordinate's nearest named place, offline.
pub struct Place {
    pub city: Option<String>,
    /// The first-level division the nearest town sits in: a state, province or
    /// region ("Maharashtra", "California"). Taken from that town, so a photo a
    /// few km over a border can land on the wrong side.
    pub region: Option<String>,
    pub country: Option<String>,
}

/// Nearest named place for a coordinate, using a bundled offline dataset.
pub fn locate(lat: f64, lon: f64) -> Place {
    let geo = GEO.get_or_init(ReverseGeocoder::new);
    let result = geo.search((lat, lon));
    let region = Some(result.record.admin1.trim().to_string()).filter(|s| !s.is_empty());
    let city = if result.record.name.is_empty() {
        None
    } else {
        Some(result.record.name.clone())
    };
    let country = isocountry::CountryCode::for_alpha2(&result.record.cc)
        .ok()
        .map(|c| c.name().to_string())
        .or_else(|| {
            if result.record.cc.is_empty() {
                None
            } else {
                Some(result.record.cc.clone())
            }
        });
    Place { city, region, country }
}

/// The ISO 3166-1 alpha-2 code for a stored country name (e.g. "France" → "FR"),
/// so the UI can render the country's flag emoji. Names come from
/// `isocountry`, so the reverse match is exact; rows that fell back to a raw
/// 2-letter code are handled too.
pub fn alpha2_for_name(name: &str) -> Option<String> {
    if name.len() == 2 && name.chars().all(|c| c.is_ascii_alphabetic()) {
        return Some(name.to_ascii_uppercase());
    }
    isocountry::CountryCode::iter()
        .find(|c| c.name() == name)
        .map(|c| c.alpha2().to_string())
}

#[cfg(test)]
mod tests {
    #[test]
    fn geocodes_known_places() {
        let p = super::locate(48.8566, 2.3522); // Paris
        assert_eq!(p.country.as_deref(), Some("France"), "city={:?}", p.city);
        assert!(p.city.is_some());

        let p = super::locate(35.6895, 139.6917); // Tokyo
        assert_eq!(p.country.as_deref(), Some("Japan"));

        let p = super::locate(19.0760, 72.8777); // Mumbai
        assert_eq!(p.region.as_deref(), Some("Maharashtra"));
    }

    #[test]
    fn maps_country_name_to_alpha2() {
        assert_eq!(super::alpha2_for_name("France").as_deref(), Some("FR"));
        assert_eq!(super::alpha2_for_name("India").as_deref(), Some("IN"));
        assert_eq!(super::alpha2_for_name("Japan").as_deref(), Some("JP"));
        assert_eq!(super::alpha2_for_name("Nowhereland"), None);
    }
}
