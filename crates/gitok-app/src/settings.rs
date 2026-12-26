//! Pilihan pengguna, disimpan di `settings.json` dan berlaku antar-sesi.

use std::{
    fs,
    io::{self, ErrorKind, Write as _},
    path::{Path, PathBuf},
    time::Duration,
};

use gitok_core::Agent;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

const FILE: &str = "settings.json";

/// Pilihan jeda Auto Fetch, dalam menit.
pub(crate) const AUTO_FETCH: [u64; 3] = [5, 15, 60];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Content {
    /// [`Agent::id`]; `None` berarti tanpa AI.
    agent: Option<String>,
    /// Bila tidak, preferensi sistem yang berlaku.
    reduce_motion: bool,
    /// Dalam menit; `None` berarti dimatikan.
    auto_fetch: Option<u64>,
    /// Milik versi Gitok lain. Disimpan kembali apa adanya.
    #[serde(flatten)]
    others: Map<String, Value>,
}

pub(crate) struct Settings {
    /// `None` bila tidak ada tempat untuk menyimpannya.
    folder: Option<PathBuf>,
    content: Content,
}

impl Settings {
    /// Baca dari `folder`. Bila isinya tidak bisa dipakai, yang berlaku adalah
    /// bawaan, dan alasannya ikut dikembalikan.
    pub(crate) fn load(folder: Option<PathBuf>) -> (Self, Option<String>) {
        let (content, problem) = match folder.as_deref().map(read) {
            Some(Ok(content)) => (content, None),
            Some(Err(error)) => (
                Content::default(),
                Some(format!(
                    "Your settings could not be read, so the defaults are used. {error}"
                )),
            ),
            None => (Content::default(), None),
        };
        (Self { folder, content }, problem)
    }

    /// Yang menulis pesan untuk Auto Commit; `None` berarti tanpa AI. Agent
    /// yang tidak dikenal versi ini juga dianggap tanpa AI.
    pub(crate) fn agent(&self) -> Option<Agent> {
        let id = self.content.agent.as_deref()?;
        Agent::ALL.into_iter().find(|agent| agent.id() == id)
    }

    pub(crate) fn set_agent(&mut self, agent: Option<Agent>) -> Result<(), String> {
        self.save(Content {
            agent: agent.map(|agent| agent.id().into()),
            ..self.content.clone()
        })
    }

    /// Selalu kurangi gerak, apa pun preferensi sistem.
    pub(crate) fn reduces_motion(&self) -> bool {
        self.content.reduce_motion
    }

    pub(crate) fn set_reduce_motion(&mut self, reduce_motion: bool) -> Result<(), String> {
        self.save(Content {
            reduce_motion,
            ..self.content.clone()
        })
    }

    /// Jeda di antara dua Auto Fetch; `None` bila dimatikan. Jeda yang tidak
    /// dikenal versi ini juga dianggap dimatikan.
    pub(crate) fn auto_fetch(&self) -> Option<Duration> {
        let minutes = self.content.auto_fetch?;
        let is_known = AUTO_FETCH.contains(&minutes);
        is_known.then(|| Duration::from_secs(minutes * 60))
    }

    /// `minutes` adalah salah satu dari [`AUTO_FETCH`].
    pub(crate) fn set_auto_fetch(&mut self, minutes: Option<u64>) -> Result<(), String> {
        self.save(Content {
            auto_fetch: minutes,
            ..self.content.clone()
        })
    }

    /// Yang gagal disimpan tidak berlaku, supaya tidak berubah lagi sendiri
    /// saat Gitok dibuka kembali.
    fn save(&mut self, content: Content) -> Result<(), String> {
        let saved = match &self.folder {
            Some(folder) => write(folder, &content),
            None => Err(io::Error::other("The settings folder is unknown.")),
        };
        saved.map_err(|error| format!("Your choice could not be saved. {error}"))?;
        self.content = content;
        Ok(())
    }
}

fn read(folder: &Path) -> io::Result<Content> {
    match fs::read(folder.join(FILE)) {
        Ok(text) => serde_json::from_slice(&text).map_err(io::Error::from),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Content::default()),
        Err(error) => Err(error),
    }
}

