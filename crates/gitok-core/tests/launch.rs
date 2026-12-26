//! Git, hook, dan alat yang dipanggilnya harus berjalan sama, baik Gitok
//! dibuka dari Finder atau peluncur desktop maupun dari terminal.
#![cfg(unix)]

mod common;

use std::{
    ffi::{OsStr, OsString},
    fs,
    io::{BufRead as _, BufReader, Read as _, Write as _},
    net::TcpListener,
    os::unix::process::CommandExt as _,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use common::{commit, fetch, git, hook, repository, write};
use gitok_core::{Workspace, stage};
use tempfile::TempDir;

/// Environment hanya dibaca sekali per proses, jadi setiap keadaan dijalankan
/// di proses sendiri lewat tes [`probe`].
const REPO: &str = "GITOK_TEST_REPO";
const STEPS: &str = "GITOK_TEST_STEPS";
/// Jauh di atas yang dibutuhkan, tetapi tetap terbatas bila ada yang menunggu
/// jawaban.
const PATIENCE: Duration = Duration::from_secs(20);

#[test]
#[ignore = "dijalankan oleh tes lain di berkas ini"]
fn probe() {
    let (Some(repo), Ok(steps)) = (std::env::var_os(REPO), std::env::var(STEPS)) else {
        return;
    };
    let repo = PathBuf::from(repo);
    for step in steps.split(' ') {
        let result = match step {
            "stage" => Workspace::open(&repo)
                .and_then(|workspace| stage(&repo, &workspace.root().status().unwrap().unstaged)),
            "commit" => commit(&repo, "dari Gitok"),
            "fetch" => fetch(&repo),
            "open" => Workspace::open(&repo).map(drop),
            _ => unreachable!("{step}"),
        };
        match result {
            Ok(()) => println!("[{step}] ok"),
            Err(error) => println!("[{step}] gagal: {error}"),
        }
    }
}

struct Computer {
    home: TempDir,
    repo: TempDir,
}

impl Computer {
    fn new() -> Self {
        let this = Self {
            home: TempDir::new().unwrap(),
            repo: repository(&[("a.txt", b"awal\n")]),
        };
        fs::create_dir(this.tools()).unwrap();
        this
    }

    /// Hanya ada di PATH shell pengguna, seperti `/opt/homebrew/bin`.
    fn tools(&self) -> PathBuf {
        self.home.path().join("alat saya")
    }

    fn tool(&self, name: &str, script: &str) {
        hook(&self.tools().join(name), script);
    }

    fn log(&self) -> String {
        fs::read_to_string(self.home.path().join("log")).unwrap_or_default()
    }

    fn probe(&self, steps: &str) -> Command {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args(["--exact", "probe", "--ignored", "--nocapture"])
            .env_clear()
            .env("HOME", self.home.path())
            // Keychain dan pengaturan komputer ini tidak ikut diuji.
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env(REPO, self.repo.path())
            .env(STEPS, steps);
        command
    }

    /// Seperti dari Finder: tanpa `TERM`, dengan PATH bawaan sistem.
    fn on_desktop(&self, steps: &str) -> String {
        let shell = self.home.path().join("shell");
        // Argumen keempat adalah perintahnya, seperti pada `sh -l -i -c`.
        let script = format!(
            "PATH=\"{}:$PATH\"; export PATH; eval \"$4\"",
            self.tools().display()
        );
        hook(&shell, &script);
        let mut command = self.probe(steps);
        command
            .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
            .env("SHELL", shell);
        run(command)
    }

    /// Seperti diketik di terminal, dengan terminal sungguhan yang tidak pernah
    /// dijawab.
    fn in_terminal(&self, steps: &str) -> String {
        use rustix::{process, pty};
        let control = pty::openpt(pty::OpenptFlags::RDWR | pty::OpenptFlags::NOCTTY).unwrap();
        pty::grantpt(&control).unwrap();
        pty::unlockpt(&control).unwrap();
        let name = pty::ptsname(&control, Vec::new()).unwrap();
        let name = name.to_str().unwrap().to_owned();
        let terminal = fs::File::options().read(true).write(true).open(&name);
        let terminal = terminal.unwrap();

        let mut path = self.tools().into_os_string();
        path.push(":");
        path.push(std::env::var_os("PATH").unwrap());
        let mut command = self.probe(steps);
        command
            .env("TERM", "xterm")
            .env("GPG_TTY", name)
            .env("PATH", path);
        // SAFETY: keduanya hanya system call.
        unsafe {
            command.pre_exec(move || {
                process::setsid()?;
                process::ioctl_tiocsctty(&terminal)?;
                Ok(())
            });
        }
        run(command)
    }
}

/// Jalankan sampai selesai; gagal bila ternyata menunggu.
fn run(mut command: Command) -> String {
    let start = Instant::now();
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut output = String::new();
        let _ = stdout.read_to_string(&mut output);
        let _ = sender.send(output);
    });
    let output = receiver.recv_timeout(PATIENCE);
    let _ = child.kill();
    let _ = child.wait();
    output.unwrap_or_else(|_| panic!("masih menunggu setelah {:?}", start.elapsed()))
}

fn real_git() -> OsString {
    let output = Command::new("git").arg("--exec-path").output().unwrap();
    let folder = String::from_utf8(output.stdout).unwrap();
    Path::new(folder.trim()).join("git").into_os_string()
}

