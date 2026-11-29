//! Loopback-only operator entry point for the disposable development preview.
use super::{CliResult, attach_runs, open_host};
use calternal_auth::AuthConfig;
use std::{
    net::SocketAddr,
    path::{Path, PathBuf},
};
use tokio::net::TcpListener;
use tower_http::services::{ServeDir, ServeFile};

/// Start a loopback preview using its localhost origin or one exact HTTPS origin
/// for the browser router and passkey verifier.
pub(super) async fn serve(
    root: &Path,
    web: &Path,
    bundles: &[String],
    port: Option<u16>,
    origin: Option<&str>,
) -> CliResult<()> {
    if bundles.is_empty() {
        return Err("Supply at least one local plugin bundle directory.".into());
    }
    let plugins = bundles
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
        .collect::<CliResult<Vec<_>>>()?;
    let root = tokio::fs::canonicalize(root).await?;
    let web = tokio::fs::canonicalize(web).await?;
    if root.starts_with(&web)
        || web.starts_with(&root)
        || (port.is_none()
            && tokio::fs::read_dir(&root)
                .await?
                .next_entry()
                .await?
                .is_some())
    {
        return Err(
            "Use a separate data directory. A disposable preview requires an empty directory."
                .into(),
        );
    }
    // Keep the kernel-selected listener open from allocation through serving.
    if matches!(port, Some(0 | 4313)) {
        return Err("Choose a fixed preview port other than 4313.".into());
    }
    let listener = loop {
        let listener = TcpListener::bind(("127.0.0.1", port.unwrap_or_default())).await?;
        if listener.local_addr()?.port() != 4313 {
            break listener;
        }
    };
    let config = preview_auth(origin, listener.local_addr()?.port())?;
    let origin = config.origin_header();
    let (host, auth) = open_host(root.clone(), &config).await?;
    let host = host.with_development_plugins(plugins);
    let (host, engine) = attach_runs(host, &root).await?;
    let setup_path = root.join("first-owner-code");
    if let Some(code) = auth.first_owner_token().await? {
        let private = setup_path.clone();
        tokio::task::spawn_blocking(move || write_code(private, code)).await??;
    } else {
        match tokio::fs::remove_file(&setup_path).await {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }

    let app = calternal_host::browser::router(host, config)
        .route_service("/host", ServeFile::new(web.join("index.html")))
        .fallback_service(ServeDir::new(web));
    println!("Development host {origin}/host");
    println!("First-owner code file {}", setup_path.display());
    let served = async {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
    };
    tokio::select! {
        result = served => result?,
        () = shutdown() => {},
    }
    if let Some(engine) = engine {
        engine.cleanup().await?;
    }
    Ok(())
}

fn preview_auth(origin: Option<&str>, port: u16) -> CliResult<AuthConfig> {
    let Some(origin) = origin else {
        return Ok(AuthConfig::new(&format!("http://localhost:{port}"))?);
    };
    const HTTPS_ORIGIN: &str = "https://chat-preview.calternal.cloud";
    let config = AuthConfig::new(origin)?;
    if config.origin.port() == Some(0)
        || config.origin.scheme() != "https"
        || config.rp_id != "chat-preview.calternal.cloud"
        || (origin != config.origin_header() && origin != format!("{HTTPS_ORIGIN}:443"))
    {
        return Err("Use --origin https://chat-preview.calternal.cloud[:PORT].".into());
    }
    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::preview_auth;

    #[test]
    fn preview_has_one_exact_browser_origin() {
        let local = preview_auth(None, 24317).unwrap();
        assert_eq!(local.origin_header(), "http://localhost:24317");
        assert_eq!(local.rp_id, "localhost");
        for (input, expected) in [
            (
                "https://chat-preview.calternal.cloud",
                "https://chat-preview.calternal.cloud",
            ),
            (
                "https://chat-preview.calternal.cloud:443",
                "https://chat-preview.calternal.cloud",
            ),
            (
                "https://chat-preview.calternal.cloud:8443",
                "https://chat-preview.calternal.cloud:8443",
            ),
        ] {
            let config = preview_auth(Some(input), 24319).unwrap();
            assert_eq!(config.origin_header(), expected);
            assert_eq!(config.rp_id, "chat-preview.calternal.cloud");
        }
        for invalid in [
            "http://localhost:24319",
            "https://other.calternal.cloud",
            "https://chat-preview.calternal.cloud:0",
            "https://chat-preview.calternal.cloud/",
            "https://chat-preview.calternal.cloud?x",
            "https://*.calternal.cloud",
        ] {
            assert!(preview_auth(Some(invalid), 24319).is_err(), "{invalid}");
        }
    }
}

fn write_code(path: PathBuf, code: String) -> std::io::Result<()> {
    calternal_fsio::write_atomic_mode(&path, code.as_bytes(), 0o600)
}

async fn shutdown() {
    #[cfg(unix)]
    if let Ok(mut term) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
    {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {},
            _ = term.recv() => {},
        }
        return;
    }
    let _ = tokio::signal::ctrl_c().await;
}
