//! One nonpolling midnight invalidation timer for each person's live windows.
use crate::clock::Zone;
use jiff::Timestamp;
use tokio::{sync::broadcast, task::JoinHandle};

pub(super) struct Midnight {
    zone: String,
    task: JoinHandle<()>,
}

impl Midnight {
    pub(super) fn start(
        zone: Zone,
        sender: broadcast::Sender<()>,
        mut now: Timestamp,
    ) -> Option<Self> {
        let runtime = tokio::runtime::Handle::try_current().ok()?;
        let name = zone.name().to_owned();
        let task = runtime.spawn(async move {
            while sender.receiver_count() != 0 {
                let Ok(delay) = zone.next_midnight(now) else {
                    return;
                };
                tokio::time::sleep(delay).await;
                now = Timestamp::now();
                if sender.send(()).is_err() {
                    return;
                }
            }
        });
        Some(Self { zone: name, task })
    }

    pub(super) fn tracks(&self, zone: &Zone) -> bool {
        self.zone == zone.name() && !self.task.is_finished()
    }
}

impl Drop for Midnight {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn timer_invalidates_the_window_at_midnight() {
        let (tx, mut rx) = broadcast::channel(1);
        let now = "2026-11-29T23:59:59.999Z".parse().unwrap();
        let _timer = Midnight::start(Zone::utc(), tx, now).unwrap();
        tokio::time::timeout(Duration::from_secs(2), rx.recv())
            .await
            .unwrap()
            .unwrap();
    }
}
