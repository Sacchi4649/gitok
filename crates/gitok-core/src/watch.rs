//! Kabar bahwa repo mungkin berubah dari luar Gitok, misalnya oleh editor atau
//! terminal.
//!
//! macOS dan Windows bisa mengawasi sebuah folder beserta seluruh isinya. Di
//! Linux setiap folder diawasi sendiri dan jumlahnya dibatasi, jadi folder yang
//! diabaikan git, seperti hasil build, tidak ikut.

use std::{
    collections::{HashMap, HashSet},
    fs, future, mem,
    path::{Component, Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    task::{Poll, Waker},
    time::{Duration, Instant},
};

use notify::{
    Config, ErrorKind, Event, EventKind, EventKindMask, RecommendedWatcher, RecursiveMode,
    Watcher as _,
    event::{ModifyKind, RemoveKind},
};

use crate::{
    git,
    paths::{path_bytes, path_from_bytes},
};

/// Lebih dari ini, yang diingat cukup foldernya. Sebuah build bisa menulis
/// puluhan ribu file.
const MOST_NAMES: usize = 2000;
/// Folder baru yang isinya belum ada, sehingga belum disebut git satu per satu.
const MOST_NEW_FOLDERS: usize = 1000;

/// Pengawas sebuah proyek. Berhenti saat dibuang.
pub struct Watch {
    watcher: RecommendedWatcher,
    news: News,
    watched: HashSet<PathBuf>,
    /// Setiap folder diawasi sendiri.
    is_piecewise: bool,
}

/// Yang terdengar sejak terakhir ditanyakan.
#[derive(Clone, Default)]
pub struct News(Arc<Mutex<Heard>>);

#[derive(Default)]
struct Heard {
    repos: Vec<Repo>,
    changed: Changed,
    /// Folder yang hilang tidak diawasi lagi, juga bila kemudian dibuat ulang.
    gone: HashSet<PathBuf>,
    waker: Option<Waker>,
}

/// Perubahan yang belum tentu terlihat di git.
#[derive(Default)]
pub struct Changed {
    /// Milik git sendiri, atau tidak diketahui apa saja.
    is_certain: bool,
    /// Per repo. `true` bila hanya diketahui diubah, bukan dibuat atau dihapus.
    files: HashMap<PathBuf, HashMap<PathBuf, bool>>,
    last: Option<Instant>,
}

struct Repo {
    path: PathBuf,
    /// Tempat HEAD dan area stage-nya.
    git: PathBuf,
    /// Tempat branch-nya, yang dipakai bersama oleh semua worktree.
    common: PathBuf,
}

enum Place<'a> {
    Git,
    File(&'a Repo),
    /// Tidak pernah terlihat di Gitok, seperti objek git.
    Nowhere,
}

impl Watch {
    pub fn new(news: &News) -> Result<Self, String> {
        Self::with(news, cfg!(not(any(target_os = "macos", windows))))
    }

    fn with(news: &News, is_piecewise: bool) -> Result<Self, String> {
        let config = Config::default()
            // Tanpa ini, git yang membaca repo pun terdengar.
            .with_event_kinds(EventKindMask::CORE)
            .with_follow_symlinks(false)
            .with_fsevent_latency(Duration::from_millis(100));
        let listener = news.clone();
        let watcher = RecommendedWatcher::new(move |event| listener.hear(event), config);
        Ok(Self {
            watcher: watcher.map_err(|error| explain(&error))?,
            news: news.clone(),
            watched: HashSet::new(),
            is_piecewise,
        })
    }

    /// Awasi `repos`, dengan repo utama sebagai yang pertama. Panggil lagi
    /// setelah isinya berubah. `true` bila ada tempat yang baru diawasi, jadi
    /// perubahan di sana sebelum ini belum terdengar.
    pub fn follow(&mut self, repos: &[PathBuf]) -> Result<bool, String> {
        let repos = repos.iter().map(|path| Repo::at(path)).collect::<Vec<_>>();
        let (wanted, mode) = if self.is_piecewise {
            (every_folder(&repos), RecursiveMode::NonRecursive)
        } else {
            (outermost_folders(&repos), RecursiveMode::Recursive)
        };
        let gone = {
            let mut heard = self.news.lock();
            heard.repos = repos;
            mem::take(&mut heard.gone)
        };
        let is_gone = |folder: &PathBuf| folder.ancestors().any(|one| gone.contains(one));
        let watcher = &mut self.watcher;
        self.watched.retain(|folder| {
            let stays = wanted.contains(folder) && !is_gone(folder);
            if !stays {
                // Yang foldernya sudah hilang memang tidak diawasi lagi.
                let _ = watcher.unwatch(folder);
            }
            stays
        });
        let mut has_new = false;
        let mut problem = None;
        for folder in wanted {
            if self.watched.contains(&folder) {
                continue;
            }
            match watcher.watch(&folder, mode) {
                Ok(()) => {
                    has_new = true;
                    self.watched.insert(folder);
                }
                Err(error) if is_missing(&error) => {}
                Err(error) => {
                    problem = Some(explain(&error));
                    // Yang lain pasti ditolak juga.
                    if matches!(error.kind, ErrorKind::MaxFilesWatch) {
                        break;
                    }
                }
            }
        }
        problem.map_or(Ok(has_new), Err)
    }
}

/// Folder yang hilang di antara membaca daftarnya dan mengawasinya.
fn is_missing(error: &notify::Error) -> bool {
    match &error.kind {
        ErrorKind::PathNotFound | ErrorKind::WatchNotFound => true,
        ErrorKind::Io(error) => error.kind() == std::io::ErrorKind::NotFound,
        _ => false,
    }
}

fn explain(error: &notify::Error) -> String {
    match &error.kind {
        ErrorKind::MaxFilesWatch => {
            "This project has more folders than your system lets one program watch.".into()
        }
        _ => format!("This folder cannot be watched: {error}."),
    }
}

impl News {
    /// Tunggu sampai ada yang terdengar.
    pub async fn wait(&self) {
        future::poll_fn(|context| {
            let mut heard = self.lock();
            if heard.changed.last.is_some() {
                return Poll::Ready(());
            }
            heard.waker = Some(context.waker().clone());
            Poll::Pending
        })
        .await;
    }

    pub fn take(&self) -> Changed {
        mem::take(&mut self.lock().changed)
    }

    /// Git lain sedang mengubah salah satu repo.
    pub fn is_git_busy(&self) -> bool {
        let heard = self.lock();
        let mut locks = heard.repos.iter().map(|repo| repo.git.join("index.lock"));
        locks.any(|lock| lock.exists())
    }

    fn lock(&self) -> MutexGuard<'_, Heard> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn hear(&self, event: notify::Result<Event>) {
        let mut heard = self.lock();
        if !heard.note(event) {
            return;
        }
        heard.changed.last = Some(Instant::now());
        let waker = heard.waker.take();
        drop(heard);
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

impl Heard {
    /// `false` bila tidak ada artinya bagi Gitok.
    fn note(&mut self, event: notify::Result<Event>) -> bool {
        let event = match event {
            Ok(event) if !event.need_rescan() && !event.paths.is_empty() => event,
            // Sebagian terlewat, dan tidak diketahui yang mana.
            _ => {
                self.changed.is_certain = true;
                return true;
            }
        };
        let is_modified = match event.kind {
            EventKind::Access(_) => return false,
            EventKind::Modify(ModifyKind::Name(_))
            | EventKind::Remove(RemoveKind::Any | RemoveKind::Folder | RemoveKind::Other) => {
                self.gone.extend(event.paths.iter().cloned());
                false
            }
            EventKind::Modify(_) => true,
            _ => false,
        };
        let mut matters = false;
        for path in event.paths {
            let repo = match place_of(&path, &self.repos) {
                Place::Nowhere => continue,
                Place::Git => {
                    self.changed.is_certain = true;
                    matters = true;
                    continue;
                }
                Place::File(repo) => repo.path.clone(),
            };
            matters = true;
            let files = self.changed.files.entry(repo).or_default();
            *files.entry(path).or_insert(true) &= is_modified;
            if files.len() > MOST_NAMES {
                let folders = files.keys().filter_map(|path| path.parent());
                *files = folders.map(|folder| (folder.to_owned(), false)).collect();
            }
        }
        matters
    }
}

impl Changed {
    /// Kapan yang terakhir terdengar.
    pub fn last(&self) -> Option<Instant> {
        self.last
    }

    /// Ada yang bisa terlihat di git. File yang diabaikan, seperti hasil build,
    /// tidak termasuk.
    pub fn matters(&self) -> bool {
        self.is_certain
            || self.files.iter().any(|(repo, files)| {
                // Folder ikut disebut berubah setiap kali isinya berubah.
                let files = files.iter();
                let files = files.filter(|(path, is_modified)| !**is_modified || !path.is_dir());
                let files = files.map(|(path, _)| path.as_path()).collect::<Vec<_>>();
                !files.is_empty() && !are_ignored(repo, &files)
            })
    }
}

/// Semuanya diabaikan git. Bila tidak bisa dipastikan, jawabannya tidak.
fn are_ignored(repo: &Path, files: &[&Path]) -> bool {
    let mut input = Vec::new();
    for file in files {
        let Ok(name) = path_bytes(file) else {
            return false;
        };
        input.extend(name);
        input.push(0);
    }
    // Yang sudah dikenal git tidak disebut, walau cocok dengan polanya.
    let ignored = git::ask(repo, ["check-ignore", "-z", "--stdin"], &input);
    ignored.is_ok_and(|names| names.iter().filter(|byte| **byte == 0).count() == files.len())
}

impl Repo {
    fn at(path: &Path) -> Self {
        let git = settle(&git::directory(path));
        let common = fs::read(git.join("commondir")).map(|content| {
            let content = content.trim_ascii_end();
            settle(&git.join(path_from_bytes(content)))
        });
        Self {
            path: path.to_owned(),
            common: common.unwrap_or_else(|_| git.clone()),
            git,
        }
    }
}

/// `path` dalam bentuk yang dipakai sistem saat melaporkan perubahan.
fn settle(path: &Path) -> PathBuf {
    // Di Windows, bentuk resminya berawalan yang tidak dipakai git.
    #[cfg(unix)]
    if let Ok(real) = fs::canonicalize(path) {
        return real;
    }
    let mut settled = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                settled.pop();
            }
            Component::CurDir => {}
            _ => settled.push(part),
        }
    }
    settled
}

