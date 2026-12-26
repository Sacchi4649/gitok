use std::{
    ffi::OsStr,
    fmt, fs,
    io::{Read as _, Write as _},
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    thread,
};

use crate::environment;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitError {
    /// Program `git` tidak bisa dijalankan.
    Unavailable(String),
    /// Folder yang dibuka bukan bagian dari repo git.
    NotARepository(PathBuf),
    /// Git berjalan tetapi gagal; isinya pesan dari git.
    Failed(String),
    /// Keluaran git tidak sesuai format yang diharapkan.
    Unexpected(String),
}

impl fmt::Display for GitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(reason) => write!(f, "Git could not be started: {reason}"),
            Self::NotARepository(path) => {
                write!(f, "{} is not a git repository.", path.display())
            }
            Self::Failed(message) => f.write_str(message),
            Self::Unexpected(detail) => write!(f, "Unexpected output from git: {detail}"),
        }
    }
}

impl std::error::Error for GitError {}

/// Perintah git di dalam `dir`, terisolasi dari environment pemanggil.
fn command(dir: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .arg("--no-pager")
        .arg("-C")
        .arg(dir)
        // Variabel ini ter-set bila Gitok dijalankan dari hook atau alias git,
        // dan akan mengarahkan semua perintah ke repo yang salah.
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_PREFIX")
        // Tidak ada terminal untuk menjawab: gagal saja daripada menggantung.
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null());
    if let Some(path) = environment::path() {
        command.env("PATH", path);
    }
    // Dari terminal, ssh akan bertanya di sana dan menunggu selamanya, padahal
    // pengguna sedang melihat jendela Gitok.
    if environment::in_terminal() && std::env::var_os("SSH_ASKPASS").is_none() {
        command
            .env("SSH_ASKPASS", "false")
            .env("SSH_ASKPASS_REQUIRE", "force");
    }
    command
}

/// Perintah yang hanya membaca. Tidak mengambil lock opsional, supaya tidak
/// bertabrakan dengan git yang dijalankan pengguna.
fn reader(dir: &Path) -> Command {
    let mut command = command(dir);
    command
        .env("GIT_OPTIONAL_LOCKS", "0")
        // Pesan galat dicocokkan dalam bahasa Inggris. Tidak dipasang pada
        // perintah yang menulis, karena akan ikut diwarisi oleh hook.
        .env("LC_ALL", "C");
    command
}

fn unavailable(error: std::io::Error) -> GitError {
    GitError::Unavailable(error.to_string())
}

/// Baca keluaran git mentah (path di git tidak selalu UTF-8).
pub(crate) fn read<I, S>(dir: &Path, args: I) -> Result<Vec<u8>, GitError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    finish(reader(dir).args(args).output().map_err(unavailable)?)
}

/// Jumlah commit di sebuah rentang `git rev-list`.
pub(crate) fn count<'a>(
    dir: &Path,
    range: impl IntoIterator<Item = &'a str>,
) -> Result<u32, GitError> {
    let arguments = ["rev-list", "--count"]
        .into_iter()
        .chain(range)
        .chain(["--"]);
    let output = read(dir, arguments)?;
    let text = String::from_utf8_lossy(&output);
    text.trim()
        .parse()
        .map_err(|_| GitError::Unexpected(text.trim().to_owned()))
}

/// Seperti [`read`], tetapi berhenti dan mengembalikan `None` begitu
/// keluarannya melebihi `limit` byte. `differs` menerima kode keluar 1, yang
/// oleh `git diff --no-index` dipakai untuk "berbeda".
pub(crate) fn read_up_to<I, S>(
    dir: &Path,
    args: I,
    limit: usize,
    differs: bool,
) -> Result<Option<Vec<u8>>, GitError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let mut child = reader(dir)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(unavailable)?;
    let (mut output, mut errors) = (child.stdout.take(), child.stderr.take());
    let (stdout, stderr) = thread::scope(|scope| {
        let errors = scope.spawn(move || {
            let mut stderr = Vec::new();
            if let Some(errors) = &mut errors {
                let _ = errors.read_to_end(&mut stderr);
            }
            stderr
        });
        let mut stdout = Vec::new();
        if let Some(output) = output.take() {
            let _ = output.take(limit as u64 + 1).read_to_end(&mut stdout);
        }
        if stdout.len() > limit {
            let _ = child.kill();
        }
        (stdout, errors.join().unwrap_or_default())
    });
    let status = child.wait().map_err(unavailable)?;
    if stdout.len() > limit {
        return Ok(None);
    }
    // Kode 1 juga dipakai bila filenya tidak bisa dibaca; saat itu tidak ada
    // keluaran sama sekali.
    if differs && status.code() == Some(1) && !stdout.is_empty() {
        return Ok(Some(stdout));
    }
    finish(Output {
        status,
        stdout,
        stderr,
    })
    .map(Some)
}

