//! Serialize a scoped sign-in from its seed read through durable write-back.

use calternal_fsio::beneath::Folder;
use ring::digest::{Digest, SHA256, digest};
use rustix::fs::OFlags;
use std::fs::{DirBuilder, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::{sync::Arc, time::Duration};
use tokio::sync::{Mutex, OwnedMutexGuard};

use calternal_types::{AccountId, SpaceId};

use crate::protocol::SandboxSpec;
use crate::sandbox::{SandboxError, SandboxResult};

pub(super) struct RunSignIn {
    account: AccountId,
    space: SpaceId,
    program: String,
    file: PathBuf,
    home_credential: (String, String),
    gate: Arc<Mutex<()>>,
}

impl RunSignIn {
    pub(super) fn new(
        account: AccountId,
        space: SpaceId,
        program: String,
        file: PathBuf,
        home_file: &str,
    ) -> SandboxResult<Self> {
        let valid_id = |id: &str| {
            id.len() <= 80
                && id.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
                && id
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        };
        if !program
            .split_once('.')
            .is_some_and(|(plugin, program)| valid_id(plugin) && valid_id(program))
        {
            return Err(SandboxError("Invalid operator sign-in program ID".into()));
        }
        if !file.is_absolute()
            || file.components().any(|part| part == Component::ParentDir)
            || !file
                .to_str()
                .is_some_and(|value| !value.contains(':') && !value.chars().any(char::is_control))
            || !file
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(plain_name)
        {
            return Err(SandboxError("Invalid operator credential file path".into()));
        }
        let (directory, name) = home_file
            .split_once('/')
            .filter(|(directory, name)| plain_name(directory) && plain_name(name))
            .ok_or_else(|| SandboxError("Invalid run-home credential file path".into()))?;
        Ok(Self {
            account,
            space,
            program,
            file,
            home_credential: (directory.into(), name.into()),
            gate: Arc::default(),
        })
    }

    pub(super) async fn stage(
        &self,
        spec: &SandboxSpec,
        program: &str,
        run_directory: &Path,
    ) -> SandboxResult<StagedSignIn> {
        if self.account.as_uuid() != spec.account_id
            || Some(self.space) != spec.space_id
            || self.program != program
            || spec.provider_login
        {
            return Err(SandboxError(
                "This account, space and program cannot use operator sign-in".into(),
            ));
        }
        // Provider CLIs can refresh at any time while a run is alive.
        let gate = tokio::time::timeout(Duration::from_secs(2), self.gate.clone().lock_owned())
            .await
            .map_err(|_| SandboxError("The provider sign-in is in use by another run".into()))?;
        let source = self.file.clone();
        let home_credential = self.home_credential.clone();
        let mount = run_directory.join("credential").join(&home_credential.1);
        tokio::task::spawn_blocking(move || StagedSignIn::new(source, mount, home_credential, gate))
            .await
            .map_err(|_| SandboxError("Cannot stage operator credentials".into()))?
    }
}

const MAX_CREDENTIAL_BYTES: u64 = 1024 * 1024;
fn plain_name(name: &str) -> bool {
    !matches!(name, "" | "." | "..")
        && name.len() <= 200
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
}

/// One provider profile is admitted until its run's refresh is committed.
pub(super) struct StagedSignIn {
    pub(super) mount: PathBuf,
    home_credential: (String, String),
    source: Folder,
    name: String,
    initial: Digest,
    _store_lock: File,
    _gate: OwnedMutexGuard<()>,
}

impl StagedSignIn {
    fn new(
        source: PathBuf,
        mount: PathBuf,
        home_credential: (String, String),
        gate: OwnedMutexGuard<()>,
    ) -> SandboxResult<Self> {
        let stage_error = |_| SandboxError("Cannot stage operator credentials".into());
        let parent = source.parent().expect("validated credential path");
        let store = Folder::open_existing(parent).map_err(stage_error)?;
        let name = source
            .file_name()
            .expect("validated credential name")
            .to_string_lossy()
            .into_owned();
        // Keep a separate stable inode locked across replacements of the credential.
        let lock_path = parent.join(format!("{name}.calternal-lock"));
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32)
            .open(lock_path)
            .map_err(stage_error)?;
        if !private_regular(&lock.metadata().map_err(stage_error)?) {
            return Err(SandboxError(
                "The operator credential lock must be a private regular file".into(),
            ));
        }
        lock.try_lock()
            .map_err(|_| SandboxError("The provider sign-in is in use by another host".into()))?;
        let bytes = read_checked(store.open_file(&name).map_err(stage_error)?, true)
            .map_err(stage_error)?;
        stage_checked(&bytes, &mount).map_err(stage_error)?;
        Ok(Self {
            mount,
            home_credential,
            source: store,
            name,
            initial: digest(&SHA256, &bytes),
            _store_lock: lock,
            _gate: gate,
        })
    }

    /// After the process family exits, import only the fixed credential entry.
    /// Unchanged runs do one bounded read and no flush. A changed credential
    /// also checks the original seed, then syncs the replacement and its parent.
    pub(super) fn persist(self, home: Folder) -> SandboxResult<()> {
        self.persist_inner(home)
            .map_err(|_| SandboxError("Could not save the refreshed provider sign-in".into()))
    }

    fn persist_inner(&self, home: Folder) -> io::Result<()> {
        let file = match home
            .child(&self.home_credential.0, false)
            .and_then(|config| config.open_file(&self.home_credential.1))
        {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            other => other?,
        };
        let bytes = read_checked(file, false)?;
        if digest(&SHA256, &bytes).as_ref() == self.initial.as_ref() {
            return Ok(());
        }
        // A provider interrupted during an in-place write must not replace a seed
        // with a partial file. Treat the credential schema as provider-owned.
        if !serde_json::from_slice::<serde_json::Value>(&bytes).is_ok_and(|value| value.is_object())
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let current = read_checked(self.source.open_file(&self.name)?, true)?;
        if digest(&SHA256, &current).as_ref() != self.initial.as_ref() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        let mut temporary = self.source.create_temp(&format!(
            "{}{}",
            calternal_fsio::TEMP_PREFIX,
            uuid::Uuid::new_v4()
        ))?;
        temporary
            .file()
            .set_permissions(std::fs::Permissions::from_mode(0o600))?;
        temporary.file().write_all(&bytes)?;
        temporary.replace(&self.name)
    }
}

