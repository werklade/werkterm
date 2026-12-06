use super::{FAILED, base_directory, invalid, store};
use crate::ui_error::ui_err;
use notify::{
    EventKind, RecommendedWatcher, RecursiveMode, Watcher,
    event::{Event, ModifyKind},
};
use std::{
    collections::BTreeSet,
    ffi::OsString,
    path::{Component, Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, State, WebviewWindow, async_runtime::spawn_blocking};

const INTERVAL: Duration = Duration::from_millis(500);
/// Project and request folders that get their own (non-recursive) watch besides the base
/// folder: everything the overview can list, taken from its limits.
const MAX_WATCHED_FOLDERS: usize = store::LIMITS.projects + store::LIMITS.requests;

#[derive(Default)]
pub struct CertState {
    main: Arc<Latest<StoreWatcher>>,
    window: Mutex<Option<Arc<Latest<StoreWatcher>>>>,
}

impl CertState {
    fn watcher(&self, window: &WebviewWindow) -> Result<Arc<Latest<StoreWatcher>>, String> {
        if window.label() == "main" {
            return Ok(Arc::clone(&self.main));
        }
        let mut slot = self.window.lock().map_err(|_| FAILED)?;
        Ok(Arc::clone(slot.get_or_insert_with(Default::default)))
    }

    pub(super) fn store_base(&self, window: &WebviewWindow) -> Result<String, String> {
        let watcher = self.watcher(window)?;
        let slot = watcher.slot.lock().map_err(|_| FAILED)?;
        slot.as_ref()
            .map(|watcher| watcher.base_dir.clone())
            .ok_or_else(|| invalid("base_dir").into())
    }

    pub(crate) fn close_tool_window(&self) {
        if let Ok(mut slot) = self.window.lock() {
            let removed = slot.take();
            spawn_blocking(move || drop(removed));
        }
    }
}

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

/// Names of the project folders found by the last sync, shared with the event handler.
type Projects = Arc<Mutex<BTreeSet<OsString>>>;

/// Paths of the base folder as given and as resolved, for matching event paths.
struct Base {
    paths: Vec<PathBuf>,
    projects: Projects,
}

fn archive_relative(path: &Path) -> Option<&Path> {
    let mut parts = path.components();
    match parts.next() {
        Some(Component::Normal(name)) if super::archive::is_archive_name(name) => {
            Some(parts.as_path())
        }
        _ => None,
    }
}

impl Base {
    fn new(path: &Path, projects: Projects) -> Self {
        let mut paths = vec![path.to_path_buf()];
        if let Ok(resolved) = path.canonicalize()
            && resolved != path
        {
            paths.push(resolved);
        }
        Self { paths, projects }
    }

    /// `path` relative to the base folder, if it lies inside it.
    fn relative<'a>(&self, path: &'a Path) -> Option<&'a Path> {
        self.paths
            .iter()
            .find_map(|base| path.strip_prefix(base).ok())
    }

    /// Events for the base folder, its entries, the entries of project folders and the files
    /// of request folders inside them; deeper levels do not change the overview.
    fn relevant(&self, event: &Event) -> bool {
        // Reads of the store must not wake the watcher (#81); only a file closed after writing
        // counts. Kept besides the event mask for backends that report access anyway.
        if matches!(event.kind, EventKind::Access(kind)
            if kind != notify::event::AccessKind::Close(notify::event::AccessMode::Write))
        {
            return false;
        }
        event.need_rescan()
            || event.paths.iter().any(|path| {
                self.relative(path).is_some_and(|rest| {
                    archive_relative(rest).unwrap_or(rest).components().count() <= 3
                })
            })
    }

    fn is_project(&self, name: &std::ffi::OsStr) -> bool {
        self.projects
            .lock()
            .is_ok_and(|projects| projects.contains(name))
    }

    /// Whether creating, removing or renaming the entry at `rest` (relative to the base
    /// folder) can change the set or kind of folders, and whether it is a folder whose watch
    /// is renewed. Entries of the base folder: always. Entries of a base-level folder (files
    /// in a request folder, folders in a project): the classification may flip. Files in
    /// request folders of a project: the project may turn into a request folder.
    fn changes_folders(&self, rest: &Path) -> Option<bool> {
        if let Some(archived) = archive_relative(rest) {
            return match archived.components().count() {
                0..=2 => Some(true),
                3 => Some(false),
                _ => None,
            };
        }
        let parts: Vec<_> = rest.components().collect();
        match parts.as_slice() {
            [Component::Normal(_)] => Some(true),
            [Component::Normal(parent), Component::Normal(_)] => Some(self.is_project(parent)),
            [
                Component::Normal(project),
                Component::Normal(_),
                Component::Normal(_),
            ] if self.is_project(project) => Some(false),
            _ => None,
        }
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
        for path in &event.paths {
            let Some(rest) = self.relative(path) else {
                continue;
            };
            let Some(folder) = self.changes_folders(rest) else {
                continue;
            };
            resync.folders = true;
            if folder && renews && resync.touched.len() < MAX_WATCHED_FOLDERS {
                // In the form the folder watches use, also for events on the resolved path.
                resync.touched.insert(self.paths[0].join(rest));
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

/// The project and request folders that currently have a watch.
#[derive(Default)]
struct Folders(BTreeSet<PathBuf>);

impl Folders {
    /// Watches the project folders and request folders of `base` (no symlinks; at most
    /// [`MAX_WATCHED_FOLDERS`], projects first), drops watches of folders that are gone and
    /// renews those in `touched`. Returns the names of the project folders, or None if the
    /// base folder cannot be read.
    fn sync(
        &mut self,
        watcher: &mut impl FolderWatch,
        base: &Path,
        touched: &BTreeSet<PathBuf>,
    ) -> Option<BTreeSet<OsString>> {
        let layout = store::layout(base, store::LIMITS).ok()?;
        let names = layout
            .projects
            .iter()
            .filter_map(|(_, path)| path.file_name().map(OsString::from))
            .collect();
        let archive = super::archive::archive_root(base).ok().flatten();
        let archived = archive
            .as_ref()
            .and_then(|root| store::layout(root, store::LIMITS).ok())
            .unwrap_or_default();
        let wanted: BTreeSet<_> = layout
            .projects
            .into_iter()
            .map(|(_, path)| path)
            .chain(layout.requests.into_iter().map(|(path, _)| path))
            .chain(archive)
            .chain(archived.projects.into_iter().map(|(_, path)| path))
            .chain(archived.requests.into_iter().map(|(path, _)| path))
            .take(MAX_WATCHED_FOLDERS)
            .collect();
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
        Some(names)
    }
}

/// Linux: the base folder, each project folder and each request folder get their own
/// non-recursive watch, so deep trees below request folders cost nothing. Windows: one recursive watch on the base folder;
/// open handles on subfolders would block renaming or moving the base folder.
const PER_FOLDER_WATCHES: bool = cfg!(not(windows));

/// The notify watcher of one base folder and its folder watches.
struct StoreWatch {
    watcher: RecommendedWatcher,
    folders: Folders,
    projects: Projects,
    path: PathBuf,
}

impl StoreWatch {
    fn start(path: PathBuf, wake: Arc<Wake>) -> Result<Self, String> {
        let projects = Projects::default();
        let base = Base::new(&path, Arc::clone(&projects));
        let mut reported_error = false;
        let mut watcher = RecommendedWatcher::new(
            move |event: notify::Result<Event>| match &event {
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
            },
            // No IN_OPEN/IN_CLOSE_NOWRITE: the overview's own reads must not wake the watcher (#81).
            // IN_CLOSE_WRITE stays for writes that produce no IN_MODIFY (e.g. through mmap).
            notify::Config::default().with_event_kinds(
                notify::EventKindMask::CORE | notify::EventKindMask::ACCESS_CLOSE,
            ),
        )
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
            projects,
            path,
        };
        watch.resync(&Resync {
            folders: true,
            touched: BTreeSet::new(),
        });
        Ok(watch)
    }

    fn resync(&mut self, resync: &Resync) {
        if PER_FOLDER_WATCHES
            && resync.folders
            && let Some(names) = self
                .folders
                .sync(&mut self.watcher, &self.path, &resync.touched)
            && let Ok(mut projects) = self.projects.lock()
        {
            *projects = names;
        }
    }
}

struct StoreWatcher {
    base_dir: String,
    wake: Arc<Wake>,
    worker: Option<JoinHandle<()>>,
}

impl StoreWatcher {
    fn start(app: AppHandle, base_dir: String, label: String) -> Result<Self, String> {
        let wake = Arc::new(Wake::default());
        let mut watch = StoreWatch::start(base_directory(&base_dir)?, Arc::clone(&wake))?;
        let worker_wake = Arc::clone(&wake);
        // The worker owns the watcher; stopping the worker drops all watches.
        let worker = thread::Builder::new()
            .name("cert-store-watch".into())
            .spawn(move || {
                worker_wake.run(|resync| {
                    watch.resync(&resync);
                    let _ = app.emit_to(&label, "cert-store-changed", ());
                });
            })
            .map_err(super::file_error)?;
        Ok(Self {
            base_dir,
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
    window: WebviewWindow,
    base_dir: String,
) -> Result<(), String> {
    let state = state.watcher(&window)?;
    let generation = state.begin();
    let label = window.label().to_owned();
    spawn_blocking(move || {
        let started = StoreWatcher::start(app, base_dir, label);
        let (watcher, result) = match started {
            Ok(watcher) => (Some(watcher), Ok(())),
            // A failed newest request still ends the previous watch.
            Err(error) => (None, Err(error)),
        };
        // The previous or rejected watcher stops and joins here, outside the state lock.
        let finished = state.finish(generation, watcher, |current| {
            current.wake.update(|signal| signal.active = true);
        })?;
        drop(finished);
        result
    })
    .await
    .map_err(|_| FAILED)?
}

#[tauri::command]
pub async fn cert_store_unwatch(
    state: State<'_, CertState>,
    window: WebviewWindow,
) -> Result<(), String> {
    let state = state.watcher(&window)?;
    let generation = state.begin();
    // Drop and join outside the state mutex and off the async runtime.
    spawn_blocking(move || state.finish(generation, None, |_| {}).map(drop))
        .await
        .map_err(|_| FAILED)?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_access_events_on_store_folders() {
        use notify::event::{AccessKind, AccessMode, CreateKind, RemoveKind, RenameMode};

        let path = Path::new("/certs");
        let base = Base::new(path, Projects::default());
        for folder in [path.to_path_buf(), path.join("request")] {
            for kind in [
                AccessKind::Open(AccessMode::Read),
                AccessKind::Close(AccessMode::Read),
            ] {
                assert!(
                    !base.relevant(&Event::new(EventKind::Access(kind)).add_path(folder.clone()))
                );
            }
            for kind in [
                EventKind::Access(AccessKind::Close(AccessMode::Write)),
                EventKind::Create(CreateKind::Folder),
                EventKind::Modify(ModifyKind::Name(RenameMode::Any)),
                EventKind::Remove(RemoveKind::Folder),
            ] {
                assert!(base.relevant(&Event::new(kind).add_path(folder.clone())));
            }
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn directory_reads_do_not_wake_store_watch() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        let request = base.join("request");
        std::fs::create_dir(&request).unwrap();
        let wake = Arc::new(Wake::default());
        // start installs the base and request watches before returning.
        let _watch = StoreWatch::start(base.to_path_buf(), Arc::clone(&wake)).unwrap();
        let pending_within = |timeout| {
            let signal = wake.signal.lock().unwrap();
            let (signal, _) = wake
                .changed
                .wait_timeout_while(signal, timeout, |signal| !signal.throttle.pending)
                .unwrap();
            signal.throttle.pending
        };

        for _ in 0..3 {
            for folder in [base, request.as_path()] {
                for entry in std::fs::read_dir(folder).unwrap() {
                    entry.unwrap();
                }
            }
        }
        assert!(!pending_within(Duration::from_secs(1)));
        std::fs::write(request.join("cert.crt"), b"").unwrap();
        assert!(pending_within(Duration::from_secs(2)));
    }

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
    fn syncs_project_and_request_folder_watches() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        for name in ["a", "b"] {
            std::fs::create_dir(base.join(name)).unwrap();
            std::fs::write(base.join(name).join("x.csr"), b"").unwrap();
        }
        // Below a request folder: not watched.
        std::fs::create_dir(base.join("a").join("nested")).unwrap();
        // A project folder with one request folder and a deeper level that is not watched.
        std::fs::create_dir_all(base.join("p").join("r").join("deep")).unwrap();
        std::fs::write(base.join("file.txt"), b"").unwrap();
        let mut folders = Folders::default();
        let mut recorder = Recorder::default();
        let projects = folders.sync(&mut recorder, base, &BTreeSet::new()).unwrap();
        assert_eq!(projects, BTreeSet::from([OsString::from("p")]));
        assert_eq!(
            recorder.added,
            [
                base.join("a"),
                base.join("b"),
                base.join("p"),
                base.join("p").join("r")
            ]
        );

        std::fs::remove_dir_all(base.join("b")).unwrap();
        std::fs::create_dir(base.join("c")).unwrap();
        let mut recorder = Recorder::default();
        let projects = folders
            .sync(&mut recorder, base, &BTreeSet::from([base.join("a")]))
            .unwrap();
        assert_eq!(
            projects,
            BTreeSet::from([OsString::from("c"), OsString::from("p")])
        );
        assert_eq!(recorder.removed, [base.join("a"), base.join("b")]);
        assert_eq!(recorder.added, [base.join("a"), base.join("c")]);
        assert_eq!(
            folders.0,
            BTreeSet::from([
                base.join("a"),
                base.join("c"),
                base.join("p"),
                base.join("p").join("r")
            ])
        );
        assert!(
            folders
                .sync(&mut recorder, &base.join("missing"), &BTreeSet::new())
                .is_none()
        );
    }

    #[test]
    fn watches_archived_requests_at_the_extra_level() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        let request = base.join("_archive/project/request");
        let file = request.join("cert.crt");
        std::fs::create_dir_all(&request).unwrap();
        std::fs::write(&file, b"").unwrap();
        let mut recorder = Recorder::default();
        let projects = Folders::default()
            .sync(&mut recorder, base, &BTreeSet::new())
            .unwrap();
        assert!(projects.is_empty());
        assert_eq!(
            recorder.added,
            [
                base.join("_archive"),
                base.join("_archive/project"),
                request.clone()
            ]
        );
        let base = Base::new(base, Projects::default());
        let kind = EventKind::Create(notify::event::CreateKind::File);
        let event = Event::new(kind).add_path(file);
        assert!(base.relevant(&event));
        let mut resync = Resync::default();
        base.note(&event, &mut resync);
        assert!(resync.folders);
        assert!(!base.relevant(&Event::new(kind).add_path(request.join("more/deep.crt"))));
    }

    #[test]
    fn matches_archive_events_case_insensitively_by_component() {
        let temp = tempfile::tempdir().unwrap();
        let base = Base::new(temp.path(), Projects::default());
        let kind = EventKind::Create(notify::event::CreateKind::File);
        for name in ["_archive", "_ARCHIVE", "_Archive"] {
            let path = PathBuf::from(name).join("project/request/cert.crt");
            assert_eq!(base.changes_folders(&path), Some(false));
            assert!(base.relevant(&Event::new(kind).add_path(temp.path().join(path))));
        }
        assert!(!base.relevant(
            &Event::new(kind).add_path(temp.path().join("_archive-other/project/request/cert.crt"))
        ));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn prioritizes_live_requests_over_archived_folders_at_the_watch_limit() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        for index in 0..store::LIMITS.projects {
            std::fs::create_dir(base.join(format!("project-{index:03}"))).unwrap();
        }
        for index in 0..(store::LIMITS.requests - 2) {
            let request = base.join(format!("request-{index:03}"));
            std::fs::create_dir(&request).unwrap();
            std::fs::write(request.join("test.csr"), b"").unwrap();
        }
        let root = base.join("_ARCHIVE");
        let project = root.join("project");
        let archived = project.join("request");
        std::fs::create_dir_all(&archived).unwrap();
        let mut folders = Folders::default();
        folders
            .sync(&mut Recorder::default(), base, &BTreeSet::new())
            .unwrap();
        assert_eq!(folders.0.len(), MAX_WATCHED_FOLDERS);
        assert!(folders.0.contains(&base.join("request-497")));
        assert!(folders.0.contains(&root));
        assert!(folders.0.contains(&project));
        assert!(!folders.0.contains(&archived));
    }

    #[test]
    fn entry_changes_in_project_folders_resync() {
        let temp = tempfile::tempdir().unwrap();
        let projects = Projects::default();
        projects.lock().unwrap().insert(OsString::from("customer"));
        let base = Base::new(temp.path(), Arc::clone(&projects));
        let event = |kind, path: &Path| Event::new(kind).add_path(path.to_path_buf());
        let request = temp.path().join("customer").join("example.com-2026-12-03");
        for (kind, path) in [
            (
                EventKind::Create(notify::event::CreateKind::Folder),
                &request,
            ),
            (
                EventKind::Modify(ModifyKind::Name(notify::event::RenameMode::Any)),
                &request,
            ),
        ] {
            let mut resync = Resync::default();
            base.note(&event(kind, path), &mut resync);
            assert!(resync.folders);
            assert_eq!(resync.touched, BTreeSet::from([request.clone()]));
        }
        let mut resync = Resync::default();
        base.note(
            &event(EventKind::Remove(notify::event::RemoveKind::Any), &request),
            &mut resync,
        );
        assert!(resync.folders && resync.touched.is_empty());

        // Files in request folders of a project: the project may turn into a request folder.
        for kind in [
            EventKind::Create(notify::event::CreateKind::File),
            EventKind::Remove(notify::event::RemoveKind::File),
            EventKind::Modify(ModifyKind::Name(notify::event::RenameMode::Any)),
        ] {
            let mut resync = Resync::default();
            base.note(&event(kind, &request.join("example.com.csr")), &mut resync);
            assert!(resync.folders && resync.touched.is_empty());
        }
        // Deeper levels and the third level below a request folder do not.
        let mut resync = Resync::default();
        for path in [
            request.join("nested").join("example.com.csr"),
            temp.path().join("other").join("nested").join("x.csr"),
        ] {
            base.note(
                &event(EventKind::Create(notify::event::CreateKind::File), &path),
                &mut resync,
            );
        }
        assert!(!resync.folders);
    }

    #[test]
    fn entry_changes_in_the_base_folder_and_its_request_folders_resync() {
        let temp = tempfile::tempdir().unwrap();
        let base = Base::new(temp.path(), Projects::default());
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

        // Content changes do not change any folder.
        let mut resync = Resync::default();
        for path in [child.clone(), child.join("example.com.crt")] {
            base.note(
                &event(
                    EventKind::Modify(ModifyKind::Data(notify::event::DataChange::Any)),
                    &path,
                ),
                &mut resync,
            );
        }
        assert!(!resync.folders);

        // Files appearing, vanishing or renamed in a request folder may flip its kind; the
        // file itself gets no watch.
        for kind in [
            EventKind::Create(notify::event::CreateKind::File),
            EventKind::Remove(notify::event::RemoveKind::File),
            EventKind::Modify(ModifyKind::Name(notify::event::RenameMode::To)),
        ] {
            let mut resync = Resync::default();
            base.note(&event(kind, &child.join("example.com.crt")), &mut resync);
            assert!(resync.folders);
            assert!(resync.touched.is_empty());
        }
    }

    #[test]
    fn ignores_events_below_request_folders() {
        let temp = tempfile::tempdir().unwrap();
        let base = Base::new(temp.path(), Projects::default());
        let event = |path: PathBuf| {
            Event::new(EventKind::Create(notify::event::CreateKind::File)).add_path(path)
        };
        let folder = temp.path().join("example.com-2026-12-03");
        let in_project = temp.path().join("customer").join("example.com-2026-12-03");
        for path in [
            temp.path().to_path_buf(),
            folder.clone(),
            folder.join("example.com.crt"),
            temp.path().join("customer"),
            in_project.clone(),
            in_project.join("example.com.crt"),
        ] {
            assert!(base.relevant(&event(path)));
        }
        assert!(!base.relevant(&event(in_project.join("nested").join("file"))));
        assert!(!base.relevant(&event(
            in_project.join("nested").join("deeper").join("file")
        )));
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
