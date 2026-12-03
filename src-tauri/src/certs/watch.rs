use super::{FAILED, base_directory, store};
use crate::ui_error::ui_err;
use notify::{
    EventKind, RecommendedWatcher, RecursiveMode, Watcher,
    event::{Event, ModifyKind},
};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, State, async_runtime::spawn_blocking};

const INTERVAL: Duration = Duration::from_millis(500);
/// Request folders that get their own (non-recursive) watch, matching the overview limit.
const MAX_WATCHED_FOLDERS: usize = 500;

#[derive(Clone, Default)]
pub struct CertState(Arc<Latest<StoreWatcher>>);

/// Holds the value of the most recent request. Each request takes a generation first;
/// a slow request that finishes after a newer one has started is discarded.
struct Latest<T> {
    slot: Mutex<Option<T>>,
    generation: AtomicU64,
}

impl<T> Default for Latest<T> {
    fn default() -> Self {
        Self {
            slot: Mutex::new(None),
            generation: AtomicU64::new(0),
        }
    }
}

impl<T> Latest<T> {
    fn begin(&self) -> u64 {
        self.generation.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// Installs `value` if `generation` is still the newest and calls `installed` on it.
    /// Returns what the caller must drop outside the lock: the previous value, or the
    /// rejected `value` of a stale request.
    fn finish(
        &self,
        generation: u64,
        value: Option<T>,
        installed: impl FnOnce(&T),
    ) -> Result<Option<T>, String> {
        let mut slot = self.slot.lock().map_err(|_| FAILED)?;
        if self.generation.load(Ordering::SeqCst) != generation {
            return Ok(value);
        }
        let previous = std::mem::replace(&mut *slot, value);
        if let Some(current) = &*slot {
            installed(current);
        }
        Ok(previous)
    }
}

#[derive(Default)]
struct Throttle {
    pending: bool,
    next_emit: Option<Instant>,
}

impl Throttle {
    fn delay(&self, now: Instant) -> Option<Duration> {
        self.pending.then(|| {
            self.next_emit
                .map_or(Duration::ZERO, |next| next.saturating_duration_since(now))
        })
    }

    fn emitted(&mut self, now: Instant) {
        self.next_emit = Some(now + INTERVAL);
    }
}

/// What the next throttled run has to bring up to date besides the event.
#[derive(Default)]
struct Resync {
    /// The set of request folders may have changed.
    folders: bool,
    /// Created or renamed folders whose watch is renewed (a recreated folder is a new one).
    touched: BTreeSet<PathBuf>,
}

#[derive(Default)]
struct Signal {
    active: bool,
    stopped: bool,
    throttle: Throttle,
    resync: Resync,
}

#[derive(Default)]
struct Wake {
    signal: Mutex<Signal>,
    changed: Condvar,
}

impl Wake {
    fn update(&self, update: impl FnOnce(&mut Signal)) {
        if let Ok(mut signal) = self.signal.lock() {
            update(&mut signal);
            self.changed.notify_one();
        }
    }

    fn run(&self, mut emit: impl FnMut(Resync)) {
        let Ok(mut signal) = self.signal.lock() else {
            return;
        };
        while !signal.stopped {
            let now = Instant::now();
            let delay = if signal.active {
                signal.throttle.delay(now)
            } else {
                None
            };
            let next = match delay {
                Some(delay) if delay.is_zero() => {
                    signal.throttle.pending = false;
                    let resync = std::mem::take(&mut signal.resync);
                    drop(signal);
                    emit(resync);
                    let Ok(mut resumed) = self.signal.lock() else {
                        return;
                    };
                    resumed.throttle.emitted(Instant::now());
                    Ok(resumed)
                }
                Some(delay) => self
                    .changed
                    .wait_timeout(signal, delay)
                    .map(|(signal, _)| signal)
                    .map_err(|_| ()),
                None => self.changed.wait(signal).map_err(|_| ()),
            };
            let Ok(resumed) = next else { return };
            signal = resumed;
        }
    }
}

/// Paths of the base folder as given and as resolved, for matching event paths.
struct Base(Vec<PathBuf>);

impl Base {
    fn new(path: &Path) -> Self {
        let mut paths = vec![path.to_path_buf()];
        if let Ok(resolved) = path.canonicalize()
            && resolved != path
        {
            paths.push(resolved);
        }
        Self(paths)
    }

