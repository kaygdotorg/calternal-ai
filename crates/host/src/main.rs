//! Local operator commands and the session-authenticated HTTP transport.
use calternal_auth::{Auth, AuthConfig};
use calternal_host::{Host, WorkerRuntime};
use calternal_machine::sandbox::{Backend, podman::PodmanBackend};
use calternal_types::Error;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

#[path = "main_dev.rs"]
mod dev;

type CliResult<T> = Result<T, Box<dyn std::error::Error>>;

#[tokio::main]
async fn main() -> CliResult<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [command, root, web, sources @ ..] = args.as_slice()
        && matches!(command.as_str(), "dev-serve" | "preview-serve")
    {
        let (sources, port, origin) = if command == "preview-serve" {
            let (sources, origin) = match sources {
                [sources @ .., flag, origin] if flag == "--origin" => {
                    (sources, Some(origin.as_str()))
                }
                _ => (sources, None),
            };
            let (port, sources) = sources.split_last().ok_or("Supply a preview port.")?;
            (sources, Some(port.parse()?), origin)
        } else {
            (sources, None, None)
        };
        return dev::serve(Path::new(root), Path::new(web), sources, port, origin).await;
    }
    let [command, root, origin, rest @ ..] = args.as_slice() else {
        return Err("usage: calternal-host serve ROOT ORIGIN ADDRESS [BUNDLES...] | install ROOT ORIGIN OWNER SPACE DIRECTORY [--official]".into());
    };
    let root = PathBuf::from(root);
    let mut config = AuthConfig::new(origin)?;
    if let Some(proxies) = std::env::var_os("CALTERNAL_TRUSTED_PROXIES") {
        config.set_trusted_proxies(proxies.to_str().ok_or("Invalid trusted proxy setting.")?)?;
    }
    let (host, _) = open_host(root.clone(), &config).await?;
    match (command.as_str(), rest) {
        ("serve", [address, bundles @ ..]) => {
            let host = host.with_plugin_sources(plugin_sources(bundles)?);
            let (host, engine) = attach_runs(host, &root, None).await?;
            let app = calternal_host::browser::router(host, config);
            let listener = tokio::net::TcpListener::bind(address).await?;
            let served = async {
                axum::serve(
                    listener,
                    app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
                )
                .await
            };
            let result = tokio::select! {
                result = served => result,
                () = dev::shutdown() => Ok(()),
            };
            if let Some(engine) = engine {
                engine.cleanup().await?;
            }
            result?;
        }
        ("install", [owner, space, directory, flags @ ..])
            if flags.is_empty() || flags == ["--official"] =>
        {
            let (owner, space, directory, official) = (
                owner.parse()?,
                space.parse()?,
                PathBuf::from(directory),
                !flags.is_empty(),
            );
            tokio::task::spawn_blocking(move || {
                host.install_local(owner, space, &directory, official)
            })
            .await??;
            println!("Installed plugin bundle.");
        }
        _ => return Err("invalid command or arguments".into()),
    }
    Ok(())
}

fn plugin_sources(bundles: &[String]) -> CliResult<Vec<(String, PathBuf)>> {
    bundles
        .iter()
        .map(|bundle| {
            let path = PathBuf::from(bundle);
            let id = path
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or("Use a plugin directory named after its ID.")?
                .to_owned();
            Ok::<_, Box<dyn std::error::Error>>((id, path))
        })
        .collect()
}

async fn open_host(root: PathBuf, config: &AuthConfig) -> CliResult<(Host, Auth)> {
    let auth_dir = root.join("auth");
    let config = config.clone();
    let auth = tokio::task::spawn_blocking(move || Auth::open(&auth_dir, config)).await??;
    let retention =
        std::env::var("CALTERNAL_RECEIPT_RETENTION_DAYS").map_or(Ok(7), |raw| raw.parse())?;
    let host = Host::new(root, auth.clone(), retention)?;
    let configured = [
        "CALTERNAL_WORKER_BWRAP",
        "CALTERNAL_WORKER_NODE",
        "CALTERNAL_WORKER_SDK",
    ]
    .map(std::env::var_os);
    let host = tokio::task::spawn_blocking(move || match configured {
        [None, None, None] => Ok(host),
        [Some(sandbox), Some(node), Some(sdk)] => {
            let runtime = WorkerRuntime::new(sandbox.into(), node.into(), sdk.into())?;
            let runtime = if cfg!(debug_assertions)
                && std::env::var_os("CALTERNAL_TEST_LONG_WORKER_WAIT").as_deref()
                    == Some(std::ffi::OsStr::new("1"))
            {
                runtime.with_fixture_wait()
            } else {
                runtime
            };
            Ok(host.with_worker_runtime(runtime))
        }
        _ => Err(Error::invalid_input(
            "Configure all three worker runtime paths.",
        )),
    })
    .await??;
    Ok((host, auth))
}

struct RunningEngine {
    host: Arc<Host>,
    backend: Arc<PodmanBackend>,
    _lock: calternal_fsio::DataLock,
}

