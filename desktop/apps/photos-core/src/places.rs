//! Offline place names (GeoNames, CC BY 4.0) and "library by place" grouping.
//! No network, and no names are taken from the photos' file names.

use crate::{Error, Index, Order, Result};
use std::collections::HashMap;
use std::path::Path;

const HEADER: usize = 20;
const REC: usize = 20;
const MAX_KM: f32 = 50.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub name: String,
    pub region: String,
    pub country: String,
}

/// The whole file is kept as bytes and read in place, so loading is one read.
pub struct PlaceIndex {
    data: Vec<u8>,
    n_cells: usize,
    n_records: usize,
    strings: usize,
}

fn u32_at(d: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}
fn f32_at(d: &[u8], o: usize) -> f32 {
    f32::from_bits(u32_at(d, o))
}

fn haversine_km(a: (f32, f32), b: (f32, f32)) -> f32 {
    let (la1, lo1, la2, lo2) = (
        (a.0 as f64).to_radians(),
        (a.1 as f64).to_radians(),
        (b.0 as f64).to_radians(),
        (b.1 as f64).to_radians(),
    );
    let h = ((la2 - la1) / 2.0).sin().powi(2)
        + la1.cos() * la2.cos() * ((lo2 - lo1) / 2.0).sin().powi(2);
    (2.0 * 6371.0 * h.sqrt().min(1.0).asin()) as f32
}

impl PlaceIndex {
    /// An index that knows no places (when the places file is missing): every lookup is none.
    pub fn empty() -> PlaceIndex {
        let mut data = b"PKPL".to_vec();
        data.extend_from_slice(&1u32.to_le_bytes());
        data.resize(HEADER, 0);
        PlaceIndex {
            data,
            n_cells: 0,
            n_records: 0,
            strings: HEADER,
        }
    }

    pub fn load(path: &Path) -> Result<PlaceIndex> {
        let data = std::fs::read(path)?;
        let bad = || Error::Unsupported;
        if data.len() < HEADER || &data[..4] != b"PKPL" || u32_at(&data, 4) != 1 {
            return Err(bad());
        }
        let n_cells = u32_at(&data, 8) as usize;
        let n_records = u32_at(&data, 12) as usize;
        let strings_len = u32_at(&data, 16) as usize;
        let need = HEADER
            .checked_add(n_cells.checked_mul(8).ok_or_else(bad)?)
            .and_then(|v| v.checked_add(n_records.checked_mul(REC)?))
            .and_then(|v| v.checked_add(strings_len))
            .ok_or_else(bad)?;
        if need != data.len() {
            return Err(bad());
        }
        let strings = HEADER + n_cells * 8 + n_records * REC;
        Ok(PlaceIndex {
            data,
            n_cells,
            n_records,
            strings,
        })
    }

    fn cell_at(&self, i: usize) -> (u32, usize) {
        let o = HEADER + i * 8;
        (u32_at(&self.data, o), u32_at(&self.data, o + 4) as usize)
    }

