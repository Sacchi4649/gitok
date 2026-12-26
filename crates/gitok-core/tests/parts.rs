//! Stage, unstage, dan buang sebagian perubahan terhadap repo sungguhan.

use std::{cell::RefCell, fs, path::Path, process::Command};

use gitok_core::{
    Area, Change, ChangeKind, Diff, GitError, Hunk, diff, discard, discard_hunk, hunks, stage,
    stage_hunk, unstage_hunk,
};

mod common;
use common::{ODD_NAMES, Remotes, configure, git, repository, save, status, write};

/// Isi file di area stage, byte demi byte.
fn staged(dir: &Path, name: &str) -> Vec<u8> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["cat-file", "blob", &format!(":{name}")])
        .output()
        .unwrap();
    assert!(output.status.success(), "{name}");
    output.stdout
}

fn change(dir: &Path, area: Area, name: &str) -> Change {
    let status = status(dir);
    let changes = match area {
        Area::Conflicts => status.conflicts,
        Area::Staged => status.staged,
        Area::Unstaged => status.unstaged,
    };
    changes
        .into_iter()
        .find(|change| change.path == Path::new(name))
        .unwrap_or_else(|| panic!("{name} tidak ada di {area:?}"))
}

fn parts(dir: &Path, area: Area, name: &str) -> (Change, Vec<Hunk>) {
    let change = change(dir, area, name);
    let Diff::Patch(patch) = diff(dir, area, &change).unwrap() else {
        panic!("terlalu besar");
    };
    let hunks = hunks(area, &change, &patch);
    (change, hunks)
}

fn message<T: std::fmt::Debug>(result: Result<T, GitError>) -> String {
    match result {
        Err(GitError::Failed(message)) => message,
        other => panic!("{other:?}"),
    }
}

fn numbered(count: usize) -> String {
    (1..=count).map(|line| format!("baris {line}\n")).collect()
}

/// Perubahan tidak boleh sampai ke Trash.
fn no_trash(path: &Path) -> Result<(), String> {
    panic!("{} dibuang ke Trash", path.display())
}

#[test]
fn parts_are_staged_and_unstaged_one_after_another() {
    let before = numbered(60);
    let after = before
        .replace("baris 5\n", "sisip\nsisip\nbaris 5\n")
        .replace("baris 30\n", "")
        .replace("baris 55\n", "ubah 55\n");
    let temp = repository(&[("a.txt", before.as_bytes())]);
    let dir = temp.path();
    write(dir, "a.txt", &after);

    let (file, hunks) = parts(dir, Area::Unstaged, "a.txt");
    assert_eq!(hunks.len(), 3);
    // Daftar yang sama dipakai terus, seperti saat diklik berturut-turut
    // sebelum layarnya sempat diperbarui.
    stage_hunk(dir, &file, &hunks[0]).unwrap();
    stage_hunk(dir, &file, &hunks[2]).unwrap();
    let expected = before
        .replace("baris 5\n", "sisip\nsisip\nbaris 5\n")
        .replace("baris 55\n", "ubah 55\n");
    assert_eq!(staged(dir, "a.txt"), expected.as_bytes());
    assert_eq!(fs::read(dir.join("a.txt")).unwrap(), after.as_bytes());
    assert_eq!(parts(dir, Area::Unstaged, "a.txt").1.len(), 1);

    let (file, hunks) = parts(dir, Area::Staged, "a.txt");
    assert_eq!(hunks.len(), 2);
    unstage_hunk(dir, &file, &hunks[0]).unwrap();
    unstage_hunk(dir, &file, &hunks[1]).unwrap();
    assert_eq!(staged(dir, "a.txt"), before.as_bytes());
    assert_eq!(fs::read(dir.join("a.txt")).unwrap(), after.as_bytes());
}

