//! Stream a run's pipe output and terminate its process family on exit.
use super::*;
use crate::sandbox::OutputEvent;

/// Relay ordered output while retaining a separate terminal status channel.
pub(super) async fn monitor_run(
    run_id: Uuid,
    mut events: mpsc::Receiver<OutputEvent>,
    log: mpsc::Sender<RunEvent>,
    exit: watch::Sender<Option<ExitInfo>>,
    resources: Arc<RunResources>,
    service: std::sync::Weak<RunServiceInner>,
    mut stopping: watch::Receiver<bool>,
) {
    let mut sequence = 0_u64;
    let mut log_open = true;
    let mut info = loop {
        match events.recv().await {
            Some(OutputEvent::Exit(info)) => break info,
            Some(OutputEvent::Data(stream, bytes)) if log_open => {
                let event = RunEvent {
                    sequence: sequence + 1,
                    event: RunEventKind::Data { stream, bytes },
                };
                log_open = send_run_event(&log, &mut stopping, event).await;
                if log_open {
                    sequence += 1;
                }
            }
            Some(OutputEvent::Data(..)) => {}
            None => {
                break ExitInfo {
                    error: Some("sandbox output ended without an exit event".into()),
                    ..ExitInfo::default()
                };
            }
        }
    };
    if !matches!(
        tokio::time::timeout(TERMINATE_LIMIT, resources.sandbox.terminate()).await,
        Ok(Ok(()))
    ) {
        eprintln!("harness run {run_id} process cleanup failed");
    } else if let Err(error) = resources.sandbox.finish_sign_in().await {
        eprintln!("harness run {run_id} sign-in write-back failed");
        info.error = Some(error.0);
    }
    exit.send_replace(Some(info.clone()));
    if let Some(service) = service.upgrade() {
        service.runs.write().await.remove(&run_id);
    }
    let terminal = RunEvent {
        sequence: sequence + 1,
        event: RunEventKind::Exit(info),
    };
    if *stopping.borrow() {
        let _ = log.try_send(terminal);
    } else if log_open {
        let _ = send_run_event(&log, &mut stopping, terminal).await;
    }
    resources.cleanup(run_id).await;
}

async fn send_run_event(
    log: &mpsc::Sender<RunEvent>,
    stopping: &mut watch::Receiver<bool>,
    event: RunEvent,
) -> bool {
    if *stopping.borrow() {
        return false;
    }
    tokio::select! {
        result = log.send(event) => result.is_ok(),
        changed = stopping.changed() => {
            let _ = changed;
            false
        }
    }
}
