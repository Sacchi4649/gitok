//! Pilihan pengguna, disimpan di `settings.json` dan berlaku antar-sesi.

use std::{
    fs,
    io::{self, ErrorKind, Write as _},
    path::{Path, PathBuf},
};

use gitok_core::Agent;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

const FILE: &str = "settings.json";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Content {
    /// [`Agent::id`]; `None` berarti tanpa AI.
    agent: Option<String>,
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

    /// Yang gagal disimpan tidak berlaku, supaya tidak berubah lagi sendiri
    /// saat Gitok dibuka kembali.
    pub(crate) fn set_agent(&mut self, agent: Option<Agent>) -> Result<(), String> {
        let content = Content {
            agent: agent.map(|agent| agent.id().into()),
            ..self.content.clone()
        };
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