fn private_regular(metadata: &std::fs::Metadata) -> bool {
    metadata.is_file() && metadata.nlink() == 1 && metadata.mode() & 0o077 == 0
}

fn read_checked(file: File, private: bool) -> io::Result<Vec<u8>> {
    read_bounded(check_file(file, private)?)
}

fn check_file(file: File, private: bool) -> io::Result<File> {
    let metadata = file.metadata()?;
    if !metadata.is_file()
        || metadata.nlink() != 1
        || (private && metadata.mode() & 0o077 != 0)
        || metadata.len() > MAX_CREDENTIAL_BYTES
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(file)
}

fn read_bounded(file: File) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(MAX_CREDENTIAL_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_CREDENTIAL_BYTES {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(bytes)
}

fn stage_checked(bytes: &[u8], destination: &Path) -> io::Result<()> {
    DirBuilder::new()
        .mode(0o700)
        .create(destination.parent().expect("private credential directory"))?;
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(destination)?
        .write_all(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credential_staging_uses_the_checked_inode_after_rotation() {
        let root = tempfile::tempdir().unwrap();
        let original = root.path().join("credential.json");
        let replacement = root.path().join("replacement");
        for (path, content) in [
            (&original, "synthetic original"),
            (&replacement, "synthetic replacement"),
        ] {
            std::io::Write::write_all(
                &mut OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(0o600)
                    .open(path)
                    .unwrap(),
                content.as_bytes(),
            )
            .unwrap();
        }
        let file = Folder::open_existing(root.path())
            .unwrap()
            .open_file("credential.json")
            .unwrap();
        let file = check_file(file, true).unwrap();
        std::fs::rename(&replacement, &original).unwrap();
        let staged = root.path().join("private/credential.json");
        stage_checked(&read_bounded(file).unwrap(), &staged).unwrap();
        assert_eq!(
            std::fs::read_to_string(&staged).unwrap(),
            "synthetic original"
        );
        assert_eq!(staged.metadata().unwrap().mode() & 0o777, 0o600);
    }
}
