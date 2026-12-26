//! Proyek yang pernah dibuka dan favorit pengguna, disimpan di `projects.json`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::storage;

const FILE: &str = "projects.json";
/// Selain favorit, yang lebih lama dari ini dilupakan.
const REMEMBERED: usize = 15;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Entry {
    pub(crate) path: PathBuf,
    #[serde(default)]
    pub(crate) is_favorite: bool,
    /// Milik versi Gitok lain. Disimpan kembali apa adanya.
    #[serde(flatten)]
    others: Map<String, Value>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Content {
    /// Yang terakhir dibuka lebih dulu.
    projects: Vec<Entry>,
    #[serde(flatten)]
    others: Map<String, Value>,
}

#[derive(Default)]
pub(crate) struct Projects {
    /// `None` bila tidak ada tempat untuk menyimpannya.
    folder: Option<PathBuf>,
    content: Content,
}

impl Projects {
    /// Baca dari `folder`. Bila isinya tidak bisa dipakai, daftarnya kosong, dan
    /// alasannya ikut dikembalikan.
    pub(crate) fn load(folder: Option<PathBuf>) -> (Self, Option<String>) {
        let read = folder.as_deref().map(|folder| {
            storage::read(folder, FILE).map_err(|error| {
                let file = folder.join(FILE);
                format!(
                    "Your projects could not be read. {error}\n{}",
                    file.display()
                )
            })
        });
        let (content, problem) = match read.unwrap_or_else(|| Ok(Content::default())) {
            Ok(content) => (content, None),
            Err(problem) => (Content::default(), Some(problem)),
        };
        (Self { folder, content }, problem)
    }

    /// Yang terakhir dibuka lebih dulu.
    pub(crate) fn all(&self) -> &[Entry] {
        &self.content.projects
    }

    /// Yang terakhir dibuka.
    pub(crate) fn last(&self) -> Option<&Path> {
        self.all().first().map(|entry| entry.path.as_path())
    }

    /// `path` baru saja dibuka, mungkin sebagai pengganti letak lamanya.
    /// Pengguna tidak memintanya, jadi kegagalan menyimpannya tidak disebut:
    /// daftarnya tetap berlaku sampai Gitok ditutup.
    pub(crate) fn opened(&mut self, path: &Path, replaces: Option<&Path>) {
        let change = |projects: &mut Vec<Entry>| {
            let is_same = |entry: &Entry| entry.path == path || Some(&*entry.path) == replaces;
            let known = projects.iter().filter(|entry| is_same(entry));
            let is_favorite = known.clone().any(|entry| entry.is_favorite);
            let others = known.map(|entry| entry.others.clone()).next();
            projects.retain(|entry| !is_same(entry));
            let entry = Entry {
                path: path.to_owned(),
                is_favorite,
                others: others.unwrap_or_default(),
            };
            projects.insert(0, entry);
            let mut others = 0;
            projects.retain(|entry| {
                others += usize::from(!entry.is_favorite);
                entry.is_favorite || others <= REMEMBERED
            });
        };
        if self.change(change).is_err() {
            change(&mut self.content.projects);
        }
    }

    pub(crate) fn set_favorite(&mut self, path: &Path, is_favorite: bool) -> Result<(), String> {
        self.change(|projects| {
            for entry in projects.iter_mut().filter(|entry| entry.path == path) {
                entry.is_favorite = is_favorite;
            }
        })
    }

    /// Hanya dari daftar; foldernya tidak disentuh.
    pub(crate) fn forget(&mut self, path: &Path) -> Result<(), String> {
        self.change(|projects| projects.retain(|entry| entry.path != path))
    }

    /// Yang gagal disimpan tidak berlaku.
    fn change(&mut self, change: impl Fn(&mut Vec<Entry>)) -> Result<(), String> {
        let failed = |error| format!("Your projects could not be saved. {error}");
        let folder = self.folder.as_deref();
        let folder = folder.ok_or_else(|| failed("The settings folder is unknown.".into()))?;
        // Gitok yang lain bisa sudah mengubahnya sejak dibaca di sini.
        let mut content: Content =
            storage::read(folder, FILE).map_err(|error| failed(error.to_string()))?;
        change(&mut content.projects);
        storage::write(folder, FILE, &content).map_err(|error| failed(error.to_string()))?;
        self.content = content;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn load(folder: &Path) -> Projects {
        let (projects, problem) = Projects::load(Some(folder.to_owned()));
        assert_eq!(problem, None);
        projects
    }

    /// Misalnya "a* b", dengan bintang untuk favorit.
    fn listed(projects: &Projects) -> String {
        let all = projects.all().iter().map(|entry| {
            let star = if entry.is_favorite { "*" } else { "" };
            format!("{}{star}", entry.path.display())
        });
        all.collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn the_latest_project_comes_first_next_time() {
        let temp = tempfile::TempDir::new().unwrap();
        let mut projects = load(temp.path());
        assert_eq!(projects.last(), None);
        for path in ["a", "b", "c", "a"] {
            projects.opened(path.as_ref(), None);
        }
        projects.set_favorite("b".as_ref(), true).unwrap();
        assert_eq!(listed(&projects), "a c b*");
        let mut again = load(temp.path());
        assert_eq!(listed(&again), "a c b*");
        assert_eq!(again.last(), Some("a".as_ref()));
        again.forget("a".as_ref()).unwrap();
        // Masih favorit setelah dibuka lagi.
        again.opened("b".as_ref(), None);
        assert_eq!(listed(&load(temp.path())), "b* c");
    }

    #[test]
    fn favorites_are_never_pushed_out() {
        let temp = tempfile::TempDir::new().unwrap();
        let mut projects = load(temp.path());
        projects.opened("favorit".as_ref(), None);
        projects.set_favorite("favorit".as_ref(), true).unwrap();
        for number in 0..REMEMBERED + 5 {
            projects.opened(number.to_string().as_ref(), None);
        }
        assert_eq!(projects.all().len(), REMEMBERED + 1);
        assert!(listed(&projects).ends_with(" 5 favorit*"));
    }

    #[test]
    fn a_moved_project_stays_a_favorite() {
        let temp = tempfile::TempDir::new().unwrap();
        let mut projects = load(temp.path());
        projects.opened("lama".as_ref(), None);
        projects.set_favorite("lama".as_ref(), true).unwrap();
        projects.opened("lain".as_ref(), None);
        projects.opened("baru".as_ref(), Some("lama".as_ref()));
        assert_eq!(listed(&load(temp.path())), "baru* lain");
    }

    #[test]
    fn another_window_does_not_lose_its_projects() {
        let temp = tempfile::TempDir::new().unwrap();
        let (mut one, mut two) = (load(temp.path()), load(temp.path()));
        one.opened("a".as_ref(), None);
        two.opened("b".as_ref(), None);
        one.set_favorite("a".as_ref(), true).unwrap();
        assert_eq!(listed(&load(temp.path())), "b a*");
    }

    #[test]
    fn a_broken_file_is_explained_and_left_alone() {
        let temp = tempfile::TempDir::new().unwrap();
        let file = temp.path().join(FILE);
        for broken in ["", "{", r#"{"projects": [3]}"#] {
            fs::write(&file, broken).unwrap();
            let (mut projects, problem) = Projects::load(Some(temp.path().to_owned()));
            assert!(problem.unwrap().contains("could not be read"), "{broken}");
            projects.opened("a".as_ref(), None);
            assert_eq!(listed(&projects), "a", "tetap bisa dipakai");
            assert!(projects.set_favorite("a".as_ref(), true).is_err());
            assert_eq!(listed(&projects), "a");
            assert_eq!(fs::read_to_string(&file).unwrap(), broken);
        }
    }

    #[test]
    fn what_another_version_wrote_is_kept() {
        let temp = tempfile::TempDir::new().unwrap();
        let file = temp.path().join(FILE);
        let text = r#"{"groups": 2, "projects": [{"path": "a", "color": "biru"}]}"#;
        fs::write(&file, text).unwrap();
        load(temp.path()).opened("a".as_ref(), None);
        let saved: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(saved["groups"], 2);
        assert_eq!(saved["projects"][0]["color"], "biru");
    }
}
