//! Local directory backend for transcript archiving.
//!
//! Writes the exact same content-addressed `blobs/` and immutable `snapshots/` layout as GCS/S3
//! into a local folder, supporting local preservation past harness TTLs and hermetic tests.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;

use anyhow::{Context, Result};

use super::{validate_key, Backend};
use crate::config::ArchiveTargetCfg;
use crate::util::{expand, now_ms};

pub struct LocalBackend {
    root: PathBuf,
    prefix: String,
}

impl LocalBackend {
    pub fn new(target: &ArchiveTargetCfg) -> Result<Self> {
        let root = expand(target.bucket.trim());
        if root.as_os_str().is_empty() {
            anyhow::bail!("Local archive target {} needs a directory path in `bucket`.", target.name);
        }
        Ok(Self { root, prefix: target.prefix.trim().trim_matches('/').to_string() })
    }
}

impl Backend for LocalBackend {
    fn put_object(&self, key: &str, bytes: &[u8], _content_type: &str, immutable: bool) -> Result<()> {
        validate_key(key)?;
        let dest = self.root.join(key);
        if immutable && dest.exists() {
            return Ok(());
        }
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
        }
        // Write to a sibling temp file, then hard-link into place so partial writes never land
        // and existing immutable objects can never be overwritten.
        let tmp = dest.with_extension(format!("tmp.{}.{}", std::process::id(), now_ms()));
        let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp).with_context(|| format!("creating {}", tmp.display()))?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);

        if immutable {
            match std::fs::hard_link(&tmp, &dest) {
                Ok(()) => {
                    let _ = std::fs::remove_file(&tmp);
                    Ok(())
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    let _ = std::fs::remove_file(&tmp);
                    Ok(())
                }
                // On filesystems without hard links, use atomic O_CREAT|O_EXCL (`create_new`)
                // instead of a replacing `rename`, so concurrent writers can never overwrite.
                Err(_) => {
                    let _ = std::fs::remove_file(&tmp);
                    match OpenOptions::new().write(true).create_new(true).open(&dest) {
                        Ok(mut df) => {
                            if let Err(e) = df.write_all(bytes).and_then(|()| df.sync_all()) {
                                drop(df);
                                let _ = std::fs::remove_file(&dest);
                                return Err(e).with_context(|| format!("writing {}", dest.display()));
                            }
                            Ok(())
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
                        Err(e) => Err(e).with_context(|| format!("creating {}", dest.display())),
                    }
                }
            }
        } else {
            std::fs::rename(&tmp, &dest).with_context(|| format!("renaming to {}", dest.display()))
        }
    }

    fn test_access(&self) -> Result<String> {
        let pfx = if self.prefix.is_empty() { String::new() } else { format!("{}/", self.prefix) };
        let key = format!("{pfx}_probes/probe-{}.json", now_ms());
        self.put_object(&key, br#"{"ok":true}"#, "application/json", true)?;
        let _ = std::fs::remove_file(self.root.join(&key));
        Ok(format!("Writable local archive at {}", self.root.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ArchiveProvider;

    #[test]
    fn writes_immutably_and_rejects_path_traversal() {
        let dir = crate::fixtures::scratch("archive-local-backend");
        let cfg = ArchiveTargetCfg {
            name: "local".into(),
            provider: ArchiveProvider::Local,
            bucket: dir.to_string_lossy().into_owned(),
            prefix: "v1".into(),
            endpoint: None,
            region: None,
            path_style: false,
            auth: None,
            impersonate_service_account: None,
            gcloud_account: None,
            aws_profile: None,
            credentials_file: None,
            project_id: None,
        };
        let backend = LocalBackend::new(&cfg).unwrap();
        backend.put_object("v1/blobs/abc.jsonl.gz", b"first", "application/gzip", true).unwrap();
        backend.put_object("v1/blobs/abc.jsonl.gz", b"second", "application/gzip", true).unwrap();
        assert_eq!(std::fs::read(dir.join("v1/blobs/abc.jsonl.gz")).unwrap(), b"first");
        assert!(backend.put_object("../escape", b"x", "text/plain", true).is_err());
        assert!(backend.test_access().unwrap().contains("Writable"));
    }
}
