//! Auto Commit: isi commit-nya, dan apa yang tersisa bila tidak jadi.

mod common;

use std::{
    fs,
    path::Path,
    time::{Duration, SystemTime},
};

use common::{ODD_NAMES, git, hook, repository, save, status, write};
use gitok_core::{Cancel, GitError, Proposal, Scope, stage};
use tempfile::TempDir;

/// Seperti Auto Commit tanpa AI. Mengembalikan pesannya.
fn auto_commit(dir: &Path) -> Result<String, GitError> {
    let proposal = Proposal::new(dir)?;
    let message = proposal.plain_message();
    let hash = proposal.commit(dir, &message, &Cancel::default())?;
    let latest = git(dir, &["log", "-1", "--format=%h"]);
    assert_eq!(hash.as_deref(), Some(latest.trim()));
    Ok(message)
}

/// Area stage, folder kerja, dan commit terakhir, untuk dibandingkan.
fn everything(dir: &Path) -> [String; 4] {
    [
        git(dir, &["ls-files", "--stage"]),
        git(dir, &["status", "--porcelain=v2", "--untracked-files=all"]),
        git(dir, &["diff"]),
        git(dir, &["log", "--format=%H %s"]),
    ]
}

/// File di commit terakhir dan perubahannya, misalnya "M a.txt".
fn committed(dir: &Path) -> Vec<String> {
    let show = ["show", "--format=", "--name-status", "--find-renames"];
    let output = git(dir, &show);
    output.lines().map(|line| line.replace('\t', " ")).collect()
}

fn three_files() -> TempDir {
    repository(&[
        ("a.txt", b"satu\ndua\ntiga\n"),
        ("b.txt", b"b\n"),
        ("src/c.rs", b"c\n"),
    ])
}

fn failure(result: Result<impl std::fmt::Debug, GitError>) -> String {
    match result {
        Err(GitError::Failed(reason)) => reason,
        result => panic!("{result:?}"),
    }
}

#[test]
fn one_edited_file() {
    let temp = three_files();
    let dir = temp.path();
    write(dir, "src/c.rs", "c2\n");
    assert_eq!(auto_commit(dir).unwrap(), "Update src/c.rs");
    assert_eq!(git(dir, &["log", "-1", "--format=%B"]), "Update src/c.rs");
    assert_eq!(committed(dir), ["M src/c.rs"]);
    assert!(status(dir).is_clean());
}

#[test]
fn edits_and_deletions_without_the_new_files() {
    let temp = three_files();
    let dir = temp.path();
    write(dir, ".gitignore", "abaikan\n");
    git(dir, &["add", ".gitignore"]);
    git(dir, &["commit", "-qm", "abaikan"]);
    write(dir, "a.txt", "ubah\n");
    fs::remove_file(dir.join("b.txt")).unwrap();
    write(dir, "src/c.rs", "c2\n");
    write(dir, "baru.txt", "baru\n");
    write(dir, "abaikan", "x\n");

    let proposal = Proposal::new(dir).unwrap();
    assert_eq!(proposal.scope(), Scope::Tracked);
    assert_eq!(proposal.changes().len(), 3);
    assert_eq!(
        auto_commit(dir).unwrap(),
        "Update 2 files, delete 1 file\n\n- Update a.txt\n- Delete b.txt\n- Update src/c.rs"
    );
    assert_eq!(committed(dir), ["M a.txt", "D b.txt", "M src/c.rs"]);
    let left = status(dir);
    assert!(left.staged.is_empty());
    assert_eq!(left.unstaged.len(), 1);
    assert!(left.unstaged[0].path.ends_with("baru.txt"));
    assert!(dir.join("abaikan").exists());
}

#[test]
fn a_staged_rename() {
    let temp = three_files();
    let dir = temp.path();
    git(dir, &["mv", "a.txt", "z.txt"]);
    write(dir, "b.txt", "tidak ikut\n");
    assert_eq!(auto_commit(dir).unwrap(), "Rename a.txt to z.txt");
    assert_eq!(committed(dir), ["R100 a.txt z.txt"]);
    assert_eq!(status(dir).unstaged.len(), 1);
}