#[test]
fn repeated_lines_are_changed_in_the_right_place() {
    // Tanpa nomor baris yang benar, bagian kedua cocok di beberapa tempat.
    let block = "x\ny\nz\nw\nq\nr\ns\nt\n";
    let before = block.repeat(6);
    let top = "1\n2\n3\n4\n5\n6\n7\n8\n";
    let changed = |top: &str, line: &str| {
        let (start, end) = before.split_at(block.len() * 3 + "x\ny\nz\nw\n".len());
        format!("{top}{start}{line}{end}")
    };
    let temp = repository(&[("a.txt", before.as_bytes())]);
    let dir = temp.path();
    write(dir, "a.txt", changed(top, "baru\n"));

    let (file, hunks) = parts(dir, Area::Unstaged, "a.txt");
    assert_eq!(hunks.len(), 2);
    stage_hunk(dir, &file, &hunks[1]).unwrap();
    assert_eq!(staged(dir, "a.txt"), changed("", "baru\n").as_bytes());

    stage(dir, &[file]).unwrap();
    let (file, hunks) = parts(dir, Area::Staged, "a.txt");
    unstage_hunk(dir, &file, &hunks[1]).unwrap();
    assert_eq!(staged(dir, "a.txt"), changed(top, "").as_bytes());

    git(dir, &["reset", "-q"]);
    let (file, hunks) = parts(dir, Area::Unstaged, "a.txt");
    discard_hunk(dir, &file, &hunks[1]).unwrap();
    assert_eq!(
        fs::read_to_string(dir.join("a.txt")).unwrap(),
        changed(top, "")
    );
}

#[test]
fn every_byte_survives() {
    let long = numbered(30);
    let edit = |text: &str| {
        text.replace("baris 3\n", "ubah 3 \t\n")
            .replace("baris 28\n", "")
    };
    let latin = |text: String| {
        text.replace("baris", "b\u{1}ris")
            .into_bytes()
            .into_iter()
            .map(|byte| if byte == 1 { 0xe9 } else { byte })
            .collect::<Vec<_>>()
    };
    let crlf = |text: String| text.replace('\n', "\r\n").into_bytes();
    let mut cases: Vec<(&str, Vec<u8>, Vec<u8>)> = vec![
        ("biasa", long.clone().into(), edit(&long).into()),
        ("crlf", crlf(long.clone()), crlf(edit(&long))),
        ("ke-crlf", b"a\nb\n".into(), b"a\r\nb\n".into()),
        ("latin-1", latin(long.clone()), latin(edit(&long))),
        ("tanpa-akhir", b"a\nb".into(), b"a\nc".into()),
        ("akhir-ditambah", b"a\nb".into(), b"a\nb\n".into()),
        ("akhir-dihapus", b"a\nb\n".into(), b"a\nb".into()),
        ("diisi", b"".into(), b"a\nb\n".into()),
        ("dikosongkan", b"a\nb\n".into(), b"".into()),
        (
            "isi-mirip-patch",
            b"-- a\n@@ -1 +1 @@\n".into(),
            b"++ b\n@@ -1 +1 @@\ndiff --git a/x b/x\n".into(),
        ),
    ];
    let mut names = vec!["dua kata/dan spasi", "é", "a b/a b"];
    names.extend(ODD_NAMES);
    // Tidak sah di Windows.
    if cfg!(not(windows)) {
        names.extend(["spasi di akhir ", "tab\tdan\"petik\\"]);
    }
    cases.extend(
        names
            .into_iter()
            .map(|name| (name, b"a\n".into(), b"b\n".into())),
    );
    let files = cases
        .iter()
        .map(|(name, before, _)| (*name, before.as_slice()))
        .collect::<Vec<_>>();
    let temp = repository(&files);
    let dir = temp.path();
    // Pilihan pengguna yang akan mengubah isi atau bentuk patch.
    for (key, value) in [
        ("apply.whitespace", "fix"),
        ("apply.ignoreWhitespace", "change"),
        ("core.whitespace", "trailing-space,cr-at-eol"),
        ("diff.context", "0"),
        ("diff.noprefix", "true"),
        ("color.ui", "always"),
    ] {
        git(dir, &["config", key, value]);
    }
    for (name, before, after) in &cases {
        write(dir, name, after);
        let (file, hunks) = parts(dir, Area::Unstaged, name);
        assert!(!hunks.is_empty(), "{name}");
        for hunk in &hunks {
            stage_hunk(dir, &file, hunk).unwrap_or_else(|error| panic!("{name}: {error}"));
        }
        assert_eq!(&staged(dir, name), after, "stage {name}");

        let (file, hunks) = parts(dir, Area::Staged, name);
        for hunk in &hunks {
            unstage_hunk(dir, &file, hunk).unwrap_or_else(|error| panic!("{name}: {error}"));
        }
        assert_eq!(&staged(dir, name), before, "unstage {name}");
        assert_eq!(&fs::read(dir.join(name)).unwrap(), after, "{name}");

        let (file, hunks) = parts(dir, Area::Unstaged, name);
        for hunk in &hunks {
            discard_hunk(dir, &file, hunk).unwrap_or_else(|error| panic!("{name}: {error}"));
        }
        assert_eq!(&fs::read(dir.join(name)).unwrap(), before, "buang {name}");
    }
    assert!(status(dir).unstaged.is_empty());
}