    /// Events for the base folder, its entries and the files of request folders; deeper
    /// levels do not change the overview.
    fn relevant(&self, event: &Event) -> bool {
        event.need_rescan()
            || event.paths.iter().any(|path| {
                self.0.iter().any(|base| {
                    path.strip_prefix(base)
                        .is_ok_and(|rest| rest.components().count() <= 2)
                })
            })
    }

    fn is_child(&self, path: &Path) -> bool {
        path.parent()
            .is_some_and(|parent| self.0.iter().any(|base| base == parent))
    }

    /// Records the resync work an event in the watched folders implies.
    fn note(&self, event: &Event, resync: &mut Resync) {
        if event.need_rescan() {
            resync.folders = true;
            return;
        }
        let renews = matches!(
            event.kind,
            EventKind::Create(_) | EventKind::Modify(ModifyKind::Name(_)) | EventKind::Any
        );
        if !renews && !matches!(event.kind, EventKind::Remove(_)) {
            return;
        }
        for path in event.paths.iter().filter(|path| self.is_child(path)) {
            resync.folders = true;
            if renews && resync.touched.len() < MAX_WATCHED_FOLDERS {
                resync.touched.insert(path.clone());
            }
        }
    }
}

/// Adds and removes the watches of single folders.
trait FolderWatch {
    fn add(&mut self, path: &Path) -> bool;
    fn remove(&mut self, path: &Path);
}

impl FolderWatch for RecommendedWatcher {
    fn add(&mut self, path: &Path) -> bool {
        self.watch(path, RecursiveMode::NonRecursive).is_ok()
    }

    fn remove(&mut self, path: &Path) {
        let _ = self.unwatch(path);
    }
}

/// The request folders that currently have a watch.
#[derive(Default)]
struct Folders(BTreeSet<PathBuf>);

impl Folders {
    /// Watches the first [`MAX_WATCHED_FOLDERS`] direct subfolders of `base` (no symlinks),
    /// drops watches of folders that are gone and renews those in `touched`.
    fn sync(&mut self, watcher: &mut impl FolderWatch, base: &Path, touched: &BTreeSet<PathBuf>) {
        let Ok((folders, _)) = store::subfolders(base) else {
            return;
        };
        let wanted: BTreeSet<_> = folders.into_iter().take(MAX_WATCHED_FOLDERS).collect();
        let (keep, stale): (BTreeSet<_>, BTreeSet<_>) = std::mem::take(&mut self.0)
            .into_iter()
            .partition(|path| wanted.contains(path) && !touched.contains(path));
        for path in &stale {
            watcher.remove(path);
        }
        self.0 = keep;
        for path in wanted {
            if !self.0.contains(&path) && watcher.add(&path) {
                self.0.insert(path);
            }
        }
    }
}

/// Linux: the base folder and each request folder get their own non-recursive watch, so deep
/// trees below request folders cost nothing. Windows: one recursive watch on the base folder;
/// open handles on subfolders would block renaming or moving the base folder.
const PER_FOLDER_WATCHES: bool = cfg!(not(windows));

/// The notify watcher of one base folder and its folder watches.
struct StoreWatch {
    watcher: RecommendedWatcher,
    folders: Folders,
    path: PathBuf,
}

impl StoreWatch {
    fn start(path: PathBuf, wake: Arc<Wake>) -> Result<Self, String> {
        let base = Base::new(&path);
        let mut reported_error = false;
        let mut watcher =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| match &event {
                Ok(event) if base.relevant(event) => wake.update(|signal| {
                    base.note(event, &mut signal.resync);
                    signal.throttle.pending = true;
                }),
                Ok(_) => {}
                // Report the first error; a later sync restores lost folder watches.
                Err(_) if !std::mem::replace(&mut reported_error, true) => {
                    wake.update(|signal| {
                        signal.resync.folders = true;
                        signal.throttle.pending = true;
                    });
                }
                Err(_) => {}
            })
            .map_err(watch_error)?;
        let mode = if PER_FOLDER_WATCHES {
            RecursiveMode::NonRecursive
        } else {
            RecursiveMode::Recursive
        };
        watcher.watch(&path, mode).map_err(watch_error)?;
        let mut watch = Self {
            watcher,
            folders: Folders::default(),
            path,
        };
        watch.resync(&Resync {
            folders: true,
            touched: BTreeSet::new(),
        });
        Ok(watch)
    }

