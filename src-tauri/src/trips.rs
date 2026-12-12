//! Trips: runs of photos taken away from home, found from GPS and time alone.
//!
//! Pure arithmetic, no AI and nothing stored: the whole library's located
//! photos are read in time order and split, which takes milliseconds even for
//! tens of thousands of photos. The rules follow photo-atlas
//! (github.com/ashmitmittal/photo-atlas-skill, MIT):
//!
//! - **Home** is the user's choice when set, else the ~11 km cell with photos
//!   on the most distinct days. Anything within 40 km of it counts as home.
//! - **A trip** is a run of photos more than 40 km from home. It ends after 6
//!   hours back home or a 48-hour gap between away photos, and is dropped if
//!   it has fewer than 5 photos or lasts under 2 hours.
//! - **A flight** is a hop of more than 150 km faster than 220 km/h, or of
//!   more than 700 km with no photos in between.
//! - **Distance** is the sum of hops between photos in time order, starting
//!   and ending at home. Ground hops over 15 km get 15% added for road curves.
//!   It depends on how often photos were taken, so it is an estimate.
//! - Photos taken above 6,200 m are from a plane: they count toward the trip
//!   but are left out of its route and its highest point.

use chrono::{DateTime, NaiveDate};
use serde::Serialize;
use std::collections::{HashMap, HashSet};

pub const HOME_RADIUS_KM: f64 = 40.0;
const BACK_HOME_SECS: i64 = 6 * 3600;
const AWAY_GAP_SECS: i64 = 48 * 3600;
const MIN_PHOTOS: usize = 5;
const MIN_SECS: i64 = 2 * 3600;
const AIR_ALT_M: f64 = 6200.0;

/// One located photo or video.
#[derive(Clone, Debug)]
pub struct Point {
    pub id: i64,
    pub path: String,
    /// Real UTC instant.
    pub ts: i64,
    /// Offset of the place it was taken, minutes (for its local date).
    pub tz_min: i32,
    pub lat: f64,
    pub lon: f64,
    pub alt: Option<f64>,
    pub city: Option<String>,
    pub region: Option<String>,
    pub country: Option<String>,
    pub favorite: bool,
    pub image: bool,
}