/// Hunk lain dari file yang sama tetap di luar commit.
#[test]
fn only_the_staged_part_of_a_file() {
    let temp = three_files();
    let dir = temp.path();
    write(dir, "a.txt", "SATU\ndua\ntiga\n");
    git(dir, &["add", "a.txt"]);
    write(dir, "a.txt", "SATU\ndua\nTIGA\n");
    write(dir, "b.txt", "tidak ikut\n");
    write(dir, "baru.txt", "tidak ikut\n");

    assert_eq!(Proposal::new(dir).unwrap().scope(), Scope::Staged);
    assert_eq!(auto_commit(dir).unwrap(), "Update a.txt");
    assert_eq!(git(dir, &["show", "HEAD:a.txt"]), "SATU\ndua\ntiga");
    assert_eq!(committed(dir), ["M a.txt"]);
    assert_eq!(status(dir).unstaged.len(), 3);
    assert_eq!(
        fs::read_to_string(dir.join("a.txt")).unwrap(),
        "SATU\ndua\nTIGA\n"
    );
}

#[test]
fn odd_names_are_not_patterns() {
    let files = ODD_NAMES.map(|name| (name, b"awal\n".as_slice()));
    let temp = repository(&files);
    let dir = temp.path();
    write(dir, "lain.txt", "lain\n");
    git(dir, &["add", "lain.txt"]);
    git(dir, &["commit", "-qm", "lain"]);
    for name in ODD_NAMES {
        write(dir, name, "ubah\n");
    }
    let message = auto_commit(dir).unwrap();
    assert!(message.starts_with("Update 5 files\n\n"), "{message}");
    assert_eq!(message.lines().count(), 7, "{message}");
    assert!(status(dir).is_clean());
}

/// `git add --intent-to-add` berarti pengguna sudah memilih filenya.
#[test]
fn a_file_marked_to_be_added_later_is_included() {
    let temp = three_files();
    let dir = temp.path();
    write(dir, "baru.txt", "baru\n");
    git(dir, &["add", "--intent-to-add", "baru.txt"]);
    assert_eq!(auto_commit(dir).unwrap(), "Add baru.txt");
    assert_eq!(git(dir, &["show", "HEAD:baru.txt"]), "baru");
    assert!(status(dir).is_clean());
}

#[test]
fn the_first_commit() {
    let temp = TempDir::new().unwrap();
    let dir = temp.path();
    git(dir, &["init", "-qb", "main"]);
    git(dir, &["config", "user.name", "Tes"]);
    git(dir, &["config", "user.email", "tes@example.invalid"]);
    assert!(failure(Proposal::new(dir)).contains("nothing to commit"));
    write(dir, "a.txt", "a\n");
    assert!(failure(Proposal::new(dir)).contains("Stage the new files first"));
    git(dir, &["add", "a.txt"]);
    let details = Proposal::new(dir).unwrap().details(dir).unwrap();
    assert!(details.contains("- Add a.txt\n") && details.contains("+a\n"));
    assert_eq!(auto_commit(dir).unwrap(), "Add a.txt");
    assert_eq!(git(dir, &["log", "--format=%s"]), "Add a.txt");
}

#[test]
fn a_submodule_is_only_included_when_it_was_staged() {
    let library = repository(&[("lib.txt", b"1\n")]);
    let temp = three_files();
    let dir = temp.path();
    let url = library.path().to_str().unwrap();
    git(dir, &["submodule", "add", "-q", url, "lib"]);
    git(dir, &["commit", "-qm", "submodule"]);
    let inner = dir.join("lib");
    git(&inner, &["config", "user.name", "Tes"]);
    git(&inner, &["config", "user.email", "tes@example.invalid"]);
    save(&inner, "lib.txt", "2\n");
    let reason = failure(Proposal::new(dir));
    assert!(reason.contains("Stage the submodule first"), "{reason}");

    write(dir, "a.txt", "ubah\n");
    let inside = git(&inner, &["rev-parse", "HEAD"]);
    assert_eq!(auto_commit(dir).unwrap(), "Update a.txt");
    assert_eq!(committed(dir), ["M a.txt"]);

    git(dir, &["add", "lib"]);
    write(&inner, "lib.txt", "belum di-commit\n");
    assert_eq!(auto_commit(dir).unwrap(), "Update submodule lib");
    // Tidak ada commit berantai di repo lain.
    assert_eq!(git(&inner, &["rev-parse", "HEAD"]), inside);
    assert_eq!(status(&inner).unstaged.len(), 1);
}

