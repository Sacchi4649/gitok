//! Menyimpan dan mengembalikan stash terhadap repo sungguhan.

use std::{fs, path::Path, process::Command};

use gitok_core::{
    Change, ChangeKind, Diff, GitError, Restored, Stash, apply_stash, commit_diff, drop_stash,
    pop_stash, stash, stash_details, stashes,
};

mod common;
use common::{Remotes, configure, git, repository, save, status, write};

fn message<T: std::fmt::Debug>(result: Result<T, GitError>) -> String {
    match result {
        Err(GitError::Failed(message)) => message,
        other => panic!("{other:?}"),
    }
}

fn read(dir: &Path, name: &str) -> String {
    fs::read_to_string(dir.join(name)).unwrap()
}

fn only(dir: &Path) -> Stash {
    let mut all = stashes(dir).unwrap();
    assert_eq!(all.len(), 1);
    all.remove(0)
}

/// Mulai merge yang bentrok atau tidak, tanpa menyelesaikannya.
fn merge(dir: &Path, branch: &str) {
    Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["merge", "-q", "--no-commit", branch])
        .output()
        .unwrap();
    assert!(dir.join(".git/MERGE_HEAD").exists());
}

#[test]
fn everything_comes_back_as_it_was() {
    let temp = repository(&[
        ("a.txt", b"awal\n"),
        ("hapus.txt", b"awal\n"),
        (".gitignore", b"*.log\n"),
    ]);
    let dir = temp.path();
    write(dir, "a.txt", "di-stage\n");
    write(dir, "baru-stage.txt", "di-stage\n");
    git(dir, &["add", "a.txt", "baru-stage.txt"]);
    write(dir, "a.txt", "di-stage\nbelum\n");
    fs::remove_file(dir.join("hapus.txt")).unwrap();
    write(dir, "folder/é baru.txt", "baru\n");
    write(dir, "catatan.log", "diabaikan\n");
    let before = status(dir);

    assert!(stashes(dir).unwrap().is_empty());
    stash(dir, "  Coba: cara lain  ").unwrap();
    let clean = status(dir);
    assert!(clean.staged.is_empty() && clean.unstaged.is_empty());
    assert_eq!(read(dir, "a.txt"), "awal\n");
    assert_eq!(read(dir, "catatan.log"), "diabaikan\n");

    let saved = only(dir);
    assert_eq!(saved.branch.as_deref(), Some("main"));
    assert_eq!(saved.message.as_deref(), Some("Coba: cara lain"));
    let mut changes = stash_details(dir, &saved).unwrap().changes;
    changes.sort_by(|left, right| left.path.cmp(&right.path));
    let listed = changes
        .iter()
        .map(|change| (change.path.to_str().unwrap(), change.kind))
        .collect::<Vec<_>>();
    assert_eq!(
        listed,
        [
            ("a.txt", ChangeKind::Modified),
            ("baru-stage.txt", ChangeKind::Added),
            ("folder/é baru.txt", ChangeKind::Untracked),
            ("hapus.txt", ChangeKind::Deleted),
        ]
    );
    for (change, line) in changes
        .iter()
        .zip(["+belum", "+di-stage", "+baru", "-awal"])
    {
        let Diff::Patch(patch) = commit_diff(dir, &saved.commit, change).unwrap() else {
            panic!("terlalu besar");
        };
        assert_eq!(patch.matches("diff --git ").count(), 1, "{patch}");
        assert!(patch.lines().any(|found| found == line), "{patch}");
    }

    assert_eq!(pop_stash(dir, &saved).unwrap(), Restored::Done);
    let after = status(dir);
    // Waktu ubahnya boleh berbeda, karena filenya ditulis ulang.
    let listed = |changes: &[Change]| {
        let one = |change: &Change| (change.path.clone(), change.kind);
        changes.iter().map(one).collect::<Vec<_>>()
    };
    assert_eq!(listed(&after.staged), listed(&before.staged));
    assert_eq!(listed(&after.unstaged), listed(&before.unstaged));
    assert_eq!(read(dir, "a.txt"), "di-stage\nbelum\n");
    assert_eq!(read(dir, "folder/é baru.txt"), "baru\n");
    assert!(stashes(dir).unwrap().is_empty());
}