fn place_of<'a>(path: &Path, repos: &'a [Repo]) -> Place<'a> {
    let depth = |folder: &Path| folder.components().count();
    let git = repos.iter().flat_map(|repo| [&repo.git, &repo.common]);
    let git = git.filter(|folder| path.starts_with(folder));
    if let Some(git) = git.max_by_key(|folder| depth(folder)) {
        let inside = path.strip_prefix(git).unwrap_or(path);
        return if is_shown(inside) {
            Place::Git
        } else {
            Place::Nowhere
        };
    }
    // Repo lain di dalam proyek, yang tidak ditampilkan Gitok.
    if path.iter().any(|part| part == ".git") {
        return Place::Nowhere;
    }
    let owners = repos.iter().filter(|repo| path.starts_with(&repo.path));
    let owner = owners.max_by_key(|repo| depth(&repo.path));
    owner.map_or(Place::Nowhere, Place::File)
}

/// `inside` adalah letaknya di dalam folder git. Yang disebut hanya yang
/// berpengaruh pada tampilan; git jauh lebih sering menulis yang lain.
fn is_shown(inside: &Path) -> bool {
    let parts = inside.iter().filter_map(|part| part.to_str());
    let parts = parts.collect::<Vec<_>>();
    match parts[..] {
        // Mulai dan berakhirnya perintah git lain.
        ["index.lock"] => true,
        [.., last] if last.ends_with(".lock") => false,
        [
            "HEAD" | "index" | "packed-refs" | "refs" | "reftable" | "config" | "config.worktree"
            | "MERGE_HEAD" | "CHERRY_PICK_HEAD" | "REVERT_HEAD" | "rebase-merge" | "rebase-apply"
            | "sequencer",
            ..,
        ] => true,
        ["info", "exclude"] | ["logs", "refs", "stash"] => true,
        // Isi folder kerja lain tidak ditampilkan, hanya branch dan letaknya.
        ["worktrees"] | ["worktrees", _] | ["worktrees", _, "HEAD" | "gitdir" | "locked"] => true,
        _ => false,
    }
}