#[test]
fn refused_while_something_else_is_unfinished() {
    let temp = three_files();
    let dir = temp.path();
    git(dir, &["switch", "-qc", "lain"]);
    save(dir, "a.txt", "lain\n");
    git(dir, &["switch", "-q", "main"]);
    save(dir, "a.txt", "main\n");
    let merge = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["merge", "-q", "lain"])
        .output();
    assert!(!merge.unwrap().status.success());
    let before = everything(dir);
    assert!(failure(auto_commit(dir)).contains("Resolve the conflicts first"));
    assert_eq!(everything(dir), before);

    write(dir, "a.txt", "selesai\n");
    git(dir, &["add", "a.txt"]);
    let before = everything(dir);
    assert!(failure(auto_commit(dir)).contains("operation in progress"));
    assert_eq!(everything(dir), before);
}

/// Hanya waktu ubahnya, atau akhir barisnya, yang berbeda.
#[test]
fn files_with_the_same_content_make_no_commit() {
    let temp = three_files();
    let dir = temp.path();
    git(dir, &["config", "core.autocrlf", "input"]);
    write(dir, "b.txt", "b\r\n");
    let before = git(dir, &["rev-parse", "HEAD"]);
    assert!(failure(auto_commit(dir)).contains("nothing to commit"));
    assert_eq!(git(dir, &["rev-parse", "HEAD"]), before);
}

/// Semua yang bisa terjadi di repo selagi agent menulis pesannya.
/// Ukuran dan waktunya sama seperti yang dicatat git, jadi hanya isinya yang
/// berbeda. Ini terjadi bila file diubah pada detik yang sama dengan commit.
#[test]
fn an_edit_right_after_the_last_commit_is_included() {
    let temp = three_files();
    let dir = temp.path();
    let time = SystemTime::now() - Duration::from_secs(60);
    let stamp = |name: &str| {
        let file = fs::File::options().write(true).open(dir.join(name));
        file.unwrap().set_modified(time).unwrap();
    };
    // Waktu yang satu ini tidak bisa diatur.
    git(dir, &["config", "core.trustctime", "false"]);
    stamp("b.txt");
    git(dir, &["update-index", "--refresh"]);
    stamp(".git/index");
    write(dir, "b.txt", "B\n");
    stamp("b.txt");
    write(dir, "src/c.rs", "lebih panjang\n");

    assert_eq!(
        auto_commit(dir).unwrap(),
        "Update 2 files\n\n- Update b.txt\n- Update src/c.rs"
    );
    assert_eq!(committed(dir), ["M b.txt", "M src/c.rs"]);
    assert!(status(dir).is_clean());
}

#[test]
fn nothing_is_committed_once_the_repository_has_changed() {
    type Step = fn(&Path);
    let staged: Step = |dir| {
        write(dir, "a.txt", "SATU\ndua\ntiga\n");
        git(dir, &["add", "a.txt"]);
        write(dir, "a.txt", "SATU\ndua\nTIGA\n");
    };
    let edited: Step = |dir| {
        write(dir, "a.txt", "ubah\n");
        fs::remove_file(dir.join("b.txt")).unwrap();
    };
    let cases: [(&str, Step, Step, &str); 10] = [
        (
            "staging bertambah",
            staged,
            |dir| {
                write(dir, "src/c.rs", "c2\n");
                git(dir, &["add", "src/c.rs"]);
            },
            "Staged: src/c.rs.",
        ),
        (
            "bagian lain dari file yang sama",
            staged,
            |dir| {
                git(dir, &["add", "a.txt"]);
            },
            "Staged: a.txt.",
        ),
        (
            "staging dikosongkan",
            staged,
            |dir| {
                git(dir, &["reset", "-q"]);
            },
            "Staged: a.txt.",
        ),
        (
            "mulai stage",
            edited,
            |dir| {
                git(dir, &["add", "a.txt"]);
            },
            "Staged: a.txt.",
        ),
        (
            "file diedit lagi",
            edited,
            |dir| write(dir, "a.txt", "ubah lagi\n"),
            "Edited: a.txt.",
        ),
        (
            "file lain diedit",
            edited,
            |dir| write(dir, "src/c.rs", "c2\n"),
            "Edited: src/c.rs.",
        ),
        (
            "edit dibatalkan",
            edited,
            |dir| {
                git(dir, &["checkout", "-q", "--", "."]);
            },
            "There is nothing to commit.",
        ),
        (
            "pindah branch",
            staged,
            |dir| {
                git(dir, &["switch", "-qc", "lain"]);
            },
            "Another branch is checked out.",
        ),
        (
            "commit dari terminal",
            edited,
            |dir| {
                git(dir, &["commit", "-qm", "kosong", "--allow-empty"]);
            },
            "The branch points to another commit.",
        ),
        (
            "di-commit dari terminal",
            edited,
            |dir| {
                git(dir, &["commit", "-qam", "terminal"]);
            },
            "There is nothing to commit.",
        ),
    ];
    for (name, prepare, meanwhile, expected) in cases {
        let temp = three_files();
        let dir = temp.path();
        prepare(dir);
        let proposal = Proposal::new(dir).unwrap();
        meanwhile(dir);
        let before = everything(dir);
        let reason = failure(proposal.commit(dir, "pesan", &Cancel::default()));
        assert!(reason.contains(expected), "{name}: {reason}");
        assert!(reason.starts_with("Nothing was committed"), "{name}");
        assert_eq!(everything(dir), before, "{name}");
    }
}

