#![cfg_attr(not(target_os = "macos"), allow(dead_code))]
//! Pure album-id grammar and local-time month bounds. No `crate::` references.

use chrono::{DateTime, Duration, NaiveDate, TimeZone};

/// "Recents" is a grid of the newest images; we list at most this many.
pub const RECENT_LIMIT: usize = 1000;

#[derive(Debug, Clone, PartialEq)]
pub enum Filter {
    /// newest RECENT_LIMIT images by creationDate
    Recent,
    /// local-time month range [start, end)
    Month { year: i32, month: u32 },
    /// User/shared album, identified by the collection's localIdentifier
    Album(String),
    /// a Smart album
    Smart(SmartAlbum),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmartAlbum {
    Favorites,
    /// `PHAssetCollectionSubtype.smartAlbumRAW` (217)
    Raw,
}

/// Parse an album id. Any other id — including `folder:` ids, which are for
/// tree expansion only — is rejected with "Unknown Apple Photos album".
pub fn parse(id: &str) -> Result<Filter, String> {
    let rest = id
        .strip_prefix("apple-photos:")
        .ok_or_else(|| "Unknown Apple Photos album".to_string())?;
    match rest {
        "recent" => Ok(Filter::Recent),
        "smart:favorites" => Ok(Filter::Smart(SmartAlbum::Favorites)),
        "smart:raw" => Ok(Filter::Smart(SmartAlbum::Raw)),
        _ => {
            if let Some(month) = rest.strip_prefix("month:") {
                let Some((year, month_num)) = month.split_once('-') else {
                    return Err("Unknown Apple Photos album".to_string());
                };
                if year.len() != 4 || month_num.len() != 2 {
                    return Err("Unknown Apple Photos album".to_string());
                }
                let y: i32 = year
                    .parse()
                    .map_err(|_| "Unknown Apple Photos album".to_string())?;
                let m: u32 = month_num
                    .parse()
                    .map_err(|_| "Unknown Apple Photos album".to_string())?;
                if !(1..=12).contains(&m) {
                    return Err("Unknown Apple Photos album".to_string());
                }
                return Ok(Filter::Month { year: y, month: m });
            }
            if let Some(lid) = rest.strip_prefix("album:") {
                if lid.is_empty() {
                    return Err("Unknown Apple Photos album".to_string());
                }
                return Ok(Filter::Album(lid.to_string()));
            }
            Err("Unknown Apple Photos album".to_string())
        }
    }
}

/// First instant at or after local midnight on the 1st. If midnight falls in
/// a DST gap (e.g. America/Asuncion 2017-10-01 00:00 -> 01:00), this returns
/// the transition instant, so the end of one month equals the start of the next.
pub fn month_start<TZ: TimeZone>(tz: &TZ, year: i32, month: u32) -> DateTime<TZ> {
    let midnight = NaiveDate::from_ymd_opt(year, month, 1)
        .expect("month validated by parse")
        .and_hms_opt(0, 0, 0)
        .unwrap();
    let mut t = midnight;
    for _ in 0..=12 {
        // 15-minute steps, up to 3 h
        if let Some(d) = tz.from_local_datetime(&t).earliest() {
            return d;
        }
        t += Duration::minutes(15);
    }
    tz.from_utc_datetime(&midnight) // last resort, never panic
}

/// Local-time bounds of a month: [start, end), inclusive start / exclusive end.
/// Pure: the caller passes the zone, so tests can pass a fixed zone.
///
/// December rolls to January of the next year. `.earliest()` resolves ambiguous
/// local times (DST fall-back) to the earlier instant.
pub fn month_bounds<TZ: TimeZone>(tz: &TZ, year: i32, month: u32) -> (DateTime<TZ>, DateTime<TZ>) {
    let (next_year, next_month) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    (
        month_start(tz, year, month),
        month_start(tz, next_year, next_month),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{FixedOffset, MappedLocalTime, NaiveDateTime, Offset, TimeZone};

    /// A fixed zone with a few instantaneous transitions, so the DST tests can
    /// exercise gap and fall-back handling without a tz database.
    #[derive(Debug, Clone)]
    struct TinyDstZone {
        /// offset before the first transition, in seconds
        initial: i32,
        /// (epoch seconds, offset seconds), sorted ascending
        transitions: Vec<(i64, i32)>,
    }

    #[derive(Debug, Clone, PartialEq)]
    struct TinyOffset(i32);

    impl Offset for TinyOffset {
        fn fix(&self) -> FixedOffset {
            FixedOffset::east_opt(self.0).unwrap()
        }
    }

    impl TimeZone for TinyDstZone {
        type Offset = TinyOffset;

        fn from_offset(offset: &TinyOffset) -> Self {
            TinyDstZone {
                initial: offset.0,
                transitions: vec![],
            }
        }

        fn offset_from_utc_date(&self, utc: &NaiveDate) -> TinyOffset {
            self.offset_from_utc_datetime(&utc.and_hms_opt(0, 0, 0).unwrap())
        }

        fn offset_from_utc_datetime(&self, utc: &NaiveDateTime) -> TinyOffset {
            let ts = utc.and_utc().timestamp();
            let mut offset = self.initial;
            for &(t, o) in &self.transitions {
                if ts >= t {
                    offset = o;
                } else {
                    break;
                }
            }
            TinyOffset(offset)
        }

        fn offset_from_local_date(&self, local: &NaiveDate) -> MappedLocalTime<TinyOffset> {
            self.offset_from_local_datetime(&local.and_hms_opt(0, 0, 0).unwrap())
        }

        fn offset_from_local_datetime(&self, local: &NaiveDateTime) -> MappedLocalTime<TinyOffset> {
            let mut candidates = vec![self.initial];
            candidates.extend(self.transitions.iter().map(|&(_, o)| o));
            candidates.sort_unstable();
            candidates.dedup();
            let mut matching = Vec::new();
            for &o in &candidates {
                let utc = *local - Duration::seconds(i64::from(o));
                if self.offset_from_utc_datetime(&utc).0 == o {
                    matching.push(TinyOffset(o));
                }
            }
            match matching.len() {
                0 => MappedLocalTime::None,
                1 => MappedLocalTime::Single(matching.remove(0)),
                _ => MappedLocalTime::Ambiguous(matching[0].clone(), matching[1].clone()),
            }
        }
    }

    /// 2025: spring forward 2025-03-09T08:00:00Z (-06:00 -> -05:00) and
    /// fall back 2025-11-02T06:00:00Z (-05:00 -> -06:00).
    fn chicago_like() -> TinyDstZone {
        TinyDstZone {
            initial: -6 * 3600,
            transitions: vec![(1_741_507_200, -5 * 3600), (1_762_063_200, -6 * 3600)],
        }
    }

    /// 2017: spring forward 2017-10-01T04:00:00Z (-04:00 -> -03:00).
    fn asuncion_like() -> TinyDstZone {
        TinyDstZone {
            initial: -4 * 3600,
            transitions: vec![(1_506_830_400, -3 * 3600)],
        }
    }

    #[test]
    fn parse_accepts_all_listing_ids() {
        assert_eq!(parse("apple-photos:recent"), Ok(Filter::Recent));
        assert_eq!(
            parse("apple-photos:smart:favorites"),
            Ok(Filter::Smart(SmartAlbum::Favorites))
        );
        assert_eq!(
            parse("apple-photos:smart:raw"),
            Ok(Filter::Smart(SmartAlbum::Raw))
        );
        assert_eq!(
            parse("apple-photos:month:2025-09"),
            Ok(Filter::Month {
                year: 2025,
                month: 9
            })
        );
        assert_eq!(
            parse("apple-photos:album:01234567-89ab-cdef-0123-456789abcdef/L0/001"),
            Ok(Filter::Album(
                "01234567-89ab-cdef-0123-456789abcdef/L0/001".to_string()
            ))
        );
    }

    #[test]
    fn parse_rejects_anything_else() {
        // foreign prefix
        assert!(parse("immich:recent").is_err());
        // month with out-of-range month / malformed shapes
        assert!(parse("apple-photos:month:2025-13").is_err());
        assert!(parse("apple-photos:month:2025-00").is_err());
        assert!(parse("apple-photos:month:2025-9").is_err());
        assert!(parse("apple-photos:month:25-09").is_err());
        assert!(parse("apple-photos:month:2025-09x").is_err());
        // folder ids are for tree expansion only
        assert!(parse("apple-photos:folder:01234567-89ab-cdef-0123-456789abcdef/L0/001").is_err());
        // empty album id
        assert!(parse("apple-photos:album:").is_err());
        // unknown suffix
        assert!(parse("apple-photos:whatever").is_err());
        assert!(parse("apple-photos:").is_err());
        assert!(parse("").is_err());
    }

    #[test]
    fn month_bounds_rolls_december_into_january() {
        let tz = FixedOffset::east_opt(0).unwrap();
        let (start, end) = month_bounds(&tz, 2026, 12);
        assert_eq!(start.to_rfc3339(), "2026-12-01T00:00:00+00:00");
        assert_eq!(end.to_rfc3339(), "2027-01-01T00:00:00+00:00");
    }

    #[test]
    fn month_bounds_january_stays_in_year() {
        let tz = FixedOffset::east_opt(0).unwrap();
        let (start, end) = month_bounds(&tz, 2026, 1);
        assert_eq!(start.to_rfc3339(), "2026-01-01T00:00:00+00:00");
        assert_eq!(end.to_rfc3339(), "2026-02-01T00:00:00+00:00");
    }

    #[test]
    fn month_bounds_respects_dst_transition_in_month() {
        let tz = chicago_like();
        // March 2025: spring forward on 2025-03-09 (-06:00 -> -05:00)
        let (start, end) = month_bounds(&tz, 2025, 3);
        assert_eq!(start.to_rfc3339(), "2025-03-01T00:00:00-06:00");
        assert_eq!(end.to_rfc3339(), "2025-04-01T00:00:00-05:00");
    }

    #[test]
    fn month_bounds_after_fall_back() {
        let tz = chicago_like();
        // December 2025 — long after the 2025-11-02 fall-back
        let (start, end) = month_bounds(&tz, 2025, 12);
        assert_eq!(start.to_rfc3339(), "2025-12-01T00:00:00-06:00");
        assert_eq!(end.to_rfc3339(), "2026-01-01T00:00:00-06:00");
    }

    #[test]
    fn month_bounds_across_dst_gap_has_contiguous_boundary() {
        let tz = asuncion_like();
        // 2017-10-01 00:00 local falls in the spring-forward gap (-> 01:00)
        let (_, end_sept) = month_bounds(&tz, 2017, 9);
        let (start_oct, _) = month_bounds(&tz, 2017, 10);
        assert_eq!(end_sept, start_oct);
        assert_eq!(start_oct.to_rfc3339(), "2017-10-01T01:00:00-03:00");
    }

    #[test]
    fn month_bounds_respects_fixed_offset() {
        let tz = FixedOffset::east_opt(2 * 3600).unwrap(); // +02:00
        let (start, end) = month_bounds(&tz, 2026, 3);
        assert_eq!(start.to_rfc3339(), "2026-03-01T00:00:00+02:00");
        assert_eq!(end.to_rfc3339(), "2026-04-01T00:00:00+02:00");
    }
}
