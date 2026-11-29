//! Stop a separate host process at the two durable reaction boundaries.
use super::*;
use rusqlite::Connection;
use std::process::{Child, Command};
use std::time::Duration;

const WORKER: &str = r#"
    import { on } from "@calternal/plugin-sdk";
    export const observe = on.change("calternal-chat.chats", async (_, s) => {
        const { rows } = await s.query({ from: "observer.observations" });
        const add = (title, effectKey) => s.write([
            { add: { kind: "observer.observations", fields: { title } } }
        ], { effectKey });
        if (!rows.some(row => row.fields.title === "marker")) await add("marker", "marker");
        await add("audit", "audit");
    });
    export const relay = on.call("observations.relay", async () => null);
"#;

fn ledger(root: &Path, space: SpaceId) -> Connection {
    let db = Connection::open(
        root.join("state")
            .join(space.to_string())
            .join("ledger.sqlite3"),
    )
    .unwrap();
    db.busy_timeout(Duration::from_secs(2)).unwrap();
    db
}

struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        self.0.kill().ok();
        self.0.wait().ok();
    }
}

impl Process {
    fn spawn(f: &Fixture, phase: &str) -> Self {
        Self(
            Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "reaction_restart::reaction_child", "--nocapture"])
                .env("CALTERNAL_TEST_REACTION_PHASE", phase)
                .env("CALTERNAL_TEST_REACTION_ROOT", f._root.path())
                .env("CALTERNAL_TEST_REACTION_OWNER", f.owner.to_string())
                .env("CALTERNAL_TEST_REACTION_SPACE", f.space.to_string())
                .spawn()
                .unwrap(),
        )
    }

    async fn wait_for(&mut self, condition: impl Fn() -> bool) {
        tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                assert!(self.0.try_wait().unwrap().is_none(), "host exited early");
                if condition() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("host reached the test boundary");
    }
}

#[tokio::test]
async fn reaction_child() {
    let Ok(phase) = std::env::var("CALTERNAL_TEST_REACTION_PHASE") else {
        return;
    };
    let root = PathBuf::from(std::env::var_os("CALTERNAL_TEST_REACTION_ROOT").unwrap());
    let owner: AccountId = std::env::var("CALTERNAL_TEST_REACTION_OWNER")
        .unwrap()
        .parse()
        .unwrap();
    let space: SpaceId = std::env::var("CALTERNAL_TEST_REACTION_SPACE")
        .unwrap()
        .parse()
        .unwrap();
    let data = root.clone();
    let host = tokio::task::spawn_blocking(move || {
        let auth = Auth::open(
            &data.join("auth"),
            AuthConfig::new("http://localhost").unwrap(),
        )
        .unwrap();
        let runtime = WorkerRuntime::new(
            program("CALTERNAL_TEST_BWRAP", "bwrap"),
            program("CALTERNAL_TEST_NODE", "node"),
            checkout().join("packages/plugin-sdk"),
        )
        .unwrap();
        Arc::new(
            Host::new(data, auth, 7)
                .unwrap()
                .with_worker_runtime(runtime),
        )
    })
    .await
    .unwrap();

    if phase == "restart" {
        host.start_maintenance();
    } else {
        let call = Call {
            call: "s.write".into(),
            input: json!({"changes":[{"op":"add","kind":"calternal-chat.chats",
                "fields":{"title":"Published once"}}]}),
            idempotency_key: None,
            slot_selection: None,
        };
        if phase == "published" {
            tokio::task::spawn_blocking(move || host.call(owner.into(), space, call))
                .await
                .unwrap()
                .unwrap();
        } else {
            host.trusted_call(owner.into(), space, call).await.unwrap();
        }
        std::fs::write(root.join("crash-ready"), []).unwrap();
    }
    std::future::pending::<()>().await;
}

#[tokio::test]
async fn killed_host_recovers_publication_and_unacknowledged_effects() {
    for phase in ["published", "handled"] {
        let mut f = Fixture::new().await;
        f.install(checkout().join("plugins-v2/calternal-chat"))
            .await
            .unwrap();
        let bundle = tempfile::tempdir().unwrap();
        observer(bundle.path());
        std::fs::write(bundle.path().join("operations.ts"), WORKER).unwrap();
        f.install(bundle.path().into()).await.unwrap();

        let root = f._root.path();
        // Drop the parent host's open space before either child starts.
        let unused = Host::new(root.into(), f.auth.clone(), 7).unwrap();
        drop(std::mem::replace(&mut f.host, Arc::new(unused)));
        if phase == "handled" {
            // Fail only the ack transaction, after the handler has returned.
            ledger(root, f.space)
                .execute_batch(
                    "CREATE TRIGGER withhold_ack BEFORE DELETE ON change_deliveries
                 BEGIN SELECT RAISE(ABORT,'test withheld acknowledgment'); END;",
                )
                .unwrap();
        }
        let count = |table: &str| -> i64 {
            ledger(root, f.space)
                .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                    row.get(0)
                })
                .unwrap()
        };
        let mut child = Process::spawn(&f, phase);
        child.wait_for(|| root.join("crash-ready").is_file()).await;
        assert_eq!(count("change_deliveries"), 1);
        assert_eq!(count("head"), if phase == "handled" { 3 } else { 1 });
        drop(child);

        if phase == "handled" {
            ledger(root, f.space)
                .execute_batch(
                    "DROP TRIGGER withhold_ack;
                     UPDATE change_deliveries SET due=0;
                     UPDATE receipts SET at=0;",
                )
                .unwrap();
        }
        let mut restarted = Process::spawn(&f, "restart");
        restarted.wait_for(|| count("change_deliveries") == 0).await;
        assert_eq!(count("head"), 3, "{phase}");
        assert_eq!(count("change_receipt_pins"), 0, "{phase}");
        drop(restarted);

        let rows = f
            .call(
                f.owner.into(),
                "s.query",
                json!({"from":"observer.observations"}),
                None,
            )
            .await
            .unwrap();
        let mut titles = rows["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["fields"]["title"].as_str().unwrap())
            .collect::<Vec<_>>();
        titles.sort_unstable();
        assert_eq!(titles, ["audit", "marker"], "{phase}");
    }
}