/// Ditulis ke file lain dulu lalu ditukar, supaya tidak pernah setengah jadi.
fn write(folder: &Path, content: &Content) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    let file = folder.join(FILE);
    // Bisa berupa symlink ke kumpulan konfigurasi pengguna.
    let file = fs::canonicalize(&file).unwrap_or(file);
    let mut new = tempfile::NamedTempFile::new_in(file.parent().unwrap_or(folder))?;
    serde_json::to_writer_pretty(&mut new, content)?;
    new.write_all(b"\n")?;
    new.persist(file)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(folder: &Path) -> (Settings, Option<String>) {
        Settings::load(Some(folder.to_owned()))
    }

    #[test]
    fn the_choice_is_still_there_next_time() {
        let temp = tempfile::TempDir::new().unwrap();
        let folder = temp.path().join("belum ada");
        let (mut settings, problem) = load(&folder);
        assert_eq!((settings.agent(), problem), (None, None));
        for agent in Agent::ALL.map(Some).into_iter().chain([None]) {
            settings.set_agent(agent).unwrap();
            assert_eq!(settings.agent(), agent);
            assert_eq!(load(&folder).0.agent(), agent);
        }
        settings.set_agent(Some(Agent::Claude)).unwrap();
        for reduce in [true, false] {
            settings.set_reduce_motion(reduce).unwrap();
            let saved = load(&folder).0;
            assert_eq!(saved.reduces_motion(), reduce);
            assert_eq!(saved.agent(), Some(Agent::Claude), "tidak ikut berubah");
        }
        assert_eq!(settings.auto_fetch(), None, "tidak pernah menyala sendiri");
        for minutes in AUTO_FETCH.map(Some).into_iter().chain([None]) {
            settings.set_auto_fetch(minutes).unwrap();
            let expected = minutes.map(|minutes| Duration::from_secs(minutes * 60));
            assert_eq!(load(&folder).0.auto_fetch(), expected);
        }
        // Tidak ada file sementara yang tertinggal.
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
    }

    #[test]
    fn unusable_settings_mean_no_ai_and_are_explained() {
        let temp = tempfile::TempDir::new().unwrap();
        let file = temp.path().join(FILE);
        for broken in ["", "{", "3", r#"{"agent": 3}"#] {
            fs::write(&file, broken).unwrap();
            let (settings, problem) = load(temp.path());
            assert_eq!(settings.agent(), None, "{broken}");
            assert!(problem.unwrap().contains("could not be read"), "{broken}");
            assert_eq!(fs::read_to_string(&file).unwrap(), broken);
        }
        fs::write(&file, r#"{"agent": "masa depan"}"#).unwrap();
        let (settings, problem) = load(temp.path());
        assert_eq!((settings.agent(), problem), (None, None));
        // Nol berarti tanpa jeda sama sekali.
        for unknown in [0, 7, u64::MAX] {
            fs::write(&file, format!(r#"{{"auto_fetch": {unknown}}}"#)).unwrap();
            let (settings, problem) = load(temp.path());
            assert_eq!((settings.auto_fetch(), problem), (None, None));
        }
    }

    #[test]
    fn settings_from_another_version_are_kept() {
        let temp = tempfile::TempDir::new().unwrap();
        let file = temp.path().join(FILE);
        fs::write(&file, r#"{"theme": {"name": "gelap"}, "agent": "claude"}"#).unwrap();
        load(temp.path()).0.set_agent(Some(Agent::Hermes)).unwrap();
        let text = fs::read_to_string(&file).unwrap();
        let saved: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(saved["theme"]["name"], "gelap");
        assert_eq!(saved["agent"], "hermes");
    }

    #[test]
    fn a_choice_that_was_not_saved_does_not_apply() {
        let temp = tempfile::TempDir::new().unwrap();
        let blocked = temp.path().join("file");
        fs::write(&blocked, "").unwrap();
        for folder in [None, Some(blocked.join("di dalam file"))] {
            let (mut settings, _) = Settings::load(folder);
            let reason = settings.set_agent(Some(Agent::Claude)).unwrap_err();
            assert!(reason.contains("could not be saved"), "{reason}");
            assert_eq!(settings.agent(), None);
        }
    }
}
