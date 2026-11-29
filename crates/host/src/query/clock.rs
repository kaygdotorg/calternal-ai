//! Civil context shared by query and detail evaluation.

use calternal_types::{Error, Result};
use serde::{Deserialize, Serialize};
use time::{
    Date, OffsetDateTime, UtcOffset, format_description::well_known::Rfc3339,
    macros::format_description,
};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Civil {
    pub(crate) date: String,
    pub(crate) zone: String,
}

impl Civil {
    fn offset_at(&self, now: OffsetDateTime) -> Result<UtcOffset> {
        calternal_core::time_zone::offset_seconds(&self.zone, now.unix_timestamp())
            .and_then(|offset| UtcOffset::from_whole_seconds(offset).ok())
            .ok_or_else(|| Error::invalid_input("Supply a known IANA time zone."))
    }

    pub(crate) fn local_day_at(&self, now: OffsetDateTime) -> Result<Date> {
        Ok(now.to_offset(self.offset_at(now)?).date())
    }
}

pub(super) struct Clock {
    pub(super) today: String,
    pub(super) now: String,
    pub(super) offset: i32,
}

impl Clock {
    pub(super) fn new(civil: Option<&Civil>) -> Result<Self> {
        Self::at(civil, OffsetDateTime::now_utc())
    }

    fn at(civil: Option<&Civil>, now: OffsetDateTime) -> Result<Self> {
        let (today, offset) = match civil {
            Some(civil) => {
                let date = Date::parse(&civil.date, format_description!("[year]-[month]-[day]"))
                    .ok()
                    .filter(|date| date.to_string() == civil.date)
                    .ok_or_else(|| {
                        Error::invalid_input("Supply a civil date in YYYY-MM-DD form.")
                    })?;
                (date, civil.offset_at(now)?)
            }
            None => (now.date(), UtcOffset::UTC),
        };
        Ok(Self {
            today: today.to_string(),
            now: now.format(&Rfc3339).map_err(crate::internal)?,
            offset: offset.whole_seconds(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    #[test]
    fn civil_day_rolls_over_in_the_declared_zone() {
        let civil = Civil {
            date: "2026-11-29".into(),
            zone: "America/New_York".into(),
        };
        let before = datetime!(2026-11-30 04:59 UTC);
        let after = datetime!(2026-11-30 05:00 UTC);
        assert_eq!(
            civil.local_day_at(before).unwrap().to_string(),
            "2026-11-29"
        );
        assert_eq!(civil.local_day_at(after).unwrap().to_string(), "2026-11-30");
        let clock = Clock::at(Some(&civil), before).unwrap();
        assert_eq!(
            (clock.today.as_str(), clock.offset),
            ("2026-11-29", -18_000)
        );
    }
}
