//! Pilihan pengguna, disimpan di `settings.json` dan berlaku antar-sesi.

use std::{
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use gitok_core::{Agent, PullStrategy};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{platform::programs::Kind, storage};

const FILE: &str = "settings.json";

/// Pilihan jeda Auto Fetch, dalam menit.
pub(crate) const AUTO_FETCH: [u64; 3] = [5, 15, 60];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Scheme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum FontSize {
    Small,
    #[default]
    Default,
    Large,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Appearance {
    pub(crate) theme: Scheme,
    pub(crate) font: FontSize,
}

#[derive(Clone, Copy)]
pub(crate) enum Panel {
    Sidebar,
    Files,
}

impl Panel {
    pub(crate) fn limits(self) -> (f32, f32) {
        match self {
            Self::Sidebar => (158., 380.),
            Self::Files => (160., 600.),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Content {
    appearance: Appearance,
    sidebar_width: Option<f32>,
    files_width: Option<f32>,
    split_diff: bool,
    /// [`Agent::id`]; `None` berarti tanpa AI.
    agent: Option<String>,
    /// Bila tidak, preferensi sistem yang berlaku.
    reduce_motion: bool,
    /// Dalam menit; `None` berarti dimatikan.
    auto_fetch: Option<u64>,
    /// Jangan buka proyek terakhir saat Gitok dijalankan.
    starts_empty: bool,
    /// Pengenal programnya. `None` berarti yang pertama ditemukan.
    terminal: Option<String>,
    editor: Option<String>,
    /// [`Pull`] sebagai teks; nilai lain berarti [`Pull::Git`].
    pull: Option<String>,
    /// Program git pilihan pengguna; `None` berarti yang pertama di PATH.
    git: Option<String>,
    /// Milik versi Gitok lain. Disimpan kembali apa adanya.
    #[serde(flatten)]
    others: Map<String, Value>,
}

/// Cara pull menggabungkan commit remote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pull {
    /// Ikuti pengaturan git di repo itu.
    Git,
    Merge,
    Rebase,
    FastForward,
}

impl Pull {
    pub(crate) fn strategy(self) -> Option<PullStrategy> {
        match self {
            Self::Git => None,
            Self::Merge => Some(PullStrategy::Merge),
            Self::Rebase => Some(PullStrategy::Rebase),
            Self::FastForward => Some(PullStrategy::FastForward),
        }
    }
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
        let (content, problem) = match folder.as_deref().map(|folder| storage::read(folder, FILE)) {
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

    pub(crate) fn appearance(&self) -> Appearance {
        self.content.appearance
    }

    pub(crate) fn set_appearance(&mut self, appearance: Appearance) -> Result<(), String> {
        self.save(Content {
            appearance,
            ..self.content.clone()
        })
    }

    pub(crate) fn split_diff(&self) -> bool {
        self.content.split_diff
    }

    pub(crate) fn set_split_diff(&mut self, split_diff: bool) -> Result<(), String> {
        self.save(Content {
            split_diff,
            ..self.content.clone()
        })
    }

    pub(crate) fn width(&self, panel: Panel) -> f32 {
        let width = match panel {
            Panel::Sidebar => self.content.sidebar_width.unwrap_or(210.),
            Panel::Files => self.content.files_width.unwrap_or(250.),
        };
        let (min, max) = panel.limits();
        width.clamp(min, max)
    }

    pub(crate) fn set_width(&mut self, panel: Panel, width: f32) -> Result<(), String> {
        let mut content = self.content.clone();
        match panel {
            Panel::Sidebar => content.sidebar_width = Some(width),
            Panel::Files => content.files_width = Some(width),
        }
        self.save(content)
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

    /// Buka proyek terakhir saat Gitok dijalankan tanpa menyebut folder.
    pub(crate) fn reopens_last(&self) -> bool {
        !self.content.starts_empty
    }

    pub(crate) fn set_reopen_last(&mut self, reopens_last: bool) -> Result<(), String> {
        self.save(Content {
            starts_empty: !reopens_last,
            ..self.content.clone()
        })
    }

    /// Pengenal terminal atau editor pilihan pengguna.
    pub(crate) fn program(&self, kind: Kind) -> Option<&str> {
        match kind {
            Kind::Terminal => self.content.terminal.as_deref(),
            Kind::Editor => self.content.editor.as_deref(),
        }
    }

    pub(crate) fn set_program(&mut self, kind: Kind, id: &str) -> Result<(), String> {
        let mut content = self.content.clone();
        match kind {
            Kind::Terminal => content.terminal = Some(id.to_owned()),
            Kind::Editor => content.editor = Some(id.to_owned()),
        }
        self.save(content)
    }

    /// Cara pull menggabungkan commit remote.
    pub(crate) fn pull(&self) -> Pull {
        match self.content.pull.as_deref() {
            Some("merge") => Pull::Merge,
            Some("rebase") => Pull::Rebase,
            Some("fastforward") => Pull::FastForward,
            _ => Pull::Git,
        }
    }

    pub(crate) fn set_pull(&mut self, pull: Pull) -> Result<(), String> {
        let pull = match pull {
            Pull::Git => None,
            Pull::Merge => Some("merge"),
            Pull::Rebase => Some("rebase"),
            Pull::FastForward => Some("fastforward"),
        };
        self.save(Content {
            pull: pull.map(str::to_owned),
            ..self.content.clone()
        })
    }

    /// Program git pilihan pengguna; `None` berarti `git` di PATH.
    pub(crate) fn git_program(&self) -> Option<PathBuf> {
        self.content
            .git
            .as_deref()
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    }

    pub(crate) fn set_git_program(&mut self, program: Option<&Path>) -> Result<(), String> {
        let git = program
            .map(|path| {
                path.to_str()
                    .filter(|_| path.is_absolute())
                    .map(str::to_owned)
                    .ok_or("Choose an absolute UTF-8 path to Git.")
            })
            .transpose()?;
        self.save(Content {
            git,
            ..self.content.clone()
        })
    }

    /// Yang gagal disimpan tidak berlaku, supaya tidak berubah lagi sendiri
    /// saat Gitok dibuka kembali.
    fn save(&mut self, content: Content) -> Result<(), String> {
        let saved = match &self.folder {
            Some(folder) => storage::write(folder, FILE, &content),
            None => Err(io::Error::other("The settings folder is unknown.")),
        };
        saved.map_err(|error| format!("Your choice could not be saved. {error}"))?;
        self.content = content;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use super::*;

    fn load(folder: &Path) -> (Settings, Option<String>) {
        Settings::load(Some(folder.to_owned()))
    }

    #[test]
    fn appearance_and_panel_widths_survive_restart_and_respect_limits() {
        let temp = tempfile::TempDir::new().unwrap();
        let (mut settings, _) = load(temp.path());
        assert_eq!(settings.appearance(), Appearance::default());
        assert!(!settings.split_diff());
        assert_eq!(settings.width(Panel::Sidebar), 210.);
        assert_eq!(settings.width(Panel::Files), 250.);
        let appearance = Appearance {
            theme: Scheme::Dark,
            font: FontSize::Large,
        };
        settings.set_appearance(appearance).unwrap();
        settings.set_split_diff(true).unwrap();
        settings.set_width(Panel::Sidebar, 254.5).unwrap();
        settings.set_width(Panel::Files, 314.).unwrap();
        let (mut saved, problem) = load(temp.path());
        assert_eq!(problem, None);
        assert_eq!(saved.appearance(), appearance);
        assert!(saved.split_diff());
        assert_eq!(saved.width(Panel::Sidebar), 254.5);
        assert_eq!(saved.width(Panel::Files), 314.);
        saved.set_width(Panel::Sidebar, -1.).unwrap();
        saved.set_width(Panel::Files, 12345.).unwrap();
        let (saved, _) = load(temp.path());
        assert_eq!(saved.width(Panel::Sidebar), 158.);
        assert_eq!(saved.width(Panel::Files), 600.);
    }

    #[test]
    fn the_choice_is_still_there_next_time() {
        let temp = tempfile::TempDir::new().unwrap();
        let folder = temp.path().join("not created yet");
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
            assert_eq!(
                saved.agent(),
                Some(Agent::Claude),
                "should remain unchanged"
            );
        }
        assert!(settings.reopens_last(), "default");
        for reopens_last in [false, true] {
            settings.set_reopen_last(reopens_last).unwrap();
            assert_eq!(load(&folder).0.reopens_last(), reopens_last);
        }
        for (kind, id) in [(Kind::Terminal, "kitty"), (Kind::Editor, "zed")] {
            assert_eq!(settings.program(kind), None);
            settings.set_program(kind, id).unwrap();
        }
        let saved = load(&folder).0;
        assert_eq!(saved.program(Kind::Terminal), Some("kitty"));
        assert_eq!(saved.program(Kind::Editor), Some("zed"));
        assert_eq!(
            settings.auto_fetch(),
            None,
            "must not turn on automatically"
        );
        for minutes in AUTO_FETCH.map(Some).into_iter().chain([None]) {
            settings.set_auto_fetch(minutes).unwrap();
            let expected = minutes.map(|minutes| Duration::from_secs(minutes * 60));
            assert_eq!(load(&folder).0.auto_fetch(), expected);
        }
        assert_eq!(settings.pull(), Pull::Git, "default");
        for pull in [Pull::Merge, Pull::Rebase, Pull::FastForward, Pull::Git] {
            settings.set_pull(pull).unwrap();
            assert_eq!(load(&folder).0.pull(), pull);
        }
        let custom = folder.join("git bin").join("git");
        settings.set_git_program(Some(&custom)).unwrap();
        assert!(settings.set_git_program(Some(Path::new("./git"))).is_err());
        assert_eq!(load(&folder).0.git_program(), Some(custom));
        settings.set_git_program(None).unwrap();
        assert_eq!(load(&folder).0.git_program(), None);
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
        fs::write(&file, r#"{"agent": "future"}"#).unwrap();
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
        fs::write(&file, r#"{"theme": {"name": "dark"}, "agent": "claude"}"#).unwrap();
        load(temp.path()).0.set_agent(Some(Agent::Hermes)).unwrap();
        let text = fs::read_to_string(&file).unwrap();
        let saved: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(saved["theme"]["name"], "dark");
        assert_eq!(saved["agent"], "hermes");
    }

    #[test]
    fn a_choice_that_was_not_saved_does_not_apply() {
        let temp = tempfile::TempDir::new().unwrap();
        let blocked = temp.path().join("file");
        fs::write(&blocked, "").unwrap();
        for folder in [None, Some(blocked.join("inside a file"))] {
            let (mut settings, _) = Settings::load(folder);
            let reason = settings.set_agent(Some(Agent::Claude)).unwrap_err();
            assert!(reason.contains("could not be saved"), "{reason}");
            assert_eq!(settings.agent(), None);
        }
    }
}