#[test]
fn a_stash_is_found_by_its_content_not_its_number() {
    let temp = repository(&[("a.txt", b"awal\n")]);
    let dir = temp.path();
    for name in ["satu", "dua", "tiga"] {
        write(dir, &format!("{name}.txt"), name);
        stash(dir, name).unwrap();
    }
    write(dir, "a.txt", "tanpa pesan\n");
    stash(dir, "").unwrap();
    let all = stashes(dir).unwrap();
    let messages = all
        .iter()
        .map(|stash| stash.message.as_deref())
        .collect::<Vec<_>>();
    assert_eq!(messages, [None, Some("tiga"), Some("dua"), Some("satu")]);

    // Nomornya sudah bergeser sejak daftar itu dibaca.
    drop_stash(dir, &all[1]).unwrap();
    assert_eq!(pop_stash(dir, &all[3]).unwrap(), Restored::Done);
    assert!(dir.join("satu.txt").exists() && !dir.join("tiga.txt").exists());
    let left = stashes(dir).unwrap();
    assert_eq!(left, [all[0].clone(), all[2].clone()]);

    let reason = "This stash is no longer in the list.";
    assert_eq!(message(pop_stash(dir, &all[1])), reason);
    assert_eq!(message(drop_stash(dir, &all[1])), reason);
    assert!(!dir.join("tiga.txt").exists());
    assert_eq!(stashes(dir).unwrap(), left);
}

#[test]
fn applying_keeps_the_stash_and_popping_waits_for_conflicts() {
    let temp = repository(&[("a.txt", b"awal\n"), ("b.txt", b"awal\n")]);
    let dir = temp.path();
    write(dir, "b.txt", "stash\n");
    stash(dir, "").unwrap();
    let saved = only(dir);
    // Perubahan pada file lain tidak menghalangi.
    write(dir, "a.txt", "lokal\n");
    assert_eq!(apply_stash(dir, &saved).unwrap(), Restored::Done);
    assert_eq!(read(dir, "b.txt"), "stash\n");
    assert_eq!(read(dir, "a.txt"), "lokal\n");
    assert_eq!(stashes(dir).unwrap().len(), 1);

    git(dir, &["reset", "-q", "--hard"]);
    save(dir, "b.txt", "main\n");
    assert_eq!(pop_stash(dir, &saved).unwrap(), Restored::Conflicts);
    assert_eq!(status(dir).conflicts.len(), 1);
    assert_eq!(stashes(dir).unwrap().len(), 1);
    // Sampai bentroknya beres, stash tidak bisa disentuh.
    let reason = "Some files are still in conflict. Resolve them first.";
    assert_eq!(message(pop_stash(dir, &saved)), reason);
    assert_eq!(message(stash(dir, "")), reason);
}

#[test]
fn restoring_never_overwrites_work() {
    let temp = repository(&[("a.txt", b"awal\n")]);
    let dir = temp.path();
    write(dir, "a.txt", "stash\n");
    write(dir, "baru.txt", "stash\n");
    write(dir, "folder/isi.txt", "stash\n");
    stash(dir, "").unwrap();
    let saved = only(dir);

    write(dir, "baru.txt", "lokal\n");
    write(dir, "folder", "sekarang file\n");
    let reason = message(pop_stash(dir, &saved));
    assert!(reason.contains("in baru.txt, folder."), "{reason}");
    assert_eq!(read(dir, "a.txt"), "awal\n");
    assert_eq!(read(dir, "baru.txt"), "lokal\n");
    assert_eq!(read(dir, "folder"), "sekarang file\n");

    fs::remove_file(dir.join("baru.txt")).unwrap();
    fs::remove_file(dir.join("folder")).unwrap();
    write(dir, "a.txt", "lokal\n");
    let reason = message(pop_stash(dir, &saved));
    assert!(reason.contains("a.txt"), "{reason}");
    assert_eq!(read(dir, "a.txt"), "lokal\n");
    assert!(!dir.join("baru.txt").exists());
    assert_eq!(stashes(dir).unwrap().len(), 1);
}

