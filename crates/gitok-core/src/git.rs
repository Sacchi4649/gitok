use std::{
    ffi::OsStr,
    fmt, fs,
    io::{self, ErrorKind, Read as _, Seek as _, Write as _},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Output, Stdio},
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{self, Receiver},
    },
    thread,
    time::{Duration, Instant},
};

use crate::{cancel::Cancel, environment};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitError {
    /// Tidak ada program `git` di PATH.
    NotInstalled,
    /// Program `git` ada tetapi tidak bisa dijalankan.
    Unavailable(String),
    /// Folder yang dibuka bukan bagian dari repo git.
    NotARepository(PathBuf),
    /// Git berjalan tetapi gagal; isinya pesan dari git.
    Failed(String),
    /// Dihentikan atas permintaan pengguna; isinya akibat yang perlu diketahui.
    Cancelled(&'static str),
    /// Keluaran git tidak sesuai format yang diharapkan.
    Unexpected(String),
}

impl fmt::Display for GitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotInstalled => {
                f.write_str("Git was not found on this computer. Install it, then reopen Gitok.")
            }
            Self::Unavailable(reason) => write!(f, "Git could not be started: {reason}"),
            Self::NotARepository(path) => {
                write!(f, "{} is not a git repository.", path.display())
            }
            Self::Failed(message) => f.write_str(message),
            Self::Cancelled(effect) => f.write_str(effect),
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
        // GPG akan bertanya di terminal ini walau git sudah dilepaskan darinya.
        .env_remove("GPG_TTY")
        // Tidak ada terminal untuk menjawab: gagal saja daripada menggantung.
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null());
    if let Some(path) = environment::path() {
        command.env("PATH", path);
    }
    environment::detach(&mut command);
    environment::refuse_questions(&mut command);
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
    match error.kind() {
        ErrorKind::NotFound => GitError::NotInstalled,
        _ => GitError::Unavailable(error.to_string()),
    }
}

/// Jalan keluar bila git atau alat yang dipanggilnya perlu bertanya. Gitok
/// tidak punya terminal untuk itu, jadi yang tersisa hanya pesan galatnya.
fn advice(message: &str) -> Option<&'static str> {
    let has = |parts: &[&str]| parts.iter().any(|part| message.contains(part));
    if has(&["terminal prompts disabled", "Authentication failed for"]) {
        Some(
            "Gitok cannot ask for a password. Set up a Git credential helper or sign in once from \
             a terminal, then retry.",
        )
    } else if has(&["Host key verification failed"]) {
        Some("This server is not known yet. Connect to it once from a terminal, then retry.")
    } else if has(&["Permission denied (publickey"]) {
        Some(
            "The server did not accept an SSH key. If yours has a passphrase, add it with ssh-add \
             first, then retry.",
        )
    } else if has(&[
        "gpg failed to sign",
        "Enter passphrase for",
        "incorrect passphrase supplied",
    ]) {
        Some(
            "The commit could not be signed. If your key has a passphrase, unlock it once from a \
             terminal, then retry.",
        )
    } else if has(&["/dev/tty"]) {
        Some("A hook or tool asked a question that Gitok cannot answer. Run this from a terminal.")
    } else {
        None
    }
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
    let mut command = command(dir);
    command.args(args);
    finish(run(command, &input, None)?).map(drop)
}

/// Seperti [`write`], tetapi berhenti bila `cancel` diminta. Hanya untuk
/// perintah yang aman dihentikan kapan saja. `cancelled` menjelaskan apa
/// akibatnya bagi pengguna.
pub(crate) fn write_until<I, S>(
    dir: &Path,
    args: I,
    input: Vec<u8>,
    cancel: &Cancel,
    cancelled: &'static str,
) -> Result<(), GitError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    if cancel.is_requested() {
        return Err(GitError::Cancelled(cancelled));
    }
    let mut command = command(dir);
    command.args(args);
    environment::own_group(&mut command);
    let output = run(command, &input, Some(cancel))?;
    // Permintaan yang datang terlambat tidak mengubah hasilnya.
    if !output.status.success() && cancel.is_requested() {
        return Err(GitError::Cancelled(cancelled));
    }
    finish(output).map(drop)
}