    fn resync(&mut self, resync: &Resync) {
        if PER_FOLDER_WATCHES && resync.folders {
            self.folders
                .sync(&mut self.watcher, &self.path, &resync.touched);
        }
    }
}

struct StoreWatcher {
    wake: Arc<Wake>,
    worker: Option<JoinHandle<()>>,
}

impl StoreWatcher {
    fn start(app: AppHandle, path: PathBuf, base_dir: String) -> Result<Self, String> {
        let wake = Arc::new(Wake::default());
        let mut watch = StoreWatch::start(path, Arc::clone(&wake))?;
        let worker_wake = Arc::clone(&wake);
        // The worker owns the watcher; stopping the worker drops all watches.
        let worker = thread::Builder::new()
            .name("cert-store-watch".into())
            .spawn(move || {
                worker_wake.run(|resync| {
                    watch.resync(&resync);
                    let _ = app.emit("cert-store-changed", &base_dir);
                });
            })
            .map_err(super::file_error)?;
        Ok(Self {
            wake,
            worker: Some(worker),
        })
    }
}

impl Drop for StoreWatcher {
    fn drop(&mut self) {
        self.wake.update(|signal| signal.stopped = true);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn watch_error(error: notify::Error) -> String {
    ui_err("CERT_FAILED")
        .detail(format!("{:?}", error.kind))
        .into()
}

#[tauri::command]
pub async fn cert_store_watch(
    app: AppHandle,
    state: State<'_, CertState>,
    base_dir: String,
) -> Result<(), String> {
    let state = state.inner().clone();
    let generation = state.0.begin();
    spawn_blocking(move || {
        let started =
            base_directory(&base_dir).and_then(|path| StoreWatcher::start(app, path, base_dir));
        let (watcher, result) = match started {
            Ok(watcher) => (Some(watcher), Ok(())),
            // A failed newest request still ends the previous watch.
            Err(error) => (None, Err(error)),
        };
        // The previous or rejected watcher stops and joins here, outside the state lock.
        let finished = state.0.finish(generation, watcher, |current| {
            current.wake.update(|signal| signal.active = true);
        })?;
        drop(finished);
        result
    })
    .await
    .map_err(|_| FAILED)?
}

#[tauri::command]
pub async fn cert_store_unwatch(state: State<'_, CertState>) -> Result<(), String> {
    let state = state.inner().clone();
    let generation = state.0.begin();
    // Drop and join outside the state mutex and off the async runtime.
    spawn_blocking(move || state.0.finish(generation, None, |_| {}).map(drop))
        .await
        .map_err(|_| FAILED)?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn throttles_bursts_and_preserves_a_trailing_emit() {
        let start = Instant::now();
        let mut throttle = Throttle::default();
        assert_eq!(throttle.delay(start), None);
        throttle.pending = true;
        assert_eq!(throttle.delay(start), Some(Duration::ZERO));
        throttle.pending = false;
        throttle.emitted(start);
        assert_eq!(throttle.delay(start + INTERVAL), None);
        throttle.pending = true;
        for elapsed in [1, 200, 499] {
            let elapsed = Duration::from_millis(elapsed);
            assert_eq!(throttle.delay(start + elapsed), Some(INTERVAL - elapsed));
        }
        assert_eq!(throttle.delay(start + INTERVAL), Some(Duration::ZERO));
        throttle.pending = false;
        throttle.emitted(start + INTERVAL);
        assert_eq!(throttle.delay(start + INTERVAL * 2), None);
    }

    #[test]
    fn only_the_newest_request_installs_its_watcher() {
        let latest = Latest::<u32>::default();
        let mut activated = Vec::new();
        // A slow watch is overtaken by a newer one: the newer one wins.
        let slow = latest.begin();
        let fast = latest.begin();
        assert_eq!(
            latest.finish(fast, Some(2), |v| activated.push(*v)),
            Ok(None)
        );
        assert_eq!(
            latest.finish(slow, Some(1), |v| activated.push(*v)),
            Ok(Some(1))
        );
        assert_eq!(*latest.slot.lock().unwrap(), Some(2));
        // Unwatch while a watch is still starting: the late watcher is discarded.
        let watch = latest.begin();
        let unwatch = latest.begin();
        assert_eq!(latest.finish(unwatch, None, |_| {}), Ok(Some(2)));
        assert_eq!(
            latest.finish(watch, Some(3), |v| activated.push(*v)),
            Ok(Some(3))
        );
        assert_eq!(*latest.slot.lock().unwrap(), None);
        // An unwatch overtaken by a newer watch does not remove it.
        let unwatch = latest.begin();
        let watch = latest.begin();
        assert_eq!(
            latest.finish(watch, Some(4), |v| activated.push(*v)),
            Ok(None)
        );
        assert_eq!(latest.finish(unwatch, None, |_| {}), Ok(None));
        assert_eq!(*latest.slot.lock().unwrap(), Some(4));
        assert_eq!(activated, [2, 4]);
    }

    #[derive(Default)]
    struct Recorder {
        added: Vec<PathBuf>,
        removed: Vec<PathBuf>,
    }

    impl FolderWatch for Recorder {
        fn add(&mut self, path: &Path) -> bool {
            self.added.push(path.to_path_buf());
            true
        }

        fn remove(&mut self, path: &Path) {
            self.removed.push(path.to_path_buf());
        }
    }

    #[test]
    fn syncs_direct_subfolder_watches() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        for name in ["a", "b"] {
            std::fs::create_dir(base.join(name)).unwrap();
        }
        std::fs::create_dir(base.join("a").join("nested")).unwrap();
        std::fs::write(base.join("file.txt"), b"").unwrap();
        let mut folders = Folders::default();
        let mut recorder = Recorder::default();
        folders.sync(&mut recorder, base, &BTreeSet::new());
        assert_eq!(recorder.added, [base.join("a"), base.join("b")]);

        std::fs::remove_dir(base.join("b")).unwrap();
        std::fs::create_dir(base.join("c")).unwrap();
        let mut recorder = Recorder::default();
        folders.sync(&mut recorder, base, &BTreeSet::from([base.join("a")]));
        assert_eq!(recorder.removed, [base.join("a"), base.join("b")]);
        assert_eq!(recorder.added, [base.join("a"), base.join("c")]);
        assert_eq!(folders.0, BTreeSet::from([base.join("a"), base.join("c")]));
    }

    #[test]
    fn only_entry_changes_in_the_base_folder_resync() {
        let temp = tempfile::tempdir().unwrap();
        let base = Base::new(temp.path());
        let child = temp.path().join("example.com-2026-12-03");
        let event = |kind, path: &Path| Event::new(kind).add_path(path.to_path_buf());
        let mut resync = Resync::default();
        base.note(
            &event(EventKind::Create(notify::event::CreateKind::Folder), &child),
            &mut resync,
        );
        assert!(resync.folders);
        assert_eq!(resync.touched, BTreeSet::from([child.clone()]));

        let mut resync = Resync::default();
        base.note(
            &event(EventKind::Remove(notify::event::RemoveKind::Any), &child),
            &mut resync,
        );
        assert!(resync.folders);
        assert!(resync.touched.is_empty());

        let mut resync = Resync::default();
        for (kind, path) in [
            (
                EventKind::Modify(ModifyKind::Data(notify::event::DataChange::Any)),
                child.clone(),
            ),
            (
                EventKind::Create(notify::event::CreateKind::File),
                child.join("example.com.crt"),
            ),
        ] {
            base.note(&event(kind, &path), &mut resync);
        }
        assert!(!resync.folders);
        assert!(resync.touched.is_empty());
    }

    #[test]
    fn ignores_events_below_request_folders() {
        let temp = tempfile::tempdir().unwrap();
        let base = Base::new(temp.path());
        let event = |path: PathBuf| {
            Event::new(EventKind::Create(notify::event::CreateKind::File)).add_path(path)
        };
        let folder = temp.path().join("example.com-2026-12-03");
        for path in [
            temp.path().to_path_buf(),
            folder.clone(),
            folder.join("example.com.crt"),
        ] {
            assert!(base.relevant(&event(path)));
        }
        assert!(!base.relevant(&event(folder.join("nested").join("file"))));
        assert!(!base.relevant(&event(std::env::temp_dir().join("elsewhere"))));
    }

    #[test]
    fn the_watched_base_folder_can_be_renamed() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().join("certs");
        std::fs::create_dir_all(base.join("example.com-2026-12-03")).unwrap();
        let watch = StoreWatch::start(base.clone(), Arc::new(Wake::default())).unwrap();
        assert_eq!(watch.folders.0.len(), usize::from(PER_FOLDER_WATCHES));
        std::fs::rename(&base, temp.path().join("moved")).unwrap();
        drop(watch);
    }
}
