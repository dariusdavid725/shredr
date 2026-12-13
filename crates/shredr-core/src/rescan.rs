use super::{Stats, entry_stamp, link};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};

#[cfg(windows)]
mod platform {
    use std::path::Path;
    use windows::{
        Win32::{
            Foundation::{HANDLE, WAIT_TIMEOUT},
            Storage::FileSystem::*,
            System::Threading::WaitForSingleObject,
        },
        core::HSTRING,
    };
    pub(super) struct Watch(HANDLE);
    // The notification handle is owned exclusively and may be waited on from any worker.
    unsafe impl Send for Watch {}
    impl Watch {
        pub(super) fn start(dir: &Path) -> Option<Self> {
            let root = dir.ancestors().last()?;
            if unsafe { GetDriveTypeW(&HSTRING::from(root.as_os_str())) } != 3 {
                return None;
            }
            let flags = FILE_NOTIFY_CHANGE_FILE_NAME
                | FILE_NOTIFY_CHANGE_DIR_NAME
                | FILE_NOTIFY_CHANGE_ATTRIBUTES
                | FILE_NOTIFY_CHANGE_SIZE
                | FILE_NOTIFY_CHANGE_LAST_WRITE
                | FILE_NOTIFY_CHANGE_CREATION
                | FILE_NOTIFY_CHANGE_SECURITY;
            unsafe { FindFirstChangeNotificationW(&HSTRING::from(dir.as_os_str()), true, flags) }
                .ok()
                .map(Self)
        }
        // Never reset a signal. A coalesced event, overflow or invalid handle invalidates the entire subtree.
        pub(super) fn quiet(&self) -> bool {
            unsafe { WaitForSingleObject(self.0, 0) == WAIT_TIMEOUT }
        }
    }
    impl Drop for Watch {
        fn drop(&mut self) {
            unsafe {
                let _ = FindCloseChangeNotification(self.0);
            }
        }
    }
}
#[cfg(not(windows))]
mod platform {
    pub(super) struct Watch;
    impl Watch {
        pub(super) fn start(_: &std::path::Path) -> Option<Self> {
            None
        }
        pub(super) fn quiet(&self) -> bool {
            false
        }
    }
}
use platform::Watch;

struct Entry {
    watch: Watch,
    since: Instant,
    last_used: Instant,
    root_stamp: u64,
    stats: Stats,
    depth: usize,
}

/// Process-local cache. No serialized measurement can enter this map.
#[derive(Default)]
pub struct ScanCache(Mutex<HashMap<PathBuf, Entry>>);
const CAPACITY: usize = 128;
const TTL: Duration = Duration::from_secs(120);
impl Entry {
    fn valid(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.since) < TTL && self.watch.quiet()
    }
}
impl ScanCache {
    pub(super) fn finish_scan(&self, start: Instant) {
        let now = Instant::now();
        self.0
            .lock()
            .unwrap()
            .retain(|_, entry| entry.last_used >= start && entry.valid(now));
    }
    pub fn clear(&self) {
        self.0.lock().unwrap().clear()
    }
    pub(super) fn measure(
        &self,
        dir: &Path,
        depth: usize,
        measure: impl FnOnce() -> Stats,
    ) -> (Stats, bool) {
        let stamp = || {
            fs::symlink_metadata(dir)
                .ok()
                .filter(|m| m.is_dir() && !link(m))
                .and_then(|m| entry_stamp(dir, &m).ok())
        };
        let Some(initial) = stamp() else {
            return (measure(), false);
        };
        {
            let mut entries = self.0.lock().unwrap();
            if let Some(entry) = entries.get_mut(dir)
                && entry.depth == depth
                && entry.root_stamp == initial
                && entry.valid(Instant::now())
            {
                entry.last_used = Instant::now();
                return (entry.stats.clone(), true);
            }
            entries.remove(dir);
        }
        let watch = Watch::start(dir);
        let stats = measure();
        if let Some(watch) = watch
            && !stats.shared
            && !stats.incomplete
            && !stats.repository
            && stamp() == Some(initial)
            && watch.quiet()
        {
            let mut entries = self.0.lock().unwrap();
            let now = Instant::now();
            if entries.len() >= CAPACITY {
                entries.retain(|_, entry| entry.valid(now));
                if entries.len() >= CAPACITY
                    && let Some(lru) = entries
                        .iter()
                        .min_by_key(|(_, entry)| entry.last_used)
                        .map(|(key, _)| key.clone())
                {
                    entries.remove(&lru);
                }
            }
            entries.insert(
                dir.into(),
                Entry {
                    watch,
                    since: now,
                    last_used: now,
                    root_stamp: initial,
                    stats: stats.clone(),
                    depth,
                },
            );
        }
        (stats, false)
    }
}
#[cfg(all(test, windows))]
mod tests {
    use super::*;
    #[test]
    fn ttl_is_independent_of_hits_and_expiry_releases_the_watch() {
        let dir = tempfile::tempdir().unwrap();
        let cache = ScanCache::default();
        cache.measure(dir.path(), 0, Stats::default);
        let mut entries = cache.0.lock().unwrap();
        let entry = entries.get_mut(dir.path()).unwrap();
        let start = entry.since;
        entry.last_used = start + TTL - Duration::from_secs(1);
        assert!(entry.valid(entry.last_used));
        assert!(!entry.valid(start + TTL));
        entry.since = Instant::now() - TTL;
        drop(entries);
        cache.finish_scan(start);
        assert!(cache.0.lock().unwrap().is_empty());
        dir.close().unwrap();
    }
}