fn run(mut command: Command, input: &[u8], cancel: Option<&Cancel>) -> Result<Output, GitError> {
    if !input.is_empty() {
        command.stdin(complete(input).map_err(unavailable)?);
    }
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(unavailable)?;
    let stdout = child.stdout.take().map(Collected::start);
    let stderr = child.stderr.take().map(Collected::start);
    let status = wait(&mut child, cancel).map_err(unavailable)?;
    Ok(Output {
        status,
        stdout: stdout.map(Collected::finish).unwrap_or_default(),
        stderr: stderr.map(Collected::finish).unwrap_or_default(),
    })
}

/// Masukan yang sudah lengkap sebelum git dijalankan. Lewat pipa, git yang
/// ditinggal mati oleh Gitok akan mengira potongan yang diterimanya sudah
/// semuanya: pesan commit terpotong, atau path terakhir menjadi nama folder dan
/// seluruh isinya ikut dibuang.
fn complete(input: &[u8]) -> io::Result<Stdio> {
    let mut file = tempfile::tempfile()?;
    file.write_all(input)?;
    file.rewind()?;
    Ok(file.into())
}

/// Tunggu sampai selesai, atau hentikan bila diminta.
fn wait(child: &mut Child, cancel: Option<&Cancel>) -> io::Result<ExitStatus> {
    /// Git biasanya berhenti seketika. Yang menahannya adalah hook atau alat
    /// lain yang mengabaikan permintaan.
    const PATIENCE: Duration = Duration::from_secs(5);
    const LONGEST: Duration = Duration::from_millis(50);

    let Some(cancel) = cancel else {
        return child.wait();
    };
    let mut pause = Duration::from_millis(1);
    let mut asked = None;
    loop {
        if let Some(status) = child.try_wait()? {
            // Git berhenti lebih dulu daripada hook yang mengabaikan permintaan.
            #[cfg(unix)]
            if let Some(time) = asked {
                environment::stop_rest(child, time + PATIENCE);
            }
            return Ok(status);
        }
        match asked {
            None if cancel.is_requested() => {
                environment::stop(child, false);
                asked = Some(Instant::now());
            }
            Some(time) if time.elapsed() > PATIENCE => {
                environment::stop(child, true);
                return child.wait();
            }
            _ => {}
        }
        thread::sleep(pause);
        pause = (pause * 2).min(LONGEST);
    }
}

/// Keluaran sebuah proses, dibaca sambil prosesnya berjalan.
struct Collected {
    bytes: Arc<Mutex<Vec<u8>>>,
    done: Receiver<()>,
}

impl Collected {
    fn start(mut source: impl io::Read + Send + 'static) -> Self {
        let bytes = Arc::new(Mutex::new(Vec::new()));
        let (sender, done) = mpsc::channel();
        let target = bytes.clone();
        thread::spawn(move || {
            let mut chunk = [0; 8192];
            loop {
                match source.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(length) => target
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .extend_from_slice(&chunk[..length]),
                    Err(error) if error.kind() == ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
            let _ = sender.send(());
        });
        Self { bytes, done }
    }

    /// Dipanggil setelah prosesnya selesai. Program latar belakang yang
    /// dijalankan hook bisa menahan keluarannya tetap terbuka, dan itu bukan
    /// alasan untuk ikut menunggunya.
    fn finish(self) -> Vec<u8> {
        const LEFTOVERS: Duration = Duration::from_millis(500);
        let _ = self.done.recv_timeout(LEFTOVERS);
        std::mem::take(&mut *self.bytes.lock().unwrap_or_else(PoisonError::into_inner))
    }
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
    Err(GitError::Failed(match advice(&message) {
        Some(advice) => format!("{advice}\n{message}"),
        None => message,
    }))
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
    fn only_failures_that_need_an_answer_get_advice() {
        for (message, expected) in [
            (
                "fatal: could not read Username for 'https://x': terminal prompts disabled",
                "credential helper",
            ),
            (
                "Permission denied (publickey).\nfatal: Could not read",
                "ssh-add",
            ),
            (
                "error: Enter passphrase for \"/k\": \n\nfatal: failed to write commit object",
                "could not be signed",
            ),
        ] {
            assert!(advice(message).unwrap().contains(expected), "{message}");
        }
        assert_eq!(advice("fatal: failed to write commit object"), None);
        assert_eq!(advice("nothing to commit, working tree clean"), None);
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