#[test]
fn tools_from_the_login_shell_are_used() {
    let computer = Computer::new();
    let dir = computer.repo.path();
    let git_program = real_git();
    computer.tool(
        "git",
        &format!(
            "echo git >>\"$HOME/log\"\nexec \"{}\" \"$@\"",
            git_program.display()
        ),
    );
    // Pengganti Git LFS, GPG, dan SSH: cukup membuktikan bahwa ditemukan.
    computer.tool(
        "git-lfs",
        "echo lfs >>\"$HOME/log\"\ncat >/dev/null\necho pointer",
    );
    computer.tool(
        "gpg",
        "echo gpg >>\"$HOME/log\"\ncat >/dev/null\necho '[GNUPG:] SIG_CREATED ' >&2\n\
         echo '-----BEGIN PGP SIGNATURE-----'\necho '-----END PGP SIGNATURE-----'",
    );
    computer.tool(
        "ssh",
        "echo ssh >>\"$HOME/log\"\nfor last; do :; done\nexec sh -c \"$last\"",
    );
    computer.tool("pemeriksa", "echo hook >>\"$HOME/log\"");
    hook(&dir.join(".git/hooks/pre-commit"), "exec pemeriksa");
    for (key, value) in [
        ("filter.lfs.clean", "git-lfs clean -- %f"),
        ("filter.lfs.smudge", "cat"),
        ("filter.lfs.required", "true"),
        ("commit.gpgsign", "true"),
    ] {
        git(dir, &["config", key, value]);
    }
    let origin = repository(&[("b.txt", b"dari remote\n")]);
    let url = format!("ssh://tes{}", origin.path().display());
    git(dir, &["remote", "add", "origin", &url]);
    write(dir, ".gitattributes", "*.bin filter=lfs\n");
    write(dir, "besar.bin", "isi asli\n");

    let output = computer.on_desktop("stage commit fetch");
    for step in ["stage", "commit", "fetch"] {
        assert!(output.contains(&format!("[{step}] ok")), "{output}");
    }
    let log = computer.log();
    for tool in ["git", "lfs", "hook", "gpg", "ssh"] {
        assert!(log.lines().any(|line| line == tool), "{tool}: {log}");
    }
    assert_eq!(git(dir, &["show", "HEAD:besar.bin"]), "pointer");
    assert!(git(dir, &["cat-file", "commit", "HEAD"]).contains("gpgsig"));
    git(dir, &["rev-parse", "origin/main"]);
}

/// Server yang meminta password; mengembalikan alamatnya dan `Authorization`
/// yang diterima.
fn private_server() -> (String, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/app.git", listener.local_addr().unwrap());
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let lines = BufReader::new(stream.try_clone().unwrap()).lines();
            let lines = lines.map_while(Result::ok);
            for line in lines.take_while(|line| !line.is_empty()) {
                if let Some(value) = line.strip_prefix("Authorization: ") {
                    let _ = sender.send(value.to_owned());
                }
            }
            let _ = stream.write_all(
                b"HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"tes\"\r\n\
                  Content-Length: 0\r\nConnection: close\r\n\r\n",
            );
        }
    });
    (url, receiver)
}

#[test]
fn passwords_come_from_the_credential_helper() {
    let computer = Computer::new();
    let dir = computer.repo.path();
    let (url, received) = private_server();
    git(dir, &["remote", "add", "origin", &url]);

    // Tanpa helper: pengguna diberi tahu caranya, bukan dibiarkan menunggu.
    for output in [computer.on_desktop("fetch"), computer.in_terminal("fetch")] {
        assert!(output.contains("credential helper"), "{output}");
    }
    assert!(received.try_recv().is_err());

    computer.tool(
        "git-credential-tes",
        "[ \"$1\" = get ] && printf 'username=tes\\npassword=rahasia\\n'",
    );
    git(dir, &["config", "credential.helper", "tes"]);
    computer.on_desktop("fetch");
    assert_eq!(received.try_recv().unwrap(), "Basic dGVzOnJhaGFzaWE=");
}

#[test]
fn questions_in_the_terminal_are_refused() {
    let computer = Computer::new();
    let dir = computer.repo.path();
    write(dir, "a.txt", "ubah\n");
    let pre_commit = dir.join(".git/hooks/pre-commit");
    hook(&pre_commit, "read jawaban </dev/tty");
    let output = computer.in_terminal("stage commit");
    assert!(output.contains("[commit] gagal"), "{output}");
    assert!(output.contains("from a terminal"), "{output}");

    // GPG membaca terminal yang disebut `GPG_TTY`, bukan `/dev/tty`.
    fs::remove_file(pre_commit).unwrap();
    computer.tool(
        "gpg",
        "[ -n \"$GPG_TTY\" ] && read sandi <\"$GPG_TTY\"\n\
         echo 'gpg: signing failed: Inappropriate ioctl for device' >&2\nexit 2",
    );
    git(dir, &["config", "commit.gpgsign", "true"]);
    let output = computer.in_terminal("commit");
    assert!(output.contains("could not be signed"), "{output}");

    // Begitu juga SSH yang meminta password atau persetujuan.
    computer.tool(
        "ssh",
        "read jawaban </dev/tty\necho 'Host key verification failed.' >&2\nexit 255",
    );
    git(dir, &["remote", "add", "origin", "ssh://tes/app.git"]);
    let output = computer.in_terminal("fetch");
    assert!(output.contains("is not known yet"), "{output}");
}

#[test]
fn a_missing_git_is_explained() {
    let computer = Computer::new();
    let mut command = computer.probe("open");
    command
        .env("TERM", "xterm")
        .env("PATH", computer.tools().as_os_str() as &OsStr);
    let output = run(command);
    assert!(output.contains("Git was not found"), "{output}");
}