impl RunningEngine {
    async fn cleanup(self) -> CliResult<()> {
        self.host
            .drain_runs()
            .await
            .map_err(|error| error.message)?;
        self.backend.initialize().await?;
        Ok(())
    }
}

async fn attach_runs(
    host: Host,
    root: &Path,
    preview_auth: Option<&Auth>,
) -> CliResult<(Arc<Host>, Option<RunningEngine>)> {
    let host = tokio::task::spawn_blocking(move || {
        host.check_outbox_rollout().map_err(|error| error.message)?;
        Ok::<_, String>(Arc::new(host))
    })
    .await??;
    let [real_image, account, space, program, credential, home_file] = [
        "CALTERNAL_REAL_RUN_IMAGE",
        "CALTERNAL_RUN_SIGN_IN_ACCOUNT",
        "CALTERNAL_RUN_SIGN_IN_SPACE",
        "CALTERNAL_RUN_SIGN_IN_PROGRAM",
        "CALTERNAL_RUN_SIGN_IN_FILE",
        "CALTERNAL_RUN_SIGN_IN_HOME_FILE",
    ]
    .map(std::env::var_os);
    let (image, sign_in) = match (real_image, account, space, program, credential, home_file) {
        (Some(image), None, None, None, None, None) if preview_auth.is_some() => {
            let auth = preview_auth.expect("checked preview auth");
            let image = image
                .into_string()
                .map_err(|_| "Invalid real run image ID.")?;
            if !full_image_id(&image) {
                return Err("Real run images must use a full local image ID.".into());
            }
            let credential = std::env::var_os("CALTERNAL_PREVIEW_SIGN_IN_FILE")
                .ok_or("Configure the preview sign-in file.")?;
            let Some((account, space)) = auth.first_owner_personal_space().await? else {
                host.start_maintenance();
                return Ok((host, None));
            };
            (
                image,
                Some((
                    account,
                    space,
                    "calternal-chat-claude-code.calternal-provider-claude-code".into(),
                    PathBuf::from(credential),
                    ".claude/.credentials.json".into(),
                )),
            )
        }
        (
            Some(image),
            Some(account),
            Some(space),
            Some(program),
            Some(credential),
            Some(home_file),
        ) => {
            let image = image
                .into_string()
                .map_err(|_| "Invalid real run image ID.")?;
            if !full_image_id(&image) {
                return Err("Real run images must use a full local image ID.".into());
            }
            let account = account
                .to_str()
                .ok_or("Invalid run sign-in account.")?
                .parse()?;
            let space = space
                .to_str()
                .ok_or("Invalid run sign-in space.")?
                .parse()?;
            let program = program
                .into_string()
                .map_err(|_| "Invalid run sign-in program.")?;
            (
                image,
                Some((
                    account,
                    space,
                    program,
                    PathBuf::from(credential),
                    home_file
                        .into_string()
                        .map_err(|_| "Invalid run-home credential path.")?,
                )),
            )
        }
        (None, None, None, None, None, None) => match std::env::var("CALTERNAL_RUN_IMAGE") {
            Ok(image) => (image, None),
            Err(std::env::VarError::NotPresent) => {
                host.start_maintenance();
                return Ok((host, None));
            }
            Err(error) => return Err(error.into()),
        },
        _ => {
            return Err(
                "Configure the real run image ID and all five run sign-in settings.".into(),
            );
        }
    };
    let image = if sign_in.is_some() {
        image
    } else {
        let output = tokio::process::Command::new("podman")
            .args(["image", "inspect", "--format", "{{.Id}}", &image])
            .output()
            .await?;
        let id = String::from_utf8(output.stdout)?;
        let id = id.trim();
        if !output.status.success() || !full_image_id(id) {
            return Err("The configured run image must be installed locally.".into());
        }
        id.to_owned()
    };
    let root = root.join("runs");
    let lock_root = root.clone();
    let lock = tokio::task::spawn_blocking(move || calternal_fsio::DataLock::acquire(&lock_root))
        .await??;
    let mut backend = PodmanBackend::new("podman", root, &image);
    if let Some((account, space, program, credential, home_file)) = sign_in {
        backend = backend.with_run_sign_in(account, space, program, credential, &home_file)?;
    }
    if let Some(cidrs) = std::env::var_os("CALTERNAL_RUN_EGRESS_EXCLUDE") {
        backend = backend.with_run_egress_exclusions(
            cidrs
                .to_str()
                .ok_or("Invalid run egress exclusion setting.")?,
        )?;
    }
    let backend = Arc::new(backend);
    backend.initialize().await?;
    let host = host.with_podman_runs(backend.clone(), image);
    host.start_maintenance();
    Ok((
        host.clone(),
        Some(RunningEngine {
            host,
            backend,
            _lock: lock,
        }),
    ))
}

fn full_image_id(image: &str) -> bool {
    let hex = image.strip_prefix("sha256:").unwrap_or(image);
    hex.len() == 64 && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
}
