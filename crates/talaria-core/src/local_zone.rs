//! The local time zone as data: which offset is in force at a time.
//!
//! The application reads the system's zone file and hands its bytes in. Nothing here reads a
//! file, the environment or a clock.

/// Seconds in a day.
const DAY: i64 = 86_400;

/// The offsets of one zone over time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalZone {
    /// When an offset begins, in seconds since 1970, with the seconds east of UTC.
    changes: Vec<(i64, i32)>,
    /// The offset before the first change.
    first: i32,
    /// The rule after the last change.
    rule: Option<Rule>,
}

impl LocalZone {
    /// Coordinated universal time.
    #[must_use]
    pub fn utc() -> Self {
        Self {
            changes: Vec::new(),
            first: 0,
            rule: None,
        }
    }

    /// A zone written as a rule, for example `EST5EDT,M3.2.0,M11.1.0`.
    #[must_use]
    pub fn from_rule(text: &str) -> Option<Self> {
        let rule = Rule::parse(text)?;
        Some(Self {
            changes: Vec::new(),
            first: rule.standard,
            rule: Some(rule),
        })
    }

    /// A zone from the bytes of a file of the system's time zone database (RFC 9636).
    #[must_use]
    pub fn from_file(bytes: &[u8]) -> Option<Self> {
        let (head, rest) = Counts::read(bytes)?;
        if head.version == 0 {
            return head.block(rest, 4).map(|(changes, first, _)| Self {
                changes,
                first,
                rule: None,
            });
        }
        // The first block repeats the zone with short times for old readers.
        let (_, _, rest) = head.block(rest, 4)?;
        let (head, rest) = Counts::read(rest)?;
        let (changes, first, rest) = head.block(rest, 8)?;
        let footer = rest.strip_prefix(b"\n")?;
        let end = footer.iter().position(|byte| *byte == b'\n')?;
        let footer = std::str::from_utf8(&footer[..end]).ok()?;
        let rule = match footer {
            "" => None,
            text => Some(Rule::parse(text)?),
        };
        Some(Self {
            changes,
            first,
            rule,
        })
    }

    /// Seconds east of UTC at a time in seconds since 1970.
    #[must_use]
    pub fn offset_at(&self, seconds: i64) -> i32 {
        let after = self.changes.partition_point(|(from, _)| *from <= seconds);
        if after == self.changes.len()
            && let Some(rule) = &self.rule
        {
            return rule.offset_at(seconds);
        }
        match after.checked_sub(1) {
            Some(index) => self.changes[index].1,
            None => self.first,
        }
    }

    /// Seconds since 1970 on the wall of this zone.
    fn wall(&self, at_ms: i64) -> i64 {
        let seconds = at_ms.div_euclid(1000);
        seconds.saturating_add(i64::from(self.offset_at(seconds)))
    }

    /// The local day of a time in milliseconds since 1970, counted from 1970-01-01.
    #[must_use]
    pub fn day(&self, at_ms: i64) -> i64 {
        self.wall(at_ms).div_euclid(DAY)
    }

    /// The local time of day, as `14:03`.
    #[must_use]
    pub fn clock(&self, at_ms: i64) -> String {
        let minutes = self.wall(at_ms).rem_euclid(DAY) / 60;
        format!("{:02}:{:02}", minutes / 60, minutes % 60)
    }
}

/// A day counted from 1970-01-01, as `Tue 29 Dec 2026`.
#[must_use]
pub fn day_text(day: i64) -> String {
    const WEEKDAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let (year, month, date) = crate::directory::rows::civil_from_days(day);
    // The remainder is below seven and a month lies between 1 and 12.
    let weekday = WEEKDAYS[day.rem_euclid(7) as usize];
    let month = MONTHS[(month as usize).saturating_sub(1) % 12];
    format!("{weekday} {date} {month} {year}")
}

/// The counts at the head of a block of a zone file.
struct Counts {
    version: u8,
    utc_flags: usize,
    standard_flags: usize,
    leaps: usize,
    changes: usize,
    kinds: usize,
    names: usize,
}

/// The changes, the offset before the first of them, and what follows the block.
type Block<'a> = (Vec<(i64, i32)>, i32, &'a [u8]);