/// Folder terluar yang memuat semua repo beserta folder git-nya.
fn outermost_folders(repos: &[Repo]) -> HashSet<PathBuf> {
    let all = repos.iter();
    let mut all = all
        .flat_map(|repo| [&repo.path, &repo.common, &repo.git])
        .collect::<Vec<_>>();
    all.sort_by_key(|folder| folder.components().count());
    let mut outermost = HashSet::<PathBuf>::new();
    for folder in all {
        if !folder.ancestors().any(|above| outermost.contains(above)) {
            outermost.insert(folder.clone());
        }
    }
    outermost
}

/// Semua folder yang perlu diawasi satu per satu.
fn every_folder(repos: &[Repo]) -> HashSet<PathBuf> {
    let mut all = HashSet::new();
    for repo in repos {
        all.insert(repo.path.clone());
        const LIST: [&str; 4] = ["ls-files", "-z", "--others", "--exclude-standard"];
        let files = git::read(&repo.path, LIST.iter().chain(&["--cached"]));
        for file in names(&files.unwrap_or_default()) {
            for folder in repo.path.join(file).ancestors().skip(1) {
                if !folder.starts_with(&repo.path) || !all.insert(folder.to_owned()) {
                    break;
                }
            }
        }
        // Folder kosong tidak pernah disebut di atas, padahal bisa jadi file
        // pertamanya segera ditulis.
        let folders = git::read(&repo.path, LIST.iter().chain(&["--directory"]));
        for folder in names(&folders.unwrap_or_default()) {
            add_tree(&repo.path.join(folder), MOST_NEW_FOLDERS, &mut all);
        }
        for git in [&repo.git, &repo.common] {
            all.insert(git.clone());
            for part in ["refs", "reftable", "worktrees"] {
                add_tree(&git.join(part), usize::MAX, &mut all);
            }
            for part in ["info", "logs/refs"] {
                all.insert(git.join(part));
            }
        }
    }
    all
}

