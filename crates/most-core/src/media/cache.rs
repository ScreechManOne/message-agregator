//! Disk cache of downloaded media: one file per (media, variant), oldest evicted first.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::SystemTime;

/// How many stores happen between two eviction scans.
const PRUNE_EVERY: u32 = 32;

/// Folder with downloaded media files.
#[derive(Debug)]
pub struct MediaCache {
    dir: PathBuf,
    max_bytes: u64,
    stores: AtomicU32,
}

impl MediaCache {
    /// Cache in `dir` that keeps about `max_bytes` on disk.
    pub fn new(dir: impl Into<PathBuf>, max_bytes: u64) -> Self {
        Self {
            dir: dir.into(),
            max_bytes,
            stores: AtomicU32::new(0),
        }
    }

    /// The folder of the cache.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// File name for a media id and a variant tag (`orig`, `t320x240`) with an extension.
    ///
    /// Ids are Matrix content URIs (`mxc://server/id`) and are kept readable; anything else
    /// (long encrypted-source JSON, odd characters) is replaced by a 64-bit FNV-1a hash.
    pub fn file_name(media_id: &str, variant: &str, ext: &str) -> String {
        let readable: String = media_id
            .strip_prefix("mxc://")
            .unwrap_or("")
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let stem = if !readable.is_empty() && readable.len() <= 96 && !media_id.starts_with("enc:")
        {
            readable
        } else {
            format!("h{:016x}", fnv1a(media_id.as_bytes()))
        };
        format!("{stem}.{variant}.{ext}")
    }

    /// Path of a cached file, when it exists.
    pub fn lookup(&self, name: &str) -> Option<PathBuf> {
        let path = self.dir.join(name);
        path.is_file().then_some(path)
    }

    /// Saves bytes under `name` (written to a temporary file first, so a reader never sees a
    /// half-written file) and returns the path.
    pub fn store(&self, name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
        fs::create_dir_all(&self.dir)?;
        let path = self.dir.join(name);
        let tmp = self.dir.join(format!("{name}.part"));
        fs::write(&tmp, bytes)?;
        fs::rename(&tmp, &path)?;
        if self.stores.fetch_add(1, Ordering::Relaxed) % PRUNE_EVERY == PRUNE_EVERY - 1 {
            let _ = self.prune();
        }
        Ok(path)
    }

    /// Deletes the oldest files until the cache fits `max_bytes`. Returns the freed bytes.
    pub fn prune(&self) -> io::Result<u64> {
        let mut files: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
        for entry in fs::read_dir(&self.dir)? {
            let entry = entry?;
            let meta = entry.metadata()?;
            if meta.is_file() {
                let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                files.push((modified, meta.len(), entry.path()));
            }
        }
        let mut total: u64 = files.iter().map(|f| f.1).sum();
        files.sort_by_key(|f| f.0);
        let mut freed = 0;
        for (_, len, path) in files {
            if total <= self.max_bytes {
                break;
            }
            if fs::remove_file(&path).is_ok() {
                total -= len;
                freed += len;
            }
        }
        Ok(freed)
    }
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, b| {
        (hash ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_safe_and_stable() {
        let a = MediaCache::file_name("mxc://example.org/AbC-1_x", "orig", "jpg");
        assert_eq!(a, "example_org_AbC-1_x.orig.jpg");
        let enc = MediaCache::file_name("enc:{\"url\":\"mxc://e/x\"}", "orig", "bin");
        assert!(enc.starts_with('h') && !enc.contains(['{', '/', ':']));
        assert_eq!(
            enc,
            MediaCache::file_name("enc:{\"url\":\"mxc://e/x\"}", "orig", "bin")
        );
        let other = MediaCache::file_name("enc:{\"url\":\"mxc://e/y\"}", "orig", "bin");
        assert_ne!(enc, other);
        assert!(!MediaCache::file_name("../../etc/passwd", "orig", "bin").contains('/'));
    }

    #[test]
    fn store_lookup_and_prune() {
        let dir = tempfile::tempdir().unwrap();
        let cache = MediaCache::new(dir.path().join("media"), 10);
        assert!(cache.lookup("a.bin").is_none());
        let a = cache.store("a.bin", &[1; 8]).unwrap();
        assert_eq!(cache.lookup("a.bin"), Some(a.clone()));
        std::thread::sleep(std::time::Duration::from_millis(30));
        cache.store("b.bin", &[2; 8]).unwrap();
        // 16 bytes with a limit of 10: the older file goes.
        assert_eq!(cache.prune().unwrap(), 8);
        assert!(cache.lookup("a.bin").is_none());
        assert!(cache.lookup("b.bin").is_some());
        assert!(!dir.path().join("media/b.bin.part").exists());
    }
}
