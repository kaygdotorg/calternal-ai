//! Civil clock validation and the saved zone for a person's scheduled work.
use crate::{internal, space::Space};
use calternal_format::EvalContext;
use calternal_types::{AccountId, Actor, Error, Result};
use jiff::{Timestamp, tz::TimeZone};
use rusqlite::{Connection, params};
use serde::Deserialize;
use std::{collections::BTreeMap, time::Duration};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ClientClock {
    date: String,
    zone: String,
}

#[derive(Clone)]
pub(crate) struct Zone {
    name: String,
    zone: TimeZone,
}

impl Zone {
    pub(crate) fn utc() -> Self {
        Self {
            name: "UTC".into(),
            zone: TimeZone::UTC,
        }
    }

    fn parse(name: &str) -> Result<Self> {
        if name.is_empty()
            || name.len() > 128
            || !name
                .bytes()
                .all(|ch| ch.is_ascii_alphanumeric() || b"/_+-".contains(&ch))
        {
            return Err(Error::invalid_input("Supply an IANA time zone name."));
        }
        let zone = TimeZone::get(name)
            .map_err(|_| Error::invalid_input("Supply a known IANA time zone."))?;
        Ok(Self {
            name: name.into(),
            zone,
        })
    }

    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn next_midnight(&self, now: Timestamp) -> Result<Duration> {
        let zoned = now.to_zoned(self.zone.clone());
        let tomorrow = zoned.date().tomorrow().map_err(internal)?;
        let next = tomorrow
            .at(0, 0, 0, 0)
            .to_zoned(self.zone.clone())
            .map_err(internal)?;
        let millis = next.timestamp().as_millisecond() - now.as_millisecond();
        Ok(Duration::from_millis(millis.max(1) as u64))
    }

    pub(crate) fn civil(&self, now: Timestamp) -> Clock {
        let zoned = now.to_zoned(self.zone.clone());
        Clock {
            today: zoned.date().to_string(),
            now: now.to_string(),
            offset_seconds: zoned.offset().seconds(),
        }
    }
}

pub(crate) struct Clock {
    today: String,
    now: String,
    offset_seconds: i32,
}

impl Clock {
    pub(crate) fn context(&self) -> EvalContext<'_> {
        EvalContext {
            today: Some(&self.today),
            now: Some(&self.now),
            offset_seconds: Some(self.offset_seconds),
            ..EvalContext::default()
        }
    }
}

pub(crate) struct Zones(BTreeMap<AccountId, Zone>);

impl Zones {
    pub(crate) fn open(db: &Connection) -> Result<Self> {
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS person_zones (
                account TEXT PRIMARY KEY, zone TEXT NOT NULL
            );",
        )
        .map_err(internal)?;
        let mut stmt = db
            .prepare("SELECT account,zone FROM person_zones")
            .map_err(internal)?;
        let mut rows = stmt.query([]).map_err(internal)?;
        let mut zones = BTreeMap::new();
        while let Some(row) = rows.next().map_err(internal)? {
            let account = row
                .get::<_, String>(0)
                .map_err(internal)?
                .parse()
                .map_err(internal)?;
            let zone = Zone::parse(&row.get::<_, String>(1).map_err(internal)?)?;
            zones.insert(account, zone);
        }
        Ok(Self(zones))
    }

    pub(crate) fn get(&self, account: AccountId) -> Zone {
        self.0.get(&account).cloned().unwrap_or_else(Zone::utc)
    }

    fn save(&mut self, db: &Connection, account: AccountId, zone: &Zone) -> Result<()> {
        if self
            .0
            .get(&account)
            .is_some_and(|current| current.name == zone.name)
        {
            return Ok(());
        }
        db.execute(
            "INSERT INTO person_zones VALUES(?1,?2) ON CONFLICT(account) DO UPDATE SET zone=excluded.zone",
            params![account.to_string(), zone.name],
        ).map_err(internal)?;
        self.0.insert(account, zone.clone());
        Ok(())
    }
}

impl Space {
    /// Use the submitted civil day on a fresh read. A live refresh keeps
    /// its original zone and projects the current day without saving it again.
    pub(crate) fn civil_clock(
        &mut self,
        actor: &Actor,
        request: Option<&ClientClock>,
        refresh: bool,
    ) -> Result<Clock> {
        let now = Timestamp::now();
        let Some(request) = request else {
            return Ok(self.zones.get(actor.account).civil(now));
        };
        let zone = match self.zones.0.get(&actor.account) {
            Some(zone) if zone.name == request.zone => zone.clone(),
            _ => Zone::parse(&request.zone)?,
        };
        let clock = zone.civil(now);
        if !refresh {
            if request.date != clock.today {
                return Err(Error::invalid_input(
                    "The date must be today in that time zone.",
                ));
            }
            if actor.via.is_none() {
                self.zones.save(&self.db, actor.account, &zone)?;
                self.live.arm_midnight(actor.account, zone);
            }
        }
        Ok(clock)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn midnight_follows_spring_and_autumn_clock_changes() {
        let zone = Zone::parse("America/New_York").unwrap();
        for (now, hours) in [("2026-03-08T05:00:00Z", 23), ("2026-11-01T04:00:00Z", 25)] {
            assert_eq!(
                zone.next_midnight(now.parse().unwrap()).unwrap(),
                Duration::from_secs(hours * 3600)
            );
        }
    }
}