/// Yang tidak ikut di-commit boleh berubah selama itu.
#[test]
fn changes_outside_the_commit_do_not_stop_it() {
    let temp = three_files();
    let dir = temp.path();
    write(dir, "a.txt", "ubah\n");
    git(dir, &["add", "a.txt"]);
    let proposal = Proposal::new(dir).unwrap();
    write(dir, "b.txt", "sedang diedit\n");
    write(dir, "baru.txt", "baru\n");
    proposal.commit(dir, "pesan", &Cancel::default()).unwrap();
    assert_eq!(committed(dir), ["M a.txt"]);
    assert_eq!(status(dir).unstaged.len(), 2);
}

#[test]
fn a_rejected_commit_leaves_everything_as_it_was() {
    for is_staged in [false, true] {
        let temp = three_files();
        let dir = temp.path();
        write(dir, "a.txt", "SATU\ndua\ntiga\n");
        if is_staged {
            git(dir, &["add", "a.txt"]);
        }
        write(dir, "a.txt", "SATU\ndua\nTIGA\n");
        fs::remove_file(dir.join("b.txt")).unwrap();
        write(dir, "baru.txt", "baru\n");
        let pre_commit = dir.join(".git/hooks/pre-commit");
        hook(&pre_commit, "echo 'gaya kode salah' >&2; exit 1");
        let before = everything(dir);
        let reason = failure(auto_commit(dir));
        assert!(reason.contains("gaya kode salah"), "{reason}");
        assert!(!reason.contains("different now"), "{reason}");
        assert_eq!(everything(dir), before, "di-stage: {is_staged}");
        assert!(!dir.join(".git/index.lock").exists());

        // Mencoba lagi menghasilkan tepat satu commit.
        fs::remove_file(pre_commit).unwrap();
        auto_commit(dir).unwrap();
        assert_eq!(git(dir, &["rev-list", "--count", "HEAD"]), "2");
    }
}

#[test]
fn a_rejecting_hook_that_staged_something_is_reported() {
    let temp = three_files();
    let dir = temp.path();
    write(dir, "a.txt", "ubah\n");
    git(dir, &["add", "a.txt"]);
    hook(
        &dir.join(".git/hooks/pre-commit"),
        "echo rapi > src/c.rs; git add src/c.rs; echo tolak >&2; exit 1",
    );
    let reason = failure(auto_commit(dir));
    assert!(reason.contains("tolak"), "{reason}");
    assert!(reason.contains("Changed: src/c.rs."), "{reason}");
    // Yang terbaru dibiarkan.
    assert_eq!(status(dir).staged.len(), 2);
    assert_eq!(git(dir, &["rev-list", "--count", "HEAD"]), "1");
}

#[test]
fn hooks_may_still_complete_the_commit() {
    for is_staged in [false, true] {
        let temp = three_files();
        let dir = temp.path();
        write(dir, "a.txt", "ubah\n");
        if is_staged {
            git(dir, &["add", "a.txt"]);
        }
        hook(
            &dir.join(".git/hooks/pre-commit"),
            "echo rapi >> a.txt; git add a.txt",
        );
        hook(
            &dir.join(".git/hooks/commit-msg"),
            "echo 'Reviewed-by: hook' >> \"$1\"",
        );
        assert_eq!(auto_commit(dir).unwrap(), "Update a.txt");
        assert_eq!(git(dir, &["show", "HEAD:a.txt"]), "ubah\nrapi");
        let message = git(dir, &["log", "-1", "--format=%B"]);
        assert!(message.contains("Reviewed-by: hook"), "{message}");
        assert!(status(dir).is_clean(), "di-stage: {is_staged}");
    }
}

