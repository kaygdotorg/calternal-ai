//! Advance explicit viewer civil dates at a local day boundary.

use std::collections::HashMap;

use calternal_types::Result;
use time::{Date, OffsetDateTime};

use super::Subscription;
use crate::query::Civil;

pub(super) struct Cursor {
    pub(super) context: Civil,
    day: Date,
}

impl Cursor {
    pub(super) async fn new(context: Civil) -> Result<Self> {
        tokio::task::spawn_blocking(move || {
            let day = context.local_day_at(OffsetDateTime::now_utc())?;
            Ok(Self { context, day })
        })
        .await
        .map_err(crate::internal)?
    }
}

pub(super) async fn rollover(subscriptions: &mut HashMap<String, Subscription>) -> bool {
    let contexts: Vec<_> = subscriptions
        .iter_mut()
        .filter_map(|(key, subscription)| match subscription {
            Subscription::Query { civil, .. } | Subscription::Records { civil, .. } => {
                Some((key.clone(), civil.as_ref()?.context.clone()))
            }
            Subscription::RunLog { .. } => None,
        })
        .collect();
    if contexts.is_empty() {
        return false;
    }
    let Ok(days) = tokio::task::spawn_blocking(move || {
        let now = OffsetDateTime::now_utc();
        contexts
            .into_iter()
            .filter_map(|(key, context)| Some((key, context.local_day_at(now).ok()?)))
            .collect::<Vec<_>>()
    })
    .await
    else {
        return false;
    };
    let mut changed = false;
    for (key, day) in days {
        let cursor = match subscriptions.get_mut(&key) {
            Some(Subscription::Query { civil, .. } | Subscription::Records { civil, .. }) => civil,
            _ => continue,
        };
        if let Some(cursor) = cursor
            && day != cursor.day
        {
            cursor.day = day;
            cursor.context.date = day.to_string();
            changed = true;
        }
    }
    changed
}