impl Counts {
    fn read(bytes: &[u8]) -> Option<(Self, &[u8])> {
        let head = bytes.get(..44)?;
        if &head[..4] != b"TZif" {
            return None;
        }
        let count = |index: usize| {
            let at = 20 + index * 4;
            let number = u32::from_be_bytes(head[at..at + 4].try_into().ok()?);
            // No zone comes near this. A damaged file must not ask for all memory.
            (number <= 100_000).then_some(number as usize)
        };
        let counts = Self {
            version: head[4],
            utc_flags: count(0)?,
            standard_flags: count(1)?,
            leaps: count(2)?,
            changes: count(3)?,
            kinds: count(4)?,
            names: count(5)?,
        };
        (counts.kinds > 0).then_some((counts, &bytes[44..]))
    }

    /// Read a block whose times have `width` bytes.
    fn block<'a>(&self, bytes: &'a [u8], width: usize) -> Option<Block<'a>> {
        let (times, rest) = bytes.split_at_checked(self.changes * width)?;
        let (indexes, rest) = rest.split_at_checked(self.changes)?;
        let (kinds, rest) = rest.split_at_checked(self.kinds * 6)?;
        let unread = self.names + self.leaps * (width + 4) + self.standard_flags + self.utc_flags;
        let (_, rest) = rest.split_at_checked(unread)?;
        let offsets: Vec<i32> = kinds
            .as_chunks::<6>()
            .0
            .iter()
            .map(|[a, b, c, d, ..]| i32::from_be_bytes([*a, *b, *c, *d]))
            .collect();
        let mut changes = Vec::with_capacity(self.changes);
        for (time, index) in times.chunks_exact(width).zip(indexes) {
            let time = if width == 8 {
                i64::from_be_bytes(time.try_into().ok()?)
            } else {
                i64::from(i32::from_be_bytes(time.try_into().ok()?))
            };
            changes.push((time, *offsets.get(usize::from(*index))?));
        }
        Some((changes, *offsets.first()?, rest))
    }
}

/// A repeating rule: standard time, and daylight saving time between two dates of each year.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Rule {
    standard: i32,
    saving: Option<Saving>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Saving {
    offset: i32,
    starts: (Date, i64),
    ends: (Date, i64),
}

/// A date that a rule names in each year.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Date {
    /// Day 1 to 365. The 29th of February is never counted.
    WithoutLeapDay(i64),
    /// Day 0 to 365. The 29th of February is counted.
    WithLeapDay(i64),
    /// A weekday (0 is Sunday) of a week of a month. Week 5 is the last one.
    Weekday { month: i64, week: i64, day: i64 },
}

impl Rule {
    fn parse(text: &str) -> Option<Self> {
        let mut text = Scan(text);
        text.name()?;
        let standard = -text.duration(24)?;
        let standard = i32::try_from(standard).ok()?;
        if text.0.is_empty() {
            return Some(Self {
                standard,
                saving: None,
            });
        }
        text.name()?;
        let offset = if text.0.is_empty() || text.0.starts_with(',') {
            standard + 3600
        } else {
            i32::try_from(-text.duration(24)?).ok()?
        };
        // Without dates the system uses those of the United States.
        let mut dates = Scan(if text.0.is_empty() {
            ",M3.2.0,M11.1.0"
        } else {
            text.0
        });
        let starts = dates.date()?;
        let ends = dates.date()?;
        dates.0.is_empty().then_some(Self {
            standard,
            saving: Some(Saving {
                offset,
                starts,
                ends,
            }),
        })
    }

    fn offset_at(&self, seconds: i64) -> i32 {
        let Some(saving) = &self.saving else {
            return self.standard;
        };
        let local_day = seconds
            .saturating_add(i64::from(self.standard))
            .div_euclid(DAY);
        let (year, _, _) = crate::directory::rows::civil_from_days(local_day);
        let at = |(date, time): (Date, i64), offset: i32| {
            date.day_of(year) * DAY + time - i64::from(offset)
        };
        let starts = at(saving.starts, self.standard);
        let ends = at(saving.ends, saving.offset);
        let is_saving = if starts < ends {
            (starts..ends).contains(&seconds)
        } else {
            !(ends..starts).contains(&seconds)
        };
        if is_saving {
            saving.offset
        } else {
            self.standard
        }
    }
}