#[test]
fn converted_line_endings_are_kept_in_the_folder() {
    let before = numbered(30);
    let temp = repository(&[("a.txt", before.as_bytes())]);
    let dir = temp.path();
    git(dir, &["config", "core.autocrlf", "true"]);
    let crlf = |text: &str| text.replace('\n', "\r\n");
    let after = before
        .replace("baris 3\n", "ubah 3\n")
        .replace("baris 28\n", "ubah 28\n");
    write(dir, "a.txt", crlf(&after));

    let (file, hunks) = parts(dir, Area::Unstaged, "a.txt");
    assert_eq!(hunks.len(), 2);
    stage_hunk(dir, &file, &hunks[0]).unwrap();
    discard_hunk(dir, &file, &hunks[1]).unwrap();
    let expected = before.replace("baris 3\n", "ubah 3\n");
    assert_eq!(staged(dir, "a.txt"), expected.as_bytes());
    assert_eq!(
        fs::read_to_string(dir.join("a.txt")).unwrap(),
        crlf(&expected)
    );
}

#[test]
fn a_part_that_changed_meanwhile_is_left_alone() {
    let temp = repository(&[("a.txt", b"satu\ndua\n")]);
    let dir = temp.path();
    write(dir, "a.txt", "satu\nubah\n");
    let (file, hunks) = parts(dir, Area::Unstaged, "a.txt");
    write(dir, "a.txt", "satu\nubah lagi\n");

    for act in [stage_hunk, discard_hunk] {
        let reason = message(act(dir, &file, &hunks[0]));
        assert!(
            reason.contains("has changed since it was shown"),
            "{reason}"
        );
    }
    assert_eq!(staged(dir, "a.txt"), b"satu\ndua\n");
    assert_eq!(fs::read(dir.join("a.txt")).unwrap(), b"satu\nubah lagi\n");
}

#[test]
fn parts_are_only_offered_where_they_can_be_chosen() {
    let text = numbered(20);
    let temp = repository(&[
        ("hapus.txt", b"h\n"),
        ("biner", b"\0satu"),
        ("lama.txt", text.as_bytes()),
    ]);
    let dir = temp.path();
    write(dir, "baru.txt", "baru\n");
    fs::remove_file(dir.join("hapus.txt")).unwrap();
    write(dir, "biner", b"\0dua");
    for name in ["baru.txt", "hapus.txt", "biner"] {
        assert!(parts(dir, Area::Unstaged, name).1.is_empty(), "{name}");
    }

    // Isi file yang diganti namanya bisa dikeluarkan tanpa namanya.
    git(dir, &["mv", "lama.txt", "nama baru.txt"]);
    write(dir, "nama baru.txt", text.replace("baris 9\n", "ubah\n"));
    git(dir, &["add", "nama baru.txt"]);
    let (file, hunks) = parts(dir, Area::Staged, "nama baru.txt");
    assert_eq!(file.kind, ChangeKind::Renamed);
    unstage_hunk(dir, &file, &hunks[0]).unwrap();
    assert_eq!(staged(dir, "nama baru.txt"), text.as_bytes());
    assert_eq!(
        change(dir, Area::Staged, "nama baru.txt").kind,
        ChangeKind::Renamed
    );
}

#[test]
fn a_conflict_has_no_parts_and_cannot_be_discarded() {
    let temp = repository(&[("a.txt", b"awal\n")]);
    let dir = temp.path();
    git(dir, &["switch", "-qc", "lain"]);
    save(dir, "a.txt", "lain\n");
    git(dir, &["switch", "-q", "main"]);
    save(dir, "a.txt", "main\n");
    let merge = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["merge", "-q", "lain"])
        .output()
        .unwrap();
    assert!(!merge.status.success());

    let before = fs::read(dir.join("a.txt")).unwrap();
    let (file, hunks) = parts(dir, Area::Conflicts, "a.txt");
    assert!(hunks.is_empty());
    message(discard(dir, &[file], no_trash));
    assert_eq!(fs::read(dir.join("a.txt")).unwrap(), before);
}