/// Di Windows, commit yang sudah dimulai tidak bisa dihentikan dengan aman.
#[cfg(unix)]
#[test]
fn a_commit_cancelled_halfway_leaves_everything_as_it_was() {
    use std::{thread, time::Duration};

    for is_staged in [false, true] {
        let temp = three_files();
        let dir = temp.path();
        write(dir, "a.txt", "ubah\n");
        if is_staged {
            git(dir, &["add", "a.txt"]);
        }
        let mark = dir.join(".git/mulai");
        hook(
            &dir.join(".git/hooks/pre-commit"),
            "touch .git/mulai; sleep 30",
        );
        let before = everything(dir);
        let proposal = Proposal::new(dir).unwrap();
        let cancel = Cancel::default();
        let result = thread::scope(|scope| {
            let work = scope.spawn(|| proposal.commit(dir, "pesan", &cancel));
            for _ in 0..1000 {
                if mark.exists() {
                    break;
                }
                thread::sleep(Duration::from_millis(20));
            }
            assert!(cancel.request());
            work.join().unwrap()
        });
        assert!(matches!(result, Err(GitError::Cancelled(_))), "{result:?}");
        assert_eq!(everything(dir), before, "di-stage: {is_staged}");
        assert!(!dir.join(".git/index.lock").exists());
    }
}

#[test]
fn a_request_to_stop_before_the_commit_is_honoured() {
    let temp = three_files();
    let dir = temp.path();
    write(dir, "a.txt", "ubah\n");
    let proposal = Proposal::new(dir).unwrap();
    let before = everything(dir);
    let cancel = Cancel::default();
    assert!(cancel.request());
    let result = proposal.commit(dir, "pesan", &cancel);
    assert!(matches!(result, Err(GitError::Cancelled(_))), "{result:?}");
    assert_eq!(everything(dir), before);
}

/// Yang dibaca agent adalah isi commit-nya, bukan isi folder kerja.
#[test]
fn details_describe_exactly_what_will_be_committed() {
    let temp = three_files();
    let dir = temp.path();
    // Konfigurasi pengguna tidak ikut mengubahnya.
    git(dir, &["config", "color.ui", "always"]);
    git(dir, &["config", "diff.external", "false"]);
    write(dir, "a.txt", "SATU\ndua\ntiga\n");
    fs::write(dir.join("gambar.bin"), [0, 159, 146, 150, 0, 1]).unwrap();
    write(dir, "besar.txt", "baris panjang\n".repeat(20_000));
    git(dir, &["add", "a.txt", "gambar.bin", "besar.txt"]);
    write(dir, "a.txt", "SATU\ndua\nRAHASIA\n");
    write(dir, "baru.txt", "RAHASIA\n");

    let proposal = Proposal::new(dir).unwrap();
    let details = proposal.details(dir).unwrap();
    for part in [
        "Changed files:\n- Update a.txt\n- Add besar.txt\n- Add gambar.bin\n",
        "-satu\n+SATU\n",
        "Binary files /dev/null and b/gambar.bin differ",
        "[the rest of this file is not shown]",
    ] {
        assert!(details.contains(part), "{part}: {details}");
    }
    assert!(!details.contains("RAHASIA") && !details.contains('\u{1b}'));
    assert!(details.len() < 10_000, "{}", details.len());
    // Hanya dibaca: area stage tetap sama.
    assert_eq!(status(dir).staged.len(), 3);
}

/// Submodule dan worktree menyimpan area stage-nya di tempat lain.
#[test]
fn works_in_a_worktree() {
    let temp = three_files();
    let other = TempDir::new().unwrap();
    let dir = other.path().join("pohon lain");
    let path = dir.to_str().unwrap();
    git(temp.path(), &["worktree", "add", "-qb", "lain", path]);
    write(&dir, "a.txt", "ubah\n");
    assert_eq!(auto_commit(&dir).unwrap(), "Update a.txt");
    assert!(status(&dir).is_clean());
    stage(&dir, &[]).unwrap();
}