impl Date {
    /// The day counted from 1970-01-01.
    fn day_of(self, year: i64) -> i64 {
        let start = crate::rewind::checkpoints::days_from_civil(year, 1, 1);
        match self {
            Self::WithLeapDay(day) => start + day,
            Self::WithoutLeapDay(day) => {
                let march = crate::rewind::checkpoints::days_from_civil(year, 3, 1);
                let has_leap_day = march - start == 60;
                start + day - 1 + i64::from(has_leap_day && day >= 60)
            }
            Self::Weekday { month, week, day } => {
                let first = crate::rewind::checkpoints::days_from_civil(year, month, 1);
                let next = if month == 12 {
                    crate::rewind::checkpoints::days_from_civil(year + 1, 1, 1)
                } else {
                    crate::rewind::checkpoints::days_from_civil(year, month + 1, 1)
                };
                // 1970-01-01 was a Thursday.
                let weekday = (first + 4).rem_euclid(7);
                let mut found = first + (day - weekday).rem_euclid(7) + (week - 1) * 7;
                while found >= next {
                    found -= 7;
                }
                found
            }
        }
    }
}

/// What is left to read of a rule.
struct Scan<'a>(&'a str);

impl Scan<'_> {
    fn take(&mut self, mark: char) -> bool {
        match self.0.strip_prefix(mark) {
            Some(rest) => {
                self.0 = rest;
                true
            }
            None => false,
        }
    }

    /// The name of an offset: three letters or more, or anything in angle brackets.
    fn name(&mut self) -> Option<()> {
        let length = if self.take('<') {
            let end = self.0.find('>')?;
            self.0 = &self.0[end + 1..];
            return (end > 0).then_some(());
        } else {
            self.0.bytes().take_while(u8::is_ascii_alphabetic).count()
        };
        self.0 = &self.0[length..];
        (length >= 3).then_some(())
    }

    fn number(&mut self, most: i64) -> Option<i64> {
        let length = self.0.bytes().take_while(u8::is_ascii_digit).count();
        let number = self.0.get(..length)?.parse().ok()?;
        self.0 = &self.0[length..];
        (number <= most).then_some(number)
    }

    /// `[+-]hh[:mm[:ss]]` in seconds.
    fn duration(&mut self, most_hours: i64) -> Option<i64> {
        let sign = if self.take('-') {
            -1
        } else {
            self.take('+');
            1
        };
        let mut seconds = self.number(most_hours)? * 3600;
        if self.take(':') {
            seconds += self.number(59)? * 60;
            if self.take(':') {
                seconds += self.number(59)?;
            }
        }
        Some(sign * seconds)
    }

    /// `,date[/time]`.
    fn date(&mut self) -> Option<(Date, i64)> {
        if !self.take(',') {
            return None;
        }
        let date = if self.take('M') {
            let month = self.number(12)?;
            let week = self.take('.').then(|| self.number(5))??;
            let day = self.take('.').then(|| self.number(6))??;
            (month > 0 && week > 0).then_some(Date::Weekday { month, week, day })?
        } else if self.take('J') {
            Date::WithoutLeapDay(self.number(365).filter(|day| *day > 0)?)
        } else {
            Date::WithLeapDay(self.number(365)?)
        };
        let time = if self.take('/') {
            self.duration(167)?
        } else {
            2 * 3600
        };
        Some((date, time))
    }
}

#[cfg(test)]
mod tests {
    use super::{LocalZone, day_text};

    const NEW_YORK: &str = "EST5EDT,M3.2.0,M11.1.0";

    fn shown(zone: &LocalZone, seconds: i64) -> String {
        let at = seconds * 1000;
        format!("{} {}", day_text(zone.day(at)), zone.clock(at))
    }