#[test]
fn discarding_goes_back_to_the_staged_version() {
    let mut files: Vec<(&str, &[u8])> = vec![
        ("a.txt", b"awal\n"),
        ("b.txt", b"awal\n"),
        ("hapus/h.txt", b"awal\n"),
    ];
    files.extend(ODD_NAMES.map(|name| (name, b"awal\n".as_slice())));
    let temp = repository(&files);
    let dir = temp.path();
    write(dir, "a.txt", "di-stage\n");
    write(dir, "staged-baru", "di-stage\n");
    git(dir, &["add", "a.txt", "staged-baru"]);
    for name in ["a.txt", "b.txt", "staged-baru"].iter().chain(&ODD_NAMES) {
        write(dir, name, "ubah\n");
    }
    fs::remove_dir_all(dir.join("hapus")).unwrap();

    let chosen = status(dir)
        .unstaged
        .into_iter()
        .filter(|change| change.path != Path::new("b.txt"))
        .collect::<Vec<_>>();
    assert_eq!(chosen.len(), 3 + ODD_NAMES.len());
    discard(dir, &chosen, no_trash).unwrap();

    let read = |name: &str| fs::read_to_string(dir.join(name)).unwrap();
    assert_eq!(read("a.txt"), "di-stage\n");
    assert_eq!(read("staged-baru"), "di-stage\n");
    assert_eq!(read("hapus/h.txt"), "awal\n");
    assert_eq!(read("b.txt"), "ubah\n");
    for name in ODD_NAMES {
        assert_eq!(read(name), "awal\n", "{name}");
    }
    let after = status(dir);
    assert_eq!(after.unstaged.len(), 1);
    assert_eq!(after.staged.len(), 2);
}

#[test]
fn new_files_go_to_the_trash() {
    let temp = repository(&[("a.txt", b"awal\n")]);
    let dir = temp.path();
    write(dir, "a.txt", "ubah\n");
    write(dir, "folder/baru.txt", "baru\n");
    write(dir, "dicatat.txt", "baru\n");
    git(dir, &["add", "--intent-to-add", "dicatat.txt"]);
    let changes = status(dir).unstaged;
    assert_eq!(changes.len(), 3);

    // Yang gagal dibuang tetap ada, dan yang lain belum disentuh.
    let reason = message(discard(dir, &changes, |_| Err("Volume is full.".into())));
    assert!(reason.ends_with("Volume is full."), "{reason}");
    assert_eq!(status(dir).unstaged, changes);

    let trashed = RefCell::new(Vec::new());
    discard(dir, &changes, |path| {
        trashed.borrow_mut().push(path.to_owned());
        fs::remove_file(path).map_err(|error| error.to_string())
    })
    .unwrap();
    let mut trashed = trashed.into_inner();
    trashed.sort();
    assert_eq!(
        trashed,
        [dir.join("dicatat.txt"), dir.join("folder/baru.txt")]
    );
    let after = status(dir);
    assert!(after.unstaged.is_empty() && after.staged.is_empty());
}

#[test]
fn edits_made_after_it_was_shown_are_never_discarded() {
    let names = ["a.txt", "stage.txt", "hapus.txt"];
    let temp = repository(&names.map(|name| (name, b"awal\n".as_slice())));
    let dir = temp.path();
    let show = || {
        git(dir, &["reset", "-q"]);
        write(dir, "a.txt", "ubah\n");
        write(dir, "stage.txt", "stage\n");
        git(dir, &["add", "stage.txt"]);
        write(dir, "stage.txt", "ubah\n");
        let _ = fs::remove_file(dir.join("hapus.txt"));
        write(dir, "baru.txt", "baru\n");
        let shown = status(dir).unstaged;
        assert_eq!(shown.len(), 4);
        shown
    };
    let contents = || {
        let read = |name: &str| fs::read(dir.join(name)).ok();
        [
            read("a.txt"),
            read("stage.txt"),
            read("hapus.txt"),
            read("baru.txt"),
        ]
    };
    // Nama yang disebut, lalu apa yang terjadi selagi dialognya terbuka.
    let meanwhile: [(&str, &dyn Fn()); 6] = [
        ("a.txt", &|| write(dir, "a.txt", "ubah\nlagi\n")),
        // Panjangnya sama persis.
        ("a.txt", &|| write(dir, "a.txt", "UBAH\n")),
        ("stage.txt", &|| {
            git(dir, &["reset", "-q", "stage.txt"]);
        }),
        ("a.txt", &|| {
            git(dir, &["add", "a.txt"]);
        }),
        ("hapus.txt", &|| write(dir, "hapus.txt", "ditulis ulang\n")),
        ("baru.txt", &|| write(dir, "baru.txt", "sudah diisi\n")),
    ];
    for (name, act) in meanwhile {
        let shown = show();
        act();
        let before = contents();
        let reason = message(discard(dir, &shown, no_trash));
        assert!(
            reason.starts_with(&format!("{name} has changed since it was shown")),
            "{reason}"
        );
        assert_eq!(contents(), before, "{name}");
    }

    discard(dir, &show(), |path| {
        fs::remove_file(path).map_err(|error| error.to_string())
    })
    .unwrap();
    assert!(status(dir).unstaged.is_empty());
}

