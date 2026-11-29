//! Private, per-person invalidation channels and midnight timers.
use super::{SPACE_CHANNEL_CAPACITY, midnight};
use calternal_types::AccountId;
use std::collections::HashMap;
use tokio::sync::broadcast;

/// Live notification channels for one space, separated by viewer. Channels
/// carry invalidations only. Every outgoing row and record is re-read with
/// the receiving account's authority before it enters a socket frame.
#[derive(Default)]
pub(crate) struct Hub {
    viewers: HashMap<AccountId, broadcast::Sender<()>>,
    midnights: HashMap<AccountId, midnight::Midnight>,
}

impl Hub {
    pub(crate) fn subscribe(
        &mut self,
        account: AccountId,
        zone: crate::clock::Zone,
    ) -> broadcast::Receiver<()> {
        self.viewers
            .retain(|_, sender| sender.receiver_count() != 0);
        self.midnights.retain(|id, _| self.viewers.contains_key(id));
        let receiver = self
            .viewers
            .entry(account)
            .or_insert_with(|| broadcast::channel(SPACE_CHANNEL_CAPACITY).0)
            .subscribe();
        self.arm_midnight(account, zone);
        receiver
    }

    pub(crate) fn arm_midnight(&mut self, account: AccountId, zone: crate::clock::Zone) {
        if self
            .midnights
            .get(&account)
            .is_some_and(|task| task.tracks(&zone))
        {
            return;
        }
        if let Some(sender) = self.viewers.get(&account)
            && sender.receiver_count() != 0
            && let Some(timer) =
                midnight::Midnight::start(zone, sender.clone(), jiff::Timestamp::now())
        {
            self.midnights.insert(account, timer);
        }
    }

    pub(crate) fn has_subscribers(&self) -> bool {
        self.viewers
            .values()
            .any(|sender| sender.receiver_count() != 0)
    }

    // The space lock serializes this nonblocking publication with the commit.
    // A private invalidation is kept out of other accounts' lagged streams.
    pub(crate) fn notify(&mut self, viewer: Option<AccountId>) {
        self.viewers.retain(|account, sender| {
            if viewer.is_none_or(|viewer| viewer == *account) {
                let _ = sender.send(());
            }
            sender.receiver_count() != 0
        });
    }
}