/// Jalankan git yang mengubah repo, dengan `input` sebagai stdin.
pub(crate) fn write<I, S>(dir: &Path, args: I, input: Vec<u8>) -> Result<(), GitError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let mut child = command(dir)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(unavailable)?;
    let stdin = child.stdin.take();
    // Di thread sendiri: git bisa mulai menulis keluaran sebelum habis membaca.
    let output = thread::scope(|scope| {
        scope.spawn(move || {
            // Gagal menulis berarti git sudah berhenti; alasannya ada di stderr.
            let _ = stdin.map(|mut stdin| stdin.write_all(&input));
        });
        child.wait_with_output()
    });
    finish(output.map_err(unavailable)?).map(drop)
}

fn finish(output: Output) -> Result<Vec<u8>, GitError> {
    if output.status.success() {
        return Ok(output.stdout);
    }
    // Sebagian alasan ditulis ke stdout, misalnya "nothing to commit".
    let message = [&output.stderr, &output.stdout]
        .map(|text| String::from_utf8_lossy(text).trim().to_owned())
        .into_iter()
        .find(|text| !text.is_empty())
        .unwrap_or_else(|| format!("git exited with {}", output.status));
    Err(GitError::Failed(message))
}

/// Ada file yang bentrok dan belum dibereskan.
pub(crate) fn has_conflicts(repo: &Path) -> bool {
    read(repo, ["ls-files", "--unmerged", "-z"]).is_ok_and(|output| !output.is_empty())
}

/// Folder tempat git menyimpan keadaan repo. Pada submodule dan worktree,
/// `.git` adalah file yang menunjuk ke folder itu.
pub(crate) fn directory(repo: &Path) -> PathBuf {
    let git = repo.join(".git");
    match fs::read(&git) {
        Ok(content) => {
            let mut target = content.strip_prefix(b"gitdir: ").unwrap_or(&content);
            // Hanya akhir barisnya: nama folder boleh diakhiri spasi.
            while let [rest @ .., b'\n' | b'\r'] = target {
                target = rest;
            }
            repo.join(path_from_bytes(target))
        }
        Err(_) => git,
    }
}

/// `path` persis seperti yang dikenal git, untuk dikirim kembali kepadanya.
#[cfg(unix)]
pub(crate) fn path_bytes(path: &Path) -> Result<Vec<u8>, GitError> {
    use std::os::unix::ffi::OsStrExt as _;
    Ok(path.as_os_str().as_bytes().to_vec())
}

#[cfg(not(unix))]
pub(crate) fn path_bytes(path: &Path) -> Result<Vec<u8>, GitError> {
    exact_text(path)
}

/// Di luar Unix, nama yang bukan UTF-8 dibaca [`path_from_bytes`] dengan
/// karakter pengganti. Itu cukup untuk ditampilkan, tetapi bila dikirim kembali
/// bisa menunjuk ke file yang salah.
#[cfg(any(not(unix), test))]
fn exact_text(path: &Path) -> Result<Vec<u8>, GitError> {
    match path.to_str() {
        Some(text) if !text.contains(char::REPLACEMENT_CHARACTER) => Ok(text.into()),
        _ => Err(GitError::Failed(format!(
            "The name of {} cannot be represented on this system, so nothing was changed.",
            path.display()
        ))),
    }
}

#[cfg(unix)]
pub(crate) fn path_from_bytes(bytes: &[u8]) -> PathBuf {
    use std::os::unix::ffi::OsStrExt as _;
    PathBuf::from(OsStr::from_bytes(bytes))
}

#[cfg(not(unix))]
pub(crate) fn path_from_bytes(bytes: &[u8]) -> PathBuf {
    PathBuf::from(String::from_utf8_lossy(bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_lost_information_are_never_sent_back() {
        assert_eq!(exact_text("é/a b".as_ref()), Ok("é/a b".into()));
        let lossy = String::from_utf8_lossy(b"caf\xe9.txt").into_owned();
        assert!(exact_text(lossy.as_ref()).is_err());
    }

    #[test]
    fn the_git_folder_keeps_spaces_in_its_name() {
        let temp = tempfile::TempDir::new().unwrap();
        for (content, expected) in [
            ("gitdir: ../data/sub \n", "../data/sub "),
            ("gitdir: ../data/sub\r\n", "../data/sub"),
            ("gitdir: ../data/sub", "../data/sub"),
        ] {
            fs::write(temp.path().join(".git"), content).unwrap();
            assert_eq!(directory(temp.path()), temp.path().join(expected));
        }
    }
}
