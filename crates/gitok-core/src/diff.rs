use std::{ffi::OsStr, fs, path::Path};

use crate::{
    git::{self, GitError},
    history::Commit,
    status::{Area, Change, ChangeKind},
};

/// Patch yang lebih besar dari ini hampir pasti file buatan mesin, dan terlalu
/// berat untuk ditampilkan.
const LIMIT: usize = 4 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Diff {
    /// Patch git. Kosong bila isinya ternyata sama.
    Patch(String),
    TooLarge,
}

/// Perubahan satu file:
/// - di area stage: dibandingkan dengan commit terakhir;
/// - belum di-stage: dibandingkan dengan area stage;
/// - bentrok: dibandingkan dengan versi branch ini.
pub fn diff(repo: &Path, area: Area, change: &Change) -> Result<Diff, GitError> {
    raw(repo, area, change).map(Diff::new)
}

/// Patch untuk [`diff`] apa adanya; `None` bila terlalu besar.
pub(crate) fn raw(repo: &Path, area: Area, change: &Change) -> Result<Option<Vec<u8>>, GitError> {
    let untracked = change.kind == ChangeKind::Untracked;
    if untracked
        && area == Area::Unstaged
        && let Ok(target) = fs::read_link(repo.join(&change.path))
    {
        return Ok(Some(new_symlink(&change.path, &target)));
    }
    let command: &[&str] = match area {
        Area::Conflicts => &["diff", "--ours"],
        Area::Staged => &["diff", "--cached"],
        Area::Unstaged if untracked => &["diff", "--no-index"],
        Area::Unstaged => &["diff"],
    };
    read(repo, command, change)
}

/// Patch untuk symlink baru, sama seperti buatan git. `git diff --no-index`
/// mengikuti symlink yang menunjuk ke folder lalu gagal. Namanya tidak dikutip,
/// karena file baru tidak punya bagian yang bisa di-stage.
fn new_symlink(path: &Path, target: &Path) -> Vec<u8> {
    let (path, target) = (path.display(), target.display());
    format!(
        "diff --git a/{path} b/{path}\nnew file mode 120000\n--- /dev/null\n+++ b/{path}\n\
         @@ -0,0 +1 @@\n+{target}\n\\ No newline at end of file\n"
    )
    .into_bytes()
}

/// Perubahan satu file di sebuah commit atau stash.
pub fn commit_diff(repo: &Path, commit: &Commit, change: &Change) -> Result<Diff, GitError> {
    let mut command = vec!["diff-tree", "-r"];
    match commit.untracked() {
        // Hanya ada di stash, dan disimpan di commit tersendiri.
        Some(oid) if change.kind == ChangeKind::Untracked => {
            command.extend(["--root", "--no-commit-id", oid]);
        }
        _ => command.extend(commit.range()),
    }
    read(repo, &command, change).map(Diff::new)
}

fn read(repo: &Path, command: &[&str], change: &Change) -> Result<Option<Vec<u8>>, GitError> {
    // Git belum mengenal filenya, jadi dibandingkan dengan file kosong.
    let untracked = command.contains(&"--no-index");
    let mut arguments: Vec<&OsStr> = [
        "--literal-pathspecs",
        "-c",
        "core.quotePath=false",
        "-c",
        "diff.suppressBlankEmpty=false",
    ]
    .iter()
    .chain(command)
    .chain(&[
        // Konfigurasi pengguna tidak boleh mengubah bentuk patch.
        "--patch",
        "--unified=3",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--find-renames",
        "--src-prefix=a/",
        "--dst-prefix=b/",
        "--",
    ])
    .map(OsStr::new)
    .collect();
    if untracked {
        // Dikenali git sebagai teks di semua OS, termasuk Windows.
        arguments.push("/dev/null".as_ref());
    }
    arguments.extend(change.original.as_deref().map(Path::as_os_str));
    arguments.push(change.path.as_os_str());

    // `--no-index` keluar dengan kode 1 bila kedua file berbeda.
    git::read_up_to(repo, arguments, LIMIT, untracked)
}

impl Diff {
    fn new(output: Option<Vec<u8>>) -> Self {
        let Some(output) = output else {
            return Self::TooLarge;
        };
        let text = String::from_utf8_lossy(&output);
        // Baris ini mendahului patch file yang bentrok.
        let patch = match text.strip_prefix("* Unmerged path ") {
            Some(rest) => rest.split_once('\n').map_or("", |(_, patch)| patch),
            None => &text,
        };
        Self::Patch(patch.to_owned())
    }
}
