//! Travel stats: totals, records and the globe's data, for all time or one
//! year, worked out from the same located points and trips as `trips.rs`.
//!
//! Everything here is plain arithmetic on what's already indexed; nothing
//! leaves the Mac.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use chrono::Datelike;
use serde::Serialize;

use crate::trips::{haversine_km, Home, Point, Trip, HOME_RADIUS_KM};

/// Every first-level division the offline geocoder knows, per country code.
static REGIONS: &str = include_str!("../data/regions.tsv");

fn known_regions() -> &'static HashMap<String, Vec<&'static str>> {
    static MAP: OnceLock<HashMap<String, Vec<&'static str>>> = OnceLock::new();
    MAP.get_or_init(|| {
        REGIONS
            .lines()
            .filter(|l| !l.starts_with('#'))
            .filter_map(|l| {
                let (cc, names) = l.split_once('\t')?;
                Some((cc.to_string(), names.split('|').collect()))
            })
            .collect()
    })
}

/// A photo that holds a record.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Spot {
    pub id: i64,
    /// Metres for the highest photo, km for the farthest.
    pub value: f64,
    pub place: Option<String>,
    pub country: Option<String>,
    pub date: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LongestDay {
    pub date: String,
    pub km: f64,
    pub trip_id: String,
    pub trip_name: String,
    pub places: Vec<String>,
    pub cover_id: Option<i64>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TopPlace {
    pub city: String,
    pub country: Option<String>,
    pub count: usize,
    pub cover_id: i64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Golden {
    /// Photos taken with the sun between 4° below and 6° above the horizon.
    pub count: usize,
    /// Daytime-ish photos it's measured against: all located images.
    pub of: usize,
    pub cover_id: Option<i64>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RegionVisit {
    pub name: String,
    pub photos: usize,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CountryVisit {
    pub country: String,
    /// ISO alpha-2, when the name is a known country.
    pub code: Option<String>,
    pub photos: usize,
    /// Visited regions, most photographed first.
    pub regions: Vec<RegionVisit>,
    /// Every region the geocoder knows for this country, for "6 of 36".
    pub known: Vec<String>,
}

/// A spot that glows on the globe: photos in one ~20 km cell.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Glow {
    pub lat: f64,
    pub lon: f64,
    pub n: usize,
    /// When the cell was first photographed, for the replay.
    pub ts: i64,
}

/// A trip's path for the globe, from home and back.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GlobeRoute {
    pub id: String,
    pub name: String,
    pub start_ts: i64,
    /// `[lat, lon, ts]`.
    pub points: Vec<[f64; 3]>,
    /// Whether the hop arriving at each point was a flight (the first is home).
    pub flights: Vec<bool>,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Totals {
    pub located: usize,
    pub trips: usize,
    pub nights: i64,
    pub km_ground: f64,
    pub km_air: f64,
    pub flights: usize,
    pub countries: usize,
    pub regions: usize,
    pub cities: usize,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    /// Years with located photos, newest first.
    pub years: Vec<i32>,
    pub totals: Totals,
    pub highest: Option<Spot>,
    pub farthest: Option<Spot>,
    pub longest_day: Option<LongestDay>,
    pub top_place: Option<TopPlace>,
    pub golden: Option<Golden>,
    pub visited: Vec<CountryVisit>,
    pub glows: Vec<Glow>,
    pub routes: Vec<GlobeRoute>,
}

/// The sun's elevation in degrees at a UTC instant and place (NOAA's low-
/// precision formulas; good to a fraction of a degree, plenty for golden hour).
pub fn sun_elevation_deg(ts: i64, lat: f64, lon: f64) -> f64 {
    let n = ts as f64 / 86400.0 + 2440587.5 - 2451545.0;
    let l = (280.460 + 0.985_647_4 * n).rem_euclid(360.0);
    let g = (357.528 + 0.985_600_3 * n).rem_euclid(360.0).to_radians();
    let lambda = (l + 1.915 * g.sin() + 0.020 * (2.0 * g).sin()).to_radians();
    let eps = (23.439 - 0.000_000_4 * n).to_radians();
    let ra = (eps.cos() * lambda.sin()).atan2(lambda.cos());
    let dec = (eps.sin() * lambda.sin()).asin();
    let gmst_h = (18.697_374_558 + 24.065_709_824_419_08 * n).rem_euclid(24.0);
    let ha = (gmst_h * 15.0 + lon).to_radians() - ra;
    let la = lat.to_radians();
    (la.sin() * dec.sin() + la.cos() * dec.cos() * ha.cos()).asin().to_degrees()
}

fn golden_hour(p: &Point) -> bool {
    let e = sun_elevation_deg(p.ts, p.lat, p.lon);
    (-4.0..=6.0).contains(&e)
}

fn spot(p: &Point, value: f64) -> Spot {
    Spot {
        id: p.id,
        value,
        place: p.city.clone(),
        country: p.country.clone(),
        date: p.local_date().format("%Y-%m-%d").to_string(),
    }
}

/// Stats for `year`, or all time when `None`. `points` are time-ordered and
/// `trips` come from `trips::find_trips` over the same points.
pub fn stats(points: &[Point], trips: &[Trip], home: Option<&Home>, year: Option<i32>) -> Stats {
    let mut years: Vec<i32> = points
        .iter()
        .map(|p| p.local_date().year())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    years.sort_unstable_by(|a, b| b.cmp(a));

    let pts: Vec<&Point> = points
        .iter()
        .filter(|p| year.is_none_or(|y| p.local_date().year() == y))
        .collect();
    let trips: Vec<&Trip> = trips
        .iter()
        .filter(|t| year.is_none_or(|y| t.start_date.get(..4).and_then(|s| s.parse().ok()) == Some(y)))
        .collect();
    let ground: Vec<&Point> = pts.iter().copied().filter(|p| !p.in_air()).collect();

    // Totals.
    let countries: HashSet<&str> = ground.iter().filter_map(|p| p.country.as_deref()).collect();
    let regions: HashSet<(&str, &str)> = ground
        .iter()
        .filter_map(|p| Some((p.country.as_deref()?, p.region.as_deref()?)))
        .collect();
    let cities: HashSet<(Option<&str>, &str)> =
        ground.iter().filter_map(|p| Some((p.country.as_deref(), p.city.as_deref()?))).collect();
    let totals = Totals {
        located: pts.len(),
        trips: trips.len(),
        nights: trips.iter().map(|t| t.nights).sum(),
        km_ground: trips.iter().map(|t| t.km_ground).sum(),
        km_air: trips.iter().map(|t| t.km_air).sum(),
        flights: trips.iter().map(|t| t.flights).sum(),
        countries: countries.len(),
        regions: regions.len(),
        cities: cities.len(),
    };

    // Records.
    let highest = ground
        .iter()
        .filter_map(|p| Some((*p, p.alt?)))
        .filter(|(_, a)| *a > 0.0)
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(p, a)| spot(p, a));
    let farthest = home.and_then(|h| {
        ground
            .iter()
            .map(|p| (*p, haversine_km((h.lat, h.lon), (p.lat, p.lon))))
            .filter(|(_, km)| *km > HOME_RADIUS_KM)
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(p, km)| spot(p, km))
    });
    let longest_day = trips
        .iter()
        .flat_map(|t| t.days.iter().map(move |d| (*t, d)))
        .filter(|(_, d)| d.km >= 1.0)
        .max_by(|a, b| a.1.km.total_cmp(&b.1.km))
        .map(|(t, d)| LongestDay {
            date: d.date.clone(),
            km: d.km,
            trip_id: t.id.clone(),
            trip_name: t.name.clone(),
            places: d.places.clone(),
            cover_id: d.cover_id,
        });

    // Most photographed place away from home (home would win every time).
    let away = |p: &Point| home.is_none_or(|h| haversine_km((h.lat, h.lon), (p.lat, p.lon)) > HOME_RADIUS_KM);
    let mut by_city: HashMap<(&str, Option<&str>), Vec<&Point>> = HashMap::new();
    for p in ground.iter().copied().filter(|p| away(p)) {
        if let Some(c) = p.city.as_deref() {
            by_city.entry((c, p.country.as_deref())).or_default().push(p);
        }
    }
    let top_place = by_city
        .into_iter()
        .max_by(|a, b| a.1.len().cmp(&b.1.len()).then_with(|| b.0 .0.cmp(a.0 .0)))
        .filter(|(_, ps)| ps.len() >= 2)
        .map(|((city, country), ps)| TopPlace {
            city: city.to_string(),
            country: country.map(str::to_string),
            count: ps.len(),
            cover_id: ps.iter().find(|p| p.favorite && p.image).unwrap_or(&ps[ps.len() / 2]).id,
        });

    let images: Vec<&Point> = ground.iter().copied().filter(|p| p.image).collect();
    let golden_pts: Vec<&Point> = images.iter().copied().filter(|p| golden_hour(p)).collect();
    let golden = (!images.is_empty()).then(|| Golden {
        count: golden_pts.len(),
        of: images.len(),
        cover_id: golden_pts
            .iter()
            .find(|p| p.favorite)
            .or_else(|| golden_pts.get(golden_pts.len() / 2))
            .map(|p| p.id),
    });

    // Where you've been, country by country.
    let mut by_country: HashMap<&str, (usize, HashMap<&str, usize>)> = HashMap::new();
    for p in &ground {
        let Some(c) = p.country.as_deref() else { continue };
        let e = by_country.entry(c).or_default();
        e.0 += 1;
        if let Some(r) = p.region.as_deref() {
            *e.1.entry(r).or_default() += 1;
        }
    }
    let mut visited: Vec<CountryVisit> = by_country
        .into_iter()
        .map(|(country, (photos, regs))| {
            let code = crate::places::alpha2_for_name(country);
            let known = code
                .as_deref()
                .and_then(|cc| known_regions().get(cc))
                .map(|v| v.iter().map(|s| s.to_string()).collect())
                .unwrap_or_default();
            let mut regions: Vec<RegionVisit> =
                regs.into_iter().map(|(name, photos)| RegionVisit { name: name.to_string(), photos }).collect();
            regions.sort_by(|a, b| b.photos.cmp(&a.photos).then_with(|| a.name.cmp(&b.name)));
            CountryVisit { country: country.to_string(), code, photos, regions, known }
        })
        .collect();
    visited.sort_by(|a, b| b.photos.cmp(&a.photos).then_with(|| a.country.cmp(&b.country)));

    // The globe: one glow per ~20 km cell, and each trip's path from home.
    let mut cells: HashMap<(i32, i32), (f64, f64, usize, i64)> = HashMap::new();
    for p in &ground {
        let key = ((p.lat * 5.0).round() as i32, (p.lon * 5.0).round() as i32);
        let c = cells.entry(key).or_insert((0.0, 0.0, 0, p.ts));
        c.0 += p.lat;
        c.1 += p.lon;
        c.2 += 1;
        c.3 = c.3.min(p.ts);
    }
    let mut glows: Vec<Glow> = cells
        .into_values()
        .map(|(la, lo, n, ts)| Glow { lat: la / n as f64, lon: lo / n as f64, n, ts })
        .collect();
    glows.sort_by_key(|g| g.ts);

    let routes = trips
        .iter()
        .map(|t| {
            let mut points = Vec::with_capacity(t.route.len() + 2);
            let mut flights = Vec::with_capacity(t.route.len() + 2);
            if let Some(h) = home {
                points.push([h.lat, h.lon, t.start_ts as f64]);
                flights.push(false);
            }
            for r in &t.route {
                points.push([r.lat, r.lon, r.ts as f64]);
                flights.push(r.flight);
            }
            if let (Some(h), Some(last)) = (home, t.route.last()) {
                points.push([h.lat, h.lon, t.end_ts as f64]);
                flights.push(haversine_km((last.lat, last.lon), (h.lat, h.lon)) > 700.0);
            }
            GlobeRoute { id: t.id.clone(), name: t.name.clone(), start_ts: t.start_ts, points, flights }
        })
        .collect();

    Stats { years, totals, highest, farthest, longest_day, top_place, golden, visited, glows, routes }
}

/// Which of a trip's photos to show in Play My Year: at most `n`, favourites
/// first, the rest spread evenly through the trip so one busy hour doesn't
/// take every slot. `items` is `(is_favourite)` in time order; the answer is
/// indices into it, in time order.
pub fn pick_spread(favourite: &[bool], n: usize) -> Vec<usize> {
    if favourite.len() <= n {
        return (0..favourite.len()).collect();
    }
    let spread = |pool: &[usize], k: usize| -> Vec<usize> {
        if pool.len() <= k {
            return pool.to_vec();
        }
        // The middle of each of k equal slices.
        (0..k).map(|i| pool[(2 * i + 1) * pool.len() / (2 * k)]).collect()
    };
    let favs: Vec<usize> = (0..favourite.len()).filter(|&i| favourite[i]).collect();
    let rest: Vec<usize> = (0..favourite.len()).filter(|&i| !favourite[i]).collect();
    let mut out = spread(&favs, n);
    out.extend(spread(&rest, n - out.len()));
    out.sort_unstable();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sun_is_high_at_noon_and_low_at_sunset() {
        // Delhi, 21 June 2026: noon local is about 06:40 UTC.
        let noon = 1_782_024_000; // 2026-06-21 06:40 UTC
        assert!(sun_elevation_deg(noon, 28.61, 77.21) > 80.0);
        // Sunset in Delhi that day is about 19:22 local (13:52 UTC).
        let sunset = 1_782_049_920; // 2026-06-21 13:52 UTC
        assert!(sun_elevation_deg(sunset, 28.61, 77.21).abs() < 2.0);
        // Midnight is well below the horizon.
        assert!(sun_elevation_deg(noon + 12 * 3600, 28.61, 77.21) < -30.0);
    }

    #[test]
    fn knows_indias_states() {
        let r = known_regions().get("IN").unwrap();
        assert!(r.contains(&"Maharashtra") && r.contains(&"Kerala"));
        assert!(r.len() >= 30);
    }

    #[test]
    fn picks_favourites_then_spreads_the_rest() {
        // Short trips keep everything.
        assert_eq!(pick_spread(&[false, true, false], 8), vec![0, 1, 2]);
        // 20 photos, two favourites: both stay, the other six are spread out.
        let mut fav = vec![false; 20];
        fav[3] = true;
        fav[17] = true;
        let got = pick_spread(&fav, 8);
        assert_eq!(got.len(), 8);
        assert!(got.contains(&3) && got.contains(&17));
        assert!(got.windows(2).all(|w| w[0] < w[1]));
        assert!(got[0] <= 2 && *got.last().unwrap() >= 15, "spread across the trip: {got:?}");
        // More favourites than slots: spread among the favourites only.
        let got = pick_spread(&[true; 30], 4);
        assert_eq!(got, vec![3, 11, 18, 26]);
    }
}