#[test]
fn files_in_the_way_are_not_deleted() {
    let temp = repository(&[("a", b"awal\n"), ("d/isi", b"awal\n")]);
    let dir = temp.path();
    // Git tidak menampilkan `a/penting` sebagai file baru.
    fs::remove_file(dir.join("a")).unwrap();
    write(dir, "a/penting", "belum disimpan\n");
    let file = change(dir, Area::Unstaged, "a");
    let reason = message(discard(dir, &[file], no_trash));
    assert!(reason.contains("a is in its place"), "{reason}");
    assert!(dir.join("a/penting").exists());

    // File baru di tempat folder lama ikut dipilih, jadi boleh dibuang.
    fs::remove_dir_all(dir.join("a")).unwrap();
    fs::remove_dir_all(dir.join("d")).unwrap();
    write(dir, "d", "baru\n");
    let deleted = change(dir, Area::Unstaged, "d/isi");
    message(discard(dir, &[deleted], no_trash));
    assert_eq!(fs::read(dir.join("d")).unwrap(), b"baru\n");
    discard(dir, &status(dir).unstaged, |path| {
        fs::remove_file(path).map_err(|error| error.to_string())
    })
    .unwrap();
    assert_eq!(fs::read(dir.join("d/isi")).unwrap(), b"awal\n");
    assert!(status(dir).unstaged.is_empty());
}

#[test]
fn submodules_and_nested_repositories_are_never_discarded() {
    let remotes = Remotes::new(&["induk", "modul"]);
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
    save(&submodule, "a.txt", "baru\n");
    write(&submodule, "kerja.txt", "belum disimpan\n");
    let nested = induk.join("dalam");
    fs::create_dir(&nested).unwrap();
    git(&nested, &["init", "-qb", "main"]);
    configure(&nested);
    save(&nested, "a.txt", "sendiri\n");

    let changes = status(&induk).unstaged;
    assert_eq!(changes.len(), 2, "{changes:?}");
    for change in changes {
        assert!(!change.can_discard(), "{change:?}");
        message(discard(&induk, &[change], no_trash));
    }
    assert_eq!(fs::read(submodule.join("a.txt")).unwrap(), b"baru\n");
    assert!(submodule.join("kerja.txt").exists());
    assert!(nested.join("a.txt").exists());
}

/// Symlink dan izin eksekusi, yang di Windows tidak ada di folder kerja.
#[cfg(unix)]
mod unix {
    use std::os::unix::fs::{PermissionsExt as _, symlink};

    use super::*;

    #[test]
    fn permissions_are_not_part_of_the_content() {
        let temp = repository(&[("mode", b"a\n")]);
        let dir = temp.path();
        fs::set_permissions(dir.join("mode"), fs::Permissions::from_mode(0o755)).unwrap();
        assert!(parts(dir, Area::Unstaged, "mode").1.is_empty());

        write(dir, "mode", "b\n");
        let (file, hunks) = parts(dir, Area::Unstaged, "mode");
        stage_hunk(dir, &file, &hunks[0]).unwrap();
        assert_eq!(staged(dir, "mode"), b"b\n");
        assert!(git(dir, &["ls-files", "--stage", "mode"]).starts_with("100644"));
    }

    #[test]
    fn a_file_replaced_by_a_symlink_is_brought_back_whole() {
        let temp = repository(&[("a.txt", b"awal\n"), ("tipe", b"awal\n")]);
        let dir = temp.path();
        fs::remove_file(dir.join("tipe")).unwrap();
        symlink("a.txt", dir.join("tipe")).unwrap();

        let (file, hunks) = parts(dir, Area::Unstaged, "tipe");
        assert!(hunks.is_empty());
        discard(dir, &[file], no_trash).unwrap();
        assert!(!dir.join("tipe").is_symlink());
        assert_eq!(fs::read(dir.join("tipe")).unwrap(), b"awal\n");
        assert!(status(dir).is_clean());
    }
}