    /// Records of one cell: (first, end) or None.
    fn cell_range(&self, cell: u32) -> Option<(usize, usize)> {
        let (mut lo, mut hi) = (0usize, self.n_cells);
        while lo < hi {
            let mid = (lo + hi) / 2;
            if self.cell_at(mid).0 < cell {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        if lo >= self.n_cells || self.cell_at(lo).0 != cell {
            return None;
        }
        let first = self.cell_at(lo).1;
        let end = if lo + 1 < self.n_cells {
            self.cell_at(lo + 1).1
        } else {
            self.n_records
        };
        Some((first.min(self.n_records), end.min(self.n_records)))
    }

    fn rec_off(&self, i: usize) -> usize {
        HEADER + self.n_cells * 8 + i * REC
    }

    fn string(&self, off: u32) -> String {
        let start = self.strings + off as usize;
        let Some(tail) = self.data.get(start..) else {
            return String::new();
        };
        let end = tail.iter().position(|&b| b == 0).unwrap_or(tail.len());
        String::from_utf8_lossy(&tail[..end]).into_owned()
    }

    /// The closest city within 50 km, else `None`.
    pub fn nearest(&self, lat: f32, lon: f32) -> Option<Place> {
        if !lat.is_finite() || !lon.is_finite() || !(-90.0..=90.0).contains(&lat) {
            return None;
        }
        let lon = ((lon + 180.0).rem_euclid(360.0)) - 180.0;
        let la0 = lat.floor() as i32;
        // 1 degree of longitude shrinks towards the poles; search enough cells to cover 50 km
        let coslat = (lat as f64).to_radians().cos().max(0.01);
        let reach = (MAX_KM as f64 / (111.0 * coslat)).ceil() as i32;
        let reach = reach.clamp(1, 180);
        let lo0 = lon.floor() as i32;
        let mut best: Option<(f32, usize)> = None;
        for dla in -1..=1 {
            let la = la0 + dla;
            if !(-90..90).contains(&la) {
                continue;
            }
            let mut seen_cols = std::collections::HashSet::new();
            for dlo in -reach..=reach {
                let lo = (lo0 + dlo + 180).rem_euclid(360);
                if !seen_cols.insert(lo) {
                    continue;
                }
                let cell = ((la + 90) * 360 + lo) as u32;
                let Some((a, b)) = self.cell_range(cell) else {
                    continue;
                };
                for i in a..b {
                    let o = self.rec_off(i);
                    let d = haversine_km(
                        (lat, lon),
                        (f32_at(&self.data, o), f32_at(&self.data, o + 4)),
                    );
                    if d <= MAX_KM && best.is_none_or(|(bd, _)| d < bd) {
                        best = Some((d, i));
                    }
                }
            }
        }
        let (_, i) = best?;
        let o = self.rec_off(i);
        let cc = String::from_utf8_lossy(&self.data[o + 16..o + 18]).into_owned();
        Some(Place {
            name: self.string(u32_at(&self.data, o + 8)),
            region: self.string(u32_at(&self.data, o + 12)),
            country: cc,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupKind {
    Place,
    Month,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupBy {
    Place,
    Month,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub title: String,
    pub kind: GroupKind,
    pub count: u32,
    /// Photo id of the newest photo in the group.
    pub cover: i64,
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// (year, month 1-12) of a Unix time, UTC.
fn year_month(unix: i64) -> (i64, usize) {
    let z = unix.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m as usize)
}

/// (key, title, sort key) of the month group a photo taken at `taken` belongs to; no date gives
/// the "Undated" group.
pub fn month_group(taken: Option<i64>) -> (String, String, i64) {
    match taken {
        Some(t) => {
            let (y, m) = year_month(t);
            (
                format!("{y:04}-{m:02}"),
                format!("{} {y}", MONTHS[m - 1]),
                y * 12 + m as i64,
            )
        }
        None => ("undated".into(), "Undated".into(), i64::MIN),
    }
}

/// The text shown for a place ("Name, Region", or just the name).
pub fn place_title(pl: &Place) -> String {
    if pl.region.is_empty() || pl.region == pl.name {
        pl.name.clone()
    } else {
        format!("{}, {}", pl.name, pl.region)
    }
}

/// The key that makes two photos one place group.
pub fn place_key(pl: &Place) -> String {
    format!("{}|{}|{}", pl.name, pl.region, pl.country)
}

/// Groups of the whole library, newest first. Place groups hold only photos with GPS inside
/// 50 km of a known city; photos without GPS are only in month groups. Photos with no date
/// go to an "Undated" month group so the month counts add up to the library.
pub fn groups(index: &Index, places: &PlaceIndex, by: GroupBy) -> Vec<Group> {
    let kind = match by {
        GroupBy::Place => GroupKind::Place,
        GroupBy::Month => GroupKind::Month,
    };
    // key -> (title, sort key, count, cover id, cover time)
    let mut map: HashMap<String, (String, i64, u32, i64, i64)> = HashMap::new();
    let mut cache: HashMap<(i32, i32), Option<Place>> = HashMap::new();
    let total = index.count().min(u32::MAX as u64) as u32;
    let mut offset = 0u32;
    const PAGE: u32 = 2000;
    loop {
        let page = index.photos(Order::NewestFirst, offset, PAGE);
        if page.is_empty() {
            break;
        }
        offset += page.len() as u32;
        for p in &page {
            let (key, title, sort) = match by {
                GroupBy::Month => month_group(p.taken_unix),
                GroupBy::Place => {
                    let Some((lat, lon)) = p.lat_lon else {
                        continue;
                    };
                    // ~1 km buckets so a burst of photos costs one lookup
                    let bucket = ((lat * 100.0).round() as i32, (lon * 100.0).round() as i32);
                    let place = cache
                        .entry(bucket)
                        .or_insert_with(|| places.nearest(lat, lon))
                        .clone();
                    let Some(pl) = place else { continue };
                    (place_key(&pl), place_title(&pl), 0)
                }
            };
            let t = p.taken_unix.unwrap_or(i64::MIN);
            let e = map.entry(key).or_insert((title, sort, 0, p.id, t));
            e.2 += 1;
            if t > e.4 {
                e.3 = p.id;
                e.4 = t;
            }
        }
        if offset >= total {
            break;
        }
    }
    let mut v: Vec<_> = map.into_values().collect();
    match by {
        GroupBy::Month => v.sort_by(|a, b| b.1.cmp(&a.1)),
        GroupBy::Place => v.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0))),
    }
    v.into_iter()
        .map(|(title, _, count, cover, _)| Group {
            title,
            kind,
            count,
            cover,
        })
        .collect()
}