#[test]
fn everything_in_the_way_is_noticed_before_anything_changes() {
    // Setiap kasus: keadaan yang disimpan, lalu yang menghalanginya.
    type Step = fn(&Path);
    let cases: [(&str, Step, Step); 7] = [
        (
            "file baru di-stage, lokal belum dilacak",
            |dir| {
                write(dir, "n", "stash\n");
                git(dir, &["add", "n"]);
            },
            |dir| write(dir, "n", "lokal\n"),
        ),
        (
            "file baru di-stage, lokal diabaikan",
            |dir| {
                write(dir, "n", "stash\n");
                git(dir, &["add", "n"]);
            },
            |dir| {
                write(dir, ".git/info/exclude", "n\n");
                write(dir, "n", "lokal\n");
            },
        ),
        (
            "file baru, sekarang sudah di-commit",
            |dir| write(dir, "n", "stash\n"),
            |dir| save(dir, "n", "lokal\n"),
        ),
        (
            "dihapus, lokal diubah",
            |dir| fs::remove_file(dir.join("b")).unwrap(),
            |dir| write(dir, "b", "lokal\n"),
        ),
        (
            "diganti namanya, lokal diubah",
            |dir| {
                git(dir, &["mv", "b", "z"]);
            },
            |dir| write(dir, "b", "lokal\n"),
        ),
        (
            "file baru, lokal folder kosong",
            |dir| write(dir, "n", "stash\n"),
            |dir| fs::create_dir(dir.join("n")).unwrap(),
        ),
        (
            "diubah, lokal menjadi folder",
            |dir| write(dir, "b", "stash\n"),
            |dir| {
                fs::remove_file(dir.join("b")).unwrap();
                write(dir, "b/penting", "lokal\n");
            },
        ),
    ];
    for (name, saved, obstacle) in cases {
        let temp = repository(&[("a.txt", b"awal\n"), ("b", b"awal\n")]);
        let dir = temp.path();
        write(dir, "a.txt", "stash\n");
        write(dir, "u.txt", "stash\n");
        saved(dir);
        stash(dir, "").unwrap();
        obstacle(dir);
        let before = status(dir);

        let reason = message(pop_stash(dir, &only(dir)));
        assert!(
            reason.starts_with("Nothing was changed"),
            "{name}: {reason}"
        );
        let after = status(dir);
        assert_eq!(after.unstaged, before.unstaged, "{name}");
        assert_eq!(after.staged, before.staged, "{name}");
        assert_eq!(read(dir, "a.txt"), "awal\n", "{name}");
        assert!(!dir.join("u.txt").exists(), "{name}");
        for path in ["n", "b", "b/penting"] {
            if let Ok(content) = fs::read_to_string(dir.join(path)) {
                assert_ne!(content, "stash\n", "{name}");
            }
        }
    }
}

#[test]
fn staged_changes_come_back_unstaged_when_the_stage_moved_on() {
    let temp = repository(&[("a.txt", b"1\n2\n3\n")]);
    let dir = temp.path();
    write(dir, "a.txt", "1\n2\n3\n4\n");
    git(dir, &["add", "a.txt"]);
    stash(dir, "").unwrap();
    write(dir, "a.txt", "0\n1\n2\n3\n");
    git(dir, &["add", "a.txt"]);

    assert_eq!(pop_stash(dir, &only(dir)).unwrap(), Restored::Done);
    assert_eq!(read(dir, "a.txt"), "0\n1\n2\n3\n4\n");
    let after = status(dir);
    assert_eq!((after.staged.len(), after.unstaged.len()), (1, 1));
}