impl Point {
    pub fn in_air(&self) -> bool {
        self.alt.is_some_and(|a| a > AIR_ALT_M)
    }
    pub fn local_date(&self) -> NaiveDate {
        DateTime::from_timestamp(self.ts + self.tz_min as i64 * 60, 0)
            .map(|d| d.date_naive())
            .unwrap_or_default()
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Home {
    pub lat: f64,
    pub lon: f64,
    pub name: Option<String>,
    pub country: Option<String>,
    /// True when the user chose it; false when it was guessed.
    pub chosen: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoutePoint {
    pub lat: f64,
    pub lon: f64,
    pub ts: i64,
    /// 0-based index into the trip's days.
    pub day: usize,
    /// The hop that arrives here was a flight.
    pub flight: bool,
    /// Nearest town, for labelling the offline map.
    pub place: Option<String>,
    /// Metres above sea level, for the altitude profile.
    pub alt: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TripDay {
    /// Local date where the photos were taken, `YYYY-MM-DD`.
    pub date: String,
    pub count: usize,
    pub km: f64,
    /// Towns visited that day, in the order first photographed.
    pub places: Vec<String>,
    pub cover_id: Option<i64>,
    pub cover_path: Option<String>,
    pub cover_kind: Option<&'static str>,
    pub highest_m: Option<f64>,
    pub start_ts: i64,
    pub end_ts: i64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Trip {
    pub id: String,
    pub name: String,
    pub start_ts: i64,
    pub end_ts: i64,
    /// Offset at the start, for showing dates where the trip happened.
    pub tz_min: i32,
    pub start_date: String,
    pub end_date: String,
    pub nights: i64,
    pub count: usize,
    pub cover_id: i64,
    pub cover_path: String,
    pub cover_kind: &'static str,
    pub km_ground: f64,
    pub km_air: f64,
    pub flights: usize,
    pub countries: Vec<String>,
    pub regions: Vec<String>,
    pub cities: Vec<String>,
    pub highest_m: Option<f64>,
    pub highest_id: Option<i64>,
    /// Ids of the located photos in the trip, in time order.
    #[serde(skip)]
    pub ids: Vec<i64>,
    #[serde(skip)]
    pub days: Vec<TripDay>,
    #[serde(skip)]
    pub route: Vec<RoutePoint>,
}

pub fn haversine_km(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (la1, lo1, la2, lo2) = (
        a.0.to_radians(),
        a.1.to_radians(),
        b.0.to_radians(),
        b.1.to_radians(),
    );
    let h = ((la2 - la1) / 2.0).sin().powi(2)
        + la1.cos() * la2.cos() * ((lo2 - lo1) / 2.0).sin().powi(2);
    2.0 * 6371.0 * h.sqrt().asin()
}

/// Is a hop a flight? `secs` is None when the time between is unknown.
fn is_flight(km: f64, secs: Option<i64>) -> bool {
    if km > 700.0 {
        return true;
    }
    match secs {
        Some(s) if km > 150.0 => km / (s.max(1) as f64 / 3600.0) > 220.0,
        _ => false,
    }
}

/// Distance a hop adds: flights as the crow flies, road hops with 15% for curves.
fn hop_km(km: f64, flight: bool) -> f64 {
    if !flight && km > 15.0 {
        km * 1.15
    } else {
        km
    }
}

/// The ~11 km cell with photos on the most distinct local days.
pub fn guess_home(points: &[Point]) -> Option<Home> {
    let mut days: HashMap<(i64, i64), HashSet<NaiveDate>> = HashMap::new();
    for p in points.iter().filter(|p| !p.in_air()) {
        let cell = ((p.lat * 10.0).round() as i64, (p.lon * 10.0).round() as i64);
        days.entry(cell).or_default().insert(p.local_date());
    }
    // Ties go to the cell with more photos in general, then a stable order.
    let best = days
        .iter()
        .max_by_key(|(cell, d)| (d.len(), std::cmp::Reverse(**cell)))?
        .0;
    let inside: Vec<&Point> = points
        .iter()
        .filter(|p| ((p.lat * 10.0).round() as i64, (p.lon * 10.0).round() as i64) == *best)
        .collect();
    let n = inside.len() as f64;
    let lat = inside.iter().map(|p| p.lat).sum::<f64>() / n;
    let lon = inside.iter().map(|p| p.lon).sum::<f64>() / n;
    let mut names: HashMap<&str, usize> = HashMap::new();
    for p in &inside {
        if let Some(c) = p.city.as_deref() {
            *names.entry(c).or_default() += 1;
        }
    }
    let name = names
        .into_iter()
        .max_by_key(|(c, n)| (*n, std::cmp::Reverse(*c)))
        .map(|(c, _)| c.to_string());
    let country = inside.iter().find_map(|p| p.country.clone());
    Some(Home { lat, lon, name, country, chosen: false })
}

/// Split time-ordered points into trips away from `home`.
pub fn find_trips(points: &[Point], home: &Home) -> Vec<Trip> {
    let h = (home.lat, home.lon);
    let away = |p: &Point| haversine_km((p.lat, p.lon), h) > HOME_RADIUS_KM;

    // Index ranges of each trip's away points, plus the home point just before.
    let mut runs: Vec<(Vec<usize>, Option<usize>, Option<usize>)> = Vec::new();
    let mut cur: Vec<usize> = Vec::new();
    let mut before: Option<usize> = None; // last home point before `cur`
    let mut home_since: Option<usize> = None; // first home point after `cur`'s last
    for (i, p) in points.iter().enumerate() {
        if away(p) {
            if let Some(&last) = cur.last() {
                let back_long = home_since.is_some_and(|hs| p.ts - points[hs].ts >= BACK_HOME_SECS);
                if back_long || p.ts - points[last].ts > AWAY_GAP_SECS {
                    runs.push((std::mem::take(&mut cur), before, home_since));
                    // The point right before this one, if it was at home.
                    before = if i > 0 && !away(&points[i - 1]) { Some(i - 1) } else { None };
                }
            } else if i > 0 && !away(&points[i - 1]) {
                before = Some(i - 1);
            }
            home_since = None;
            cur.push(i);
        } else if !cur.is_empty() {
            match home_since {
                None => home_since = Some(i),
                Some(hs) if p.ts - points[hs].ts >= BACK_HOME_SECS => {
                    runs.push((std::mem::take(&mut cur), before, Some(hs)));
                    before = None;
                    home_since = None;
                }
                _ => {}
            }
        }
    }
    if !cur.is_empty() {
        runs.push((cur, before, home_since));
    }

    runs.into_iter()
        .filter(|(idx, _, _)| {
            idx.len() >= MIN_PHOTOS
                && points[*idx.last().unwrap()].ts - points[idx[0]].ts >= MIN_SECS
        })
        .map(|(idx, before, after)| build_trip(points, &idx, before, after, home))
        .collect()
}

fn build_trip(
    points: &[Point],
    idx: &[usize],
    before: Option<usize>,
    after: Option<usize>,
    home: &Home,
) -> Trip {
    let pts: Vec<&Point> = idx.iter().map(|&i| &points[i]).collect();
    let first = pts[0];
    let last = *pts.last().unwrap();
    let d0 = first.local_date();

    // Days, in the order first photographed (a flight west can move the local
    // date backwards, so this is not always calendar order).
    let mut day_of: Vec<usize> = Vec::with_capacity(pts.len());
    let mut order: Vec<NaiveDate> = Vec::new();
    let mut index: HashMap<NaiveDate, usize> = HashMap::new();
    for p in &pts {
        let d = p.local_date();
        let i = *index.entry(d).or_insert_with(|| {
            order.push(d);
            order.len() - 1
        });
        day_of.push(i);
    }
    let mut days: Vec<TripDay> = order
        .iter()
        .map(|d| TripDay {
            date: d.format("%Y-%m-%d").to_string(),
            count: 0,
            km: 0.0,
            places: Vec::new(),
            cover_id: None,
            cover_path: None,
            cover_kind: None,
            highest_m: None,
            start_ts: i64::MAX,
            end_ts: i64::MIN,
        })
        .collect();

    // Route and distance. The trip starts and ends at home.
    let mut route = Vec::new();
    let (mut km_ground, mut km_air, mut flights) = (0.0, 0.0, 0usize);
    let mut add_hop = |km: f64, secs: Option<i64>, day: &mut TripDay| -> bool {
        let flight = is_flight(km, secs);
        let d = hop_km(km, flight);
        if flight {
            km_air += d;
            flights += 1;
        } else {
            km_ground += d;
        }
        day.km += d;
        flight
    };
    let home_pt = (home.lat, home.lon);
    let mut prev: (f64, f64) = home_pt;
    let mut prev_ts: Option<i64> = before.map(|b| points[b].ts).filter(|t| first.ts - t <= AWAY_GAP_SECS);
    for (k, p) in pts.iter().enumerate() {
        if p.in_air() {
            continue;
        }
        let here = (p.lat, p.lon);
        let km = haversine_km(prev, here);
        let flight = add_hop(km, prev_ts.map(|t| p.ts - t), &mut days[day_of[k]]);
        route.push(RoutePoint {
            lat: p.lat,
            lon: p.lon,
            ts: p.ts,
            day: day_of[k],
            flight,
            place: p.city.clone(),
            alt: p.alt,
        });
        prev = here;
        prev_ts = Some(p.ts);
    }
    let back_ts = after.map(|a| points[a].ts).filter(|t| t - last.ts <= AWAY_GAP_SECS);
    let km = haversine_km(prev, home_pt);
    let last_day = day_of[pts.len() - 1];
    add_hop(km, back_ts.zip(prev_ts).map(|(b, p)| b - p), &mut days[last_day]);

    // Per-day photos, places, highest point.
    let mut country_n: HashMap<String, usize> = HashMap::new();
    let mut city_n: HashMap<String, usize> = HashMap::new();
    let (mut countries, mut regions, mut cities) = (Vec::new(), Vec::new(), Vec::new());
    let mut highest: Option<(f64, i64)> = None;
    for (k, p) in pts.iter().enumerate() {
        let day = &mut days[day_of[k]];
        day.count += 1;
        day.start_ts = day.start_ts.min(p.ts);
        day.end_ts = day.end_ts.max(p.ts);
        if day.cover_id.is_none() && p.image {
            day.cover_id = Some(p.id);
            day.cover_path = Some(p.path.clone());
            day.cover_kind = Some("image");
        }
        if let Some(c) = &p.city {
            if !day.places.contains(c) {
                day.places.push(c.clone());
            }
            if !cities.contains(c) {
                cities.push(c.clone());
            }
            *city_n.entry(c.clone()).or_default() += 1;
        }
        if let Some(r) = &p.region {
            if !regions.contains(r) {
                regions.push(r.clone());
            }
        }
        if let Some(c) = &p.country {
            if !countries.contains(c) {
                countries.push(c.clone());
            }
            *country_n.entry(c.clone()).or_default() += 1;
        }
        if let (Some(a), false) = (p.alt, p.in_air()) {
            if highest.is_none_or(|(h, _)| a > h) {
                highest = Some((a, p.id));
            }
            if day.highest_m.is_none_or(|h| a > h) {
                day.highest_m = Some(a);
            }
        }
    }
    // A day of videos only still gets a cover.
    for (k, p) in pts.iter().enumerate() {
        let day = &mut days[day_of[k]];
        if day.cover_id.is_none() {
            day.cover_id = Some(p.id);
            day.cover_path = Some(p.path.clone());
            day.cover_kind = Some(kind_of(p));
        }
    }

    // Cover: a favourite photo, else the photo in the middle of the trip.
    let cover = pts
        .iter()
        .find(|p| p.favorite && p.image)
        .or_else(|| {
            let images: Vec<&&Point> = pts.iter().filter(|p| p.image).collect();
            images.get(images.len() / 2).copied()
        })
        .copied()
        .unwrap_or(pts[pts.len() / 2]);

    let name = trip_name(&country_n, &city_n, home);
    let end_date = last.local_date();
    Trip {
        id: format!("t{}", first.ts),
        name,
        start_ts: first.ts,
        end_ts: last.ts,
        tz_min: first.tz_min,
        start_date: d0.format("%Y-%m-%d").to_string(),
        end_date: end_date.format("%Y-%m-%d").to_string(),
        nights: (end_date - d0).num_days().max(0),
        count: pts.len(),
        cover_id: cover.id,
        cover_path: cover.path.clone(),
        cover_kind: kind_of(cover),
        km_ground: km_ground.round(),
        km_air: km_air.round(),
        flights,
        countries,
        regions,
        cities,
        highest_m: highest.map(|h| h.0.round()),
        highest_id: highest.map(|h| h.1),
        ids: pts.iter().map(|p| p.id).collect(),
        days,
        route,
    }
}

fn kind_of(p: &Point) -> &'static str {
    if p.image {
        "image"
    } else {
        "video"
    }
}

/// A plain name from where the photos were: the countries for a trip abroad
/// that crossed borders, else the one or two towns with the most photos.
fn trip_name(countries: &HashMap<String, usize>, cities: &HashMap<String, usize>, home: &Home) -> String {
    fn top(m: &HashMap<String, usize>) -> Vec<&str> {
        let mut v: Vec<(&String, &usize)> = m.iter().collect();
        v.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        v.into_iter().map(|(k, _)| k.as_str()).collect()
    }
    let cs = top(countries);
    let abroad = cs.iter().any(|c| Some(*c) != home.country.as_deref());
    if abroad && cs.len() > 1 {
        return join_names(&cs);
    }
    let ts = top(cities);
    // A second town only when it has a real share of the photos.
    let total: usize = cities.values().sum();
    let keep: Vec<&str> = ts
        .iter()
        .take(2)
        .enumerate()
        .filter(|(i, c)| *i == 0 || cities[**c] * 4 >= total)
        .map(|(_, c)| *c)
        .collect();
    match keep.len() {
        0 => cs.first().map(|c| c.to_string()).unwrap_or_else(|| "Trip".into()),
        _ => join_names(&keep),
    }
}

fn join_names(v: &[&str]) -> String {
    match v.len() {
        0 => String::new(),
        1 => v[0].to_string(),
        2 => format!("{} & {}", v[0], v[1]),
        n => format!("{}, {} & {} more", v[0], v[1], n - 2),
    }
}

/// Totals across trips, for the header.
#[derive(Debug, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Totals {
    pub trips: usize,
    pub nights: i64,
    pub km_ground: f64,
    pub km_air: f64,
    pub flights: usize,
    pub countries: usize,
    pub regions: usize,
}

pub fn totals(points: &[Point], trips: &[Trip]) -> Totals {
    let countries: HashSet<&str> = points.iter().filter_map(|p| p.country.as_deref()).collect();
    let regions: HashSet<(&str, &str)> = points
        .iter()
        .filter(|p| !p.in_air())
        .filter_map(|p| Some((p.country.as_deref()?, p.region.as_deref()?)))
        .collect();
    Totals {
        trips: trips.len(),
        nights: trips.iter().map(|t| t.nights).sum(),
        km_ground: trips.iter().map(|t| t.km_ground).sum(),
        km_air: trips.iter().map(|t| t.km_air).sum(),
        flights: trips.iter().map(|t| t.flights).sum(),
        countries: countries.len(),
        regions: regions.len(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DELHI: (f64, f64) = (28.61, 77.21);
    const JAIPUR: (f64, f64) = (26.91, 75.79); // ~235 km by air
    const GOA: (f64, f64) = (15.49, 73.83); // ~1500 km
    const H: i64 = 3600;
    const D: i64 = 24 * H;
    const T0: i64 = 1_767_225_600; // 2026-01-01 00:00 UTC

    fn pt(id: i64, ts: i64, at: (f64, f64), city: &str) -> Point {
        Point {
            id,
            path: format!("/p/{id}.jpg"),
            ts,
            tz_min: 330,
            lat: at.0,
            lon: at.1,
            alt: None,
            city: Some(city.into()),
            region: Some(format!("{city} state")),
            country: Some("India".into()),
            favorite: false,
            image: true,
        }
    }

    /// Ten days at home, a road trip to Jaipur, home again, then a flight to Goa.
    fn library() -> Vec<Point> {
        let mut v = Vec::new();
        let mut id = 0;
        let mut add = |ts: i64, at, city: &str| {
            id += 1;
            v.push(pt(id, ts, at, city));
        };
        for d in 0..10 {
            add(T0 + d * D + 12 * H, DELHI, "Delhi");
        }
        // Leave on day 10 morning, 2 days in Jaipur.
        for k in 0..6 {
            add(T0 + 10 * D + 9 * H + k * 6 * H, JAIPUR, "Jaipur");
        }
        add(T0 + 12 * D + 20 * H, DELHI, "Delhi");
        add(T0 + 13 * D + 10 * H, DELHI, "Delhi");
        // Fly to Goa 2 hours after a home photo.
        add(T0 + 15 * D + 8 * H, DELHI, "Delhi");
        for k in 0..8 {
            add(T0 + 15 * D + 10 * H + k * 5 * H, GOA, "Panaji");
        }
        v
    }

    #[test]
    fn guesses_home_from_the_most_days() {
        let home = guess_home(&library()).unwrap();
        assert_eq!(home.name.as_deref(), Some("Delhi"));
        assert!(haversine_km((home.lat, home.lon), DELHI) < 1.0);
    }

    #[test]
    fn splits_trips_and_measures_them() {
        let pts = library();
        let home = guess_home(&pts).unwrap();
        let trips = find_trips(&pts, &home);
        assert_eq!(trips.len(), 2, "{trips:#?}");

        let jaipur = &trips[0];
        assert_eq!(jaipur.name, "Jaipur");
        assert_eq!(jaipur.count, 6);
        assert_eq!(jaipur.flights, 0);
        // There and back by road: ~2 × 235 km × 1.15.
        assert!((500.0..600.0).contains(&jaipur.km_ground), "{}", jaipur.km_ground);
        assert_eq!(jaipur.days.len(), 2);

        let goa = &trips[1];
        assert_eq!(goa.flights, 2, "out and back are both over 700 km");
        assert!(goa.km_air > 2800.0);
        assert_eq!(goa.km_ground, 0.0);
    }

    #[test]
    fn a_long_gap_between_away_photos_splits_a_trip() {
        let home = Home { lat: DELHI.0, lon: DELHI.1, name: None, country: Some("India".into()), chosen: true };
        let mut pts: Vec<Point> = (0..5).map(|k| pt(k, T0 + k * H, GOA, "Panaji")).collect();
        pts.extend((0..5).map(|k| pt(10 + k, T0 + 5 * D + k * H, GOA, "Panaji")));
        assert_eq!(find_trips(&pts, &home).len(), 2);
    }

    #[test]
    fn short_or_tiny_runs_are_not_trips() {
        let home = Home { lat: DELHI.0, lon: DELHI.1, name: None, country: None, chosen: true };
        // Five photos within an hour.
        let pts: Vec<Point> = (0..5).map(|k| pt(k, T0 + k * 600, GOA, "Panaji")).collect();
        assert!(find_trips(&pts, &home).is_empty());
        // Four photos over a day.
        let pts: Vec<Point> = (0..4).map(|k| pt(k, T0 + k * 6 * H, GOA, "Panaji")).collect();
        assert!(find_trips(&pts, &home).is_empty());
    }

    #[test]
    fn plane_photos_stay_off_the_route_and_records() {
        let home = Home { lat: DELHI.0, lon: DELHI.1, name: None, country: None, chosen: true };
        let mut pts: Vec<Point> = (0..6).map(|k| pt(k, T0 + k * H, GOA, "Panaji")).collect();
        pts[2].alt = Some(10_500.0);
        pts[3].alt = Some(40.0);
        let t = &find_trips(&pts, &home)[0];
        assert_eq!(t.count, 6);
        assert_eq!(t.route.len(), 5);
        assert_eq!(t.highest_m, Some(40.0));
    }

    #[test]
    fn names_multi_country_trips_by_country() {
        let home = Home { lat: DELHI.0, lon: DELHI.1, name: None, country: Some("India".into()), chosen: true };
        let mut pts: Vec<Point> = (0..6).map(|k| pt(k, T0 + k * H, (48.85, 2.35), "Paris")).collect();
        for p in &mut pts[..4] {
            p.country = Some("France".into());
        }
        for p in &mut pts[4..] {
            p.country = Some("Italy".into());
            p.city = Some("Rome".into());
            p.lat = 41.9;
            p.lon = 12.5;
        }
        assert_eq!(find_trips(&pts, &home)[0].name, "France & Italy");
    }

    #[test]
    fn local_dates_follow_the_photos_zone() {
        // 20:00 UTC is already the next day in India (+5:30).
        let p = pt(1, T0 + 20 * H, DELHI, "Delhi");
        assert_eq!(p.local_date().to_string(), "2026-01-02");
    }
}