fn names(output: &[u8]) -> impl Iterator<Item = PathBuf> {
    let names = output.split(|byte| *byte == 0);
    names.filter(|name| !name.is_empty()).map(path_from_bytes)
}

/// Tambahkan `folder` beserta folder di dalamnya, sebanyak-banyaknya `most`.
fn add_tree(folder: &Path, most: usize, all: &mut HashSet<PathBuf>) {
    let mut left = vec![folder.to_owned()];
    let mut count = 0;
    while let Some(folder) = left.pop() {
        if count == most {
            return;
        }
        // File di sini tidak bisa dibaca sebagai folder.
        let Ok(entries) = fs::read_dir(&folder) else {
            continue;
        };
        let entries = entries.flatten().filter(|entry| {
            // Symlink tidak diikuti.
            entry.file_type().is_ok_and(|kind| kind.is_dir()) && entry.file_name() != ".git"
        });
        left.extend(entries.map(|entry| entry.path()));
        all.insert(folder);
        count += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_gitok_shows_matters_inside_the_git_folder() {
        for shown in [
            "HEAD",
            "index",
            "index.lock",
            "refs/heads/main",
            "refs/remotes/origin/a/b",
            "packed-refs",
            "logs/refs/stash",
            "rebase-merge/done",
            "worktrees/new",
            "worktrees/new/HEAD",
        ] {
            assert!(is_shown(Path::new(shown)), "{shown}");
        }
        for hidden in [
            "",
            "objects/ab/cdef",
            "refs/heads/main.lock",
            "FETCH_HEAD",
            "COMMIT_EDITMSG",
            "logs/HEAD",
            "worktrees/new/index",
            "modules/other/HEAD",
        ] {
            assert!(!is_shown(Path::new(hidden)), "{hidden}");
        }
    }

    #[test]
    fn every_change_belongs_to_the_innermost_repository() {
        let repo = |path: &str, git: &str| Repo {
            path: path.into(),
            git: git.into(),
            common: git.into(),
        };
        let repos = [
            repo("/a", "/a/.git"),
            repo("/a/libs/b", "/a/.git/modules/b"),
        ];
        let owner = |path: &str| match place_of(Path::new(path), &repos) {
            Place::Git => "git".to_owned(),
            Place::File(repo) => repo.path.display().to_string(),
            Place::Nowhere => "-".to_owned(),
        };
        assert_eq!(owner("/a/x.txt"), "/a");
        assert_eq!(owner("/a/libs/b/x.txt"), "/a/libs/b");
        assert_eq!(owner("/a/.git/HEAD"), "git");
        assert_eq!(owner("/a/.git/modules/b/HEAD"), "git");
        assert_eq!(owner("/a/.git/modules/b/objects/x"), "-");
        assert_eq!(owner("/a/vendor/other/.git/HEAD"), "-");
        assert_eq!(owner("/other/x.txt"), "-");
        let outermost = outermost_folders(&repos);
        assert_eq!(outermost, HashSet::from([PathBuf::from("/a")]));
    }

    /// Sebuah build menulis puluhan ribu file, dan semuanya diingat sampai
    /// ditanyakan.
    #[test]
    fn very_many_changes_are_remembered_by_folder() {
        let mut heard = Heard {
            repos: vec![Repo {
                path: "/a".into(),
                git: "/a/.git".into(),
                common: "/a/.git".into(),
            }],
            ..Heard::default()
        };
        for ix in 0..30_000 {
            let path = PathBuf::from(format!("/a/target/{}/{ix}.o", ix % 9));
            let event = Event::new(EventKind::Any).add_path(path);
            assert!(heard.note(Ok(event)));
        }
        let files = &heard.changed.files[Path::new("/a")];
        assert!(files.len() <= MOST_NAMES, "{}", files.len());
        assert!(files.contains_key(Path::new("/a/target/0")));
        assert!(!heard.changed.is_certain);
    }
}