#[test]
fn stashing_is_refused_when_something_would_be_lost() {
    let temp = repository(&[("a.txt", b"awal\n"), ("b", b"awal\n")]);
    let dir = temp.path();
    let reason = message(stash(dir, "kosong"));
    assert!(reason.starts_with("There is nothing to stash."), "{reason}");
    assert!(stashes(dir).unwrap().is_empty());

    // Merge yang tinggal di-commit.
    git(dir, &["switch", "-qc", "lain"]);
    save(dir, "lain.txt", "lain\n");
    git(dir, &["switch", "-q", "main"]);
    save(dir, "main.txt", "main\n");
    merge(dir, "lain");
    let reason = message(stash(dir, ""));
    assert!(
        reason.starts_with("A merge is not finished yet"),
        "{reason}"
    );
    assert!(dir.join(".git/MERGE_HEAD").exists());
    git(dir, &["merge", "--abort"]);

    // Git akan menghapus isi folder ini tanpa menyimpannya.
    fs::remove_file(dir.join("b")).unwrap();
    write(dir, "b/penting", "belum disimpan\n");
    let reason = message(stash(dir, ""));
    assert!(reason.starts_with("b is a folder now"), "{reason}");
    assert_eq!(read(dir, "b/penting"), "belum disimpan\n");
    assert!(stashes(dir).unwrap().is_empty());

    fs::remove_dir_all(dir.join("b")).unwrap();
    write(dir, "c", "belum disimpan\n");
    git(dir, &["add", "--intent-to-add", "c"]);
    let reason = message(stash(dir, ""));
    assert!(reason.starts_with("c is only marked"), "{reason}");
    git(dir, &["reset", "-q"]);

    // Folder yang terlihat oleh git tersimpan utuh.
    git(dir, &["rm", "-q", "--cached", "b"]);
    write(dir, "b/penting", "belum disimpan\n");
    stash(dir, "").unwrap();
    assert_eq!(read(dir, "b"), "awal\n");
    assert!(!dir.join("c").exists());
    let kept = stash_details(dir, &only(dir)).unwrap().changes;
    assert!(
        kept.iter()
            .any(|change| change.path == Path::new("b/penting"))
    );
}

#[test]
fn submodules_have_their_own_stashes() {
    let remotes = Remotes::new(&["modul"]);
    let (modul, _) = remotes.pair("modul");
    let induk = remotes.path().join("induk");
    fs::create_dir(&induk).unwrap();
    git(&induk, &["init", "-qb", "main"]);
    configure(&induk);
    git(
        &induk,
        &["submodule", "-q", "add", modul.to_str().unwrap(), "modul"],
    );
    git(&induk, &["commit", "-qm", "awal"]);
    let submodule = induk.join("modul");
    configure(&submodule);
    save(&submodule, "a.txt", "commit baru\n");
    git(&submodule, &["switch", "-q", "--detach"]);
    write(&submodule, "a.txt", "kerja\n");
    write(&submodule, "baru.txt", "kerja\n");

    // Dari induk tidak ada yang bisa disisihkan, dan submodule tidak disentuh.
    let reason = message(stash(&induk, ""));
    assert!(reason.contains("from that submodule"), "{reason}");
    write(&induk, "catatan.txt", "induk\n");
    stash(&induk, "").unwrap();
    assert_eq!(status(&induk).unstaged.len(), 1);
    assert_eq!(read(&submodule, "a.txt"), "kerja\n");
    assert!(stashes(&submodule).unwrap().is_empty());

    stash(&submodule, "dari modul").unwrap();
    let saved = only(&submodule);
    assert_eq!(saved.branch, None);
    assert_eq!(saved.message.as_deref(), Some("dari modul"));
    assert_eq!(stashes(&induk).unwrap().len(), 1);
    assert_eq!(pop_stash(&submodule, &saved).unwrap(), Restored::Done);
    assert_eq!(read(&submodule, "baru.txt"), "kerja\n");
}

#[test]
fn a_repository_without_commits_cannot_stash() {
    let temp = tempfile::TempDir::new().unwrap();
    git(temp.path(), &["init", "-qb", "main"]);
    configure(temp.path());
    write(temp.path(), "a.txt", "baru\n");
    assert!(stashes(temp.path()).unwrap().is_empty());
    message(stash(temp.path(), ""));
    assert_eq!(read(temp.path(), "a.txt"), "baru\n");
}