    #[test]
    fn a_rule_gives_the_offset_of_each_side_of_a_change() {
        let zone = LocalZone::from_rule(NEW_YORK).expect("a rule");
        // 2026-03-08 07:00 UTC and 2026-11-01 06:00 UTC.
        assert_eq!(shown(&zone, 1_772_953_199), "Sun 8 Mar 2026 01:59");
        assert_eq!(shown(&zone, 1_772_953_200), "Sun 8 Mar 2026 03:00");
        assert_eq!(shown(&zone, 1_793_512_799), "Sun 1 Nov 2026 01:59");
        assert_eq!(shown(&zone, 1_793_512_800), "Sun 1 Nov 2026 01:00");
    }

    #[test]
    fn half_hours_and_the_southern_half_of_the_year_work() {
        let kolkata = LocalZone::from_rule("IST-5:30").expect("a rule");
        // 2026-12-28 18:29:59 UTC.
        assert_eq!(shown(&kolkata, 1_798_482_599), "Mon 28 Dec 2026 23:59");
        assert_eq!(shown(&kolkata, 1_798_482_600), "Tue 29 Dec 2026 00:00");
        let sydney = LocalZone::from_rule("AEST-10AEDT,M10.1.0,M4.1.0/3").expect("a rule");
        assert_eq!(sydney.offset_at(1_798_482_600), 11 * 3600);
        assert_eq!(sydney.offset_at(1_782_000_000), 10 * 3600);
        let named = LocalZone::from_rule("<-03>3").expect("a rule");
        assert_eq!(named.offset_at(0), -3 * 3600);
    }

    #[test]
    fn text_that_is_no_rule_is_refused() {
        for text in [
            "",
            "UTC",
            "Europe/Berlin",
            "ES5",
            "EST5EDT,M3.2.0",
            "EST5EDT,M13.2.0,M11.1.0",
            "EST5EDT,M3.2.0,M11.1.0,",
            "EST99",
            "<",
        ] {
            assert_eq!(LocalZone::from_rule(text), None, "{text}");
        }
    }

    /// A zone file with one block of long times, and the rule for later.
    fn file(changes: &[(i64, u8)], offsets: &[i32], footer: &str) -> Vec<u8> {
        let head = |changes: usize, kinds: usize| {
            let mut out = b"TZif2".to_vec();
            out.extend([0; 15]);
            for count in [0, 0, 0, changes, kinds, 4] {
                out.extend(u32::try_from(count).expect("small").to_be_bytes());
            }
            out
        };
        let mut out = head(0, 1);
        out.extend([0; 6]);
        out.extend(b"LMT\0");
        out.extend(head(changes.len(), offsets.len()));
        for (time, _) in changes {
            out.extend(time.to_be_bytes());
        }
        out.extend(changes.iter().map(|(_, kind)| *kind));
        for offset in offsets {
            out.extend(offset.to_be_bytes());
            out.extend([0, 0]);
        }
        out.extend(b"LMT\0");
        out.extend(format!("\n{footer}\n").bytes());
        out
    }

    #[test]
    fn a_zone_file_is_read_with_its_changes_and_its_rule() {
        let bytes = file(
            &[(1_000, 1), (2_000, 2)],
            &[-17_762, -18_000, -14_400],
            NEW_YORK,
        );
        let zone = LocalZone::from_file(&bytes).expect("a zone file");
        assert_eq!(zone.offset_at(999), -17_762);
        assert_eq!(zone.offset_at(1_000), -18_000);
        assert_eq!(zone.offset_at(1_999), -18_000);
        assert_eq!(zone.offset_at(1_772_953_200), -14_400);
        assert_eq!(zone.offset_at(1_772_953_199), -18_000);
        let plain = LocalZone::from_file(&file(&[(1_000, 1)], &[0, 3_600], "")).expect("a file");
        assert_eq!(plain.offset_at(5_000_000_000), 3_600);
    }

    #[test]
    fn a_damaged_zone_file_is_refused_and_never_panics() {
        let bytes = file(&[(1_000, 1), (2_000, 0)], &[0, 3_600], NEW_YORK);
        for length in 0..bytes.len() {
            assert_eq!(LocalZone::from_file(&bytes[..length]), None, "{length}");
        }
        for at in 0..bytes.len() {
            let mut damaged = bytes.clone();
            damaged[at] = 0xff;
            if let Some(zone) = LocalZone::from_file(&damaged) {
                let _ = shown(&zone, 1_798_482_600);
            }
        }
    }
}
