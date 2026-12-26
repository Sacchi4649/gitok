//! Auto Commit: satu klik untuk menyusun pesan lalu commit.
//!
//! Terdiri dari beberapa tindakan yang bergantian. Yang pertama membekukan
//! perubahannya. Bila memakai agent, yang kedua menunggu pesannya, tanpa menahan
//! stage dan tindakan lain di repo yang sama. Yang terakhir menjalankan commit,
//! dan berhenti bila sementara itu ada yang berubah.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use gitok_core::{Agent, AgentError, Cancel, GitError, Proposal, RepoStatus, Scope};
use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, Window,
    component::{ActiveTheme as _, h_flex},
    div,
};

use super::{
    Gitok,
    queue::{Action, Outcome},
};
use crate::{
    components::{button, hint, link},
    theme,
};

const CHANGED: &str = "Nothing was committed, because this repository has changed since it was \
                       shown. Check the changes, then try again.";

/// Bekukan perubahan di `repo`. `scope` adalah cakupan yang dilihat pengguna saat
/// menekan tombolnya.
pub(super) fn prepare(
    repo: &Path,
    scope: Scope,
    agent: Option<Agent>,
) -> Result<Outcome, GitError> {
    let proposal = Proposal::new(repo)?;
    if proposal.scope() != scope {
        return Err(GitError::Failed(CHANGED.into()));
    }
    Ok(Outcome::Continue(Box::new(match agent {
        None => Action::CommitProposal {
            message: proposal.plain_message(),
            proposal: Arc::new(proposal),
        },
        Some(agent) => Action::Write {
            agent,
            changes: proposal.details(repo)?.into(),
            proposal: Arc::new(proposal),
        },
    })))
}

/// Minta `agent` menulis pesan untuk `proposal`.
pub(super) fn write(
    agent: Agent,
    proposal: &Arc<Proposal>,
    changes: &str,
    cancel: &Cancel,
) -> Result<Outcome, GitError> {
    let program = agent.find().ok_or(AgentError::NotInstalled(agent));
    let answer =
        program.and_then(|program| agent.write_message(&program, changes, cancel, Agent::TIMEOUT));
    match answer {
        Ok(message) => Ok(Outcome::Continue(Box::new(Action::CommitProposal {
            proposal: proposal.clone(),
            message,
        }))),
        Err(AgentError::Cancelled) => Err(GitError::Cancelled(
            "Auto Commit was cancelled. Nothing was committed.",
        )),
        // Tidak beralih ke pesan tanpa AI: itu keputusan pengguna.
        Err(error) => Ok(Outcome::NoMessage(format!(
            "{error}\nNothing was committed."
        ))),
    }
}

/// Yang ikut di-commit, atau alasan belum bisa.
fn coverage(status: &RepoStatus) -> &'static str {
    match Scope::of(status) {
        Ok(Scope::Staged) => "Auto Commit takes only what is staged",
        Ok(Scope::Tracked) => "Auto Commit takes every change except new files",
        Err(reason) => reason,
    }
}

impl Gitok {
    /// Auto Commit di `repo` menurut keadaannya sekarang.
    fn new_auto_commit(&self, repo: &Path, agent: Option<Agent>) -> Option<Action> {
        let status = self.project.workspace()?.find(repo)?.status()?;
        // Bila tidak ada cakupannya, `rules` yang menolak dan menjelaskannya.
        let scope = Scope::of(status).unwrap_or(Scope::Staged);
        Some(Action::Prepare { scope, agent })
    }

    pub(super) fn auto_commit(
        &mut self,
        repo: PathBuf,
        agent: Option<Agent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(action) = self.new_auto_commit(&repo, agent) {
            self.act(repo, action, window, cx);
        }
    }

    pub(super) fn render_auto_commit_button(
        &self,
        repo: &Path,
        status: &RepoStatus,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let agent = self.settings.agent();
        let blocked = self
            .new_auto_commit(repo, agent)
            .and_then(|action| self.refusal_of(repo, &action));
        let button = button("auto-commit", "Auto Commit", blocked.is_none(), cx);
        if let Some(reason) = blocked {
            return hint(button, reason);
        }
        let repo = repo.to_owned();
        let tip = format!("{}. {}.", coverage(status), self.writer());
        hint(button, tip).on_click(cx.listener(
            move |this, event: &gpui_kit::ClickEvent, window, cx| {
                // Klik kedua dari klik ganda bisa datang setelah commit pertama
                // selesai, lalu ikut memasukkan perubahan yang sengaja disisakan.
                if event.click_count() < 2 {
                    this.auto_commit(repo.clone(), agent, window, cx);
                }
            },
        ))
    }

    /// Siapa yang menulis pesannya, dan apa yang dikirim ke sana.
    fn writer(&self) -> String {
        match self.settings.agent() {
            None => "The message is written without AI".into(),
            Some(agent) => format!(
                "The diff is sent to {}, which writes the message",
                agent.name()
            ),
        }
    }

    /// Yang akan terjadi, terlihat sebelum tombolnya ditekan.
    pub(super) fn render_auto_commit_note(
        &self,
        status: &RepoStatus,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let text = match Scope::of(status) {
            Ok(_) => format!("{}  ·  {}", coverage(status), self.writer()),
            Err(reason) => format!("Auto Commit is off. {reason}"),
        };
        h_flex()
            .pt_1()
            .gap_2()
            .text_size(theme::SMALL)
            .text_color(cx.theme().muted_foreground)
            .child(div().min_w_0().truncate().child(text))
            .child(
                link("change-agent", "Change", cx)
                    .on_click(cx.listener(|this, _, _, cx| this.open_settings(cx))),
            )
            .into_any_element()
    }
}
