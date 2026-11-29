use crate::ClientError;
use eqty_faucet_protocol::{Amount, ProofRequest, SessionCreated};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PendingPayout {
    pub key: Uuid,
    pub amount: Amount,
    pub payout_id: Option<Uuid>,
}

/// Contains a bearer secret. Never log or expose through CLI events.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavedState {
    pub version: u32,
    pub endpoint: String,
    pub session: SessionCreated,
    pub pending_proof: Option<ProofRequest>,
    pub pending_payout: Option<PendingPayout>,
}

pub struct StateStore {
    directory: PathBuf,
    _lock: File,
}

impl StateStore {
    pub fn default_directory() -> Result<PathBuf, ClientError> {
        directories::ProjectDirs::from("me", "EQTY", "eqty-faucet")
            .map(|p| p.data_local_dir().to_path_buf())
            .ok_or(ClientError::Configuration(
                "could not locate user-local application data directory",
            ))
    }

    pub fn open(directory: &Path) -> Result<Self, ClientError> {
        if directory.exists() && fs::symlink_metadata(directory)?.file_type().is_symlink() {
            return Err(ClientError::InsecureState);
        }
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(directory)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if fs::metadata(directory)?.permissions().mode() & 0o077 != 0 {
                return Err(ClientError::InsecureState);
            }
        }
        let path = directory.join("session.lock");
        check_file(&path)?;
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let lock = options.open(path)?;
        lock.try_lock().map_err(|_| ClientError::StateLocked)?;
        Ok(Self {
            directory: directory.to_path_buf(),
            _lock: lock,
        })
    }

    pub fn load(&self) -> Result<Option<SavedState>, ClientError> {
        let path = self.directory.join("session.dat");
        check_file(&path)?;
        let file = match File::open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let mut bytes = Vec::new();
        file.take(1024 * 1024 + 1).read_to_end(&mut bytes)?;
        if bytes.len() > 1024 * 1024 {
            return Err(ClientError::InvalidState);
        }
        let plaintext = unprotect(&bytes)?;
        let state: SavedState =
            serde_json::from_slice(&plaintext).map_err(|_| ClientError::InvalidState)?;
        if state.version != 1 || state.session.resume_token.len() < 32 {
            return Err(ClientError::InvalidState);
        }
        Ok(Some(state))
    }

    pub fn save(&self, state: &SavedState) -> Result<(), ClientError> {
        let path = self.directory.join("session.dat");
        check_file(&path)?;
        let bytes = serde_json::to_vec(state).map_err(|_| ClientError::InvalidState)?;
        let protected = protect(&bytes)?;
        let mut temp = tempfile::NamedTempFile::new_in(&self.directory)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            temp.as_file()
                .set_permissions(fs::Permissions::from_mode(0o600))?;
        }
        temp.write_all(&protected)?;
        temp.as_file().sync_all()?;
        temp.persist(&path).map_err(|e| ClientError::Io(e.error))?;
        #[cfg(unix)]
        File::open(&self.directory)?.sync_all()?;
        Ok(())
    }
}

fn check_file(path: &Path) -> Result<(), ClientError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            if !metadata.is_file() || metadata.file_type().is_symlink() {
                return Err(ClientError::InsecureState);
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if metadata.permissions().mode() & 0o077 != 0 {
                    return Err(ClientError::InsecureState);
                }
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

#[cfg(not(windows))]
fn protect(bytes: &[u8]) -> Result<Vec<u8>, ClientError> {
    Ok(bytes.to_vec())
}
#[cfg(not(windows))]
fn unprotect(bytes: &[u8]) -> Result<Vec<u8>, ClientError> {
    Ok(bytes.to_vec())
}

#[cfg(windows)]
fn protect(bytes: &[u8]) -> Result<Vec<u8>, ClientError> {
    dpapi(bytes, true)
}
#[cfg(windows)]
fn unprotect(bytes: &[u8]) -> Result<Vec<u8>, ClientError> {
    dpapi(bytes, false)
}

#[cfg(windows)]
fn dpapi(bytes: &[u8], encrypt: bool) -> Result<Vec<u8>, ClientError> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    };
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes
            .len()
            .try_into()
            .map_err(|_| ClientError::InvalidState)?,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // SAFETY: buffers live through the call. DPAPI binds encryption to the current
    // Windows user; no machine-wide flag or interactive prompt is used.
    let ok = unsafe {
        if encrypt {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    // SAFETY: a successful DPAPI call allocates cbData bytes, released by LocalFree.
    let result =
        unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec() };
    unsafe {
        LocalFree(output.pbData.cast());
    }
    Ok(result)
}
