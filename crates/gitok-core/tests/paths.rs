//! Nama dan letak file yang tidak biasa: harus terbaca utuh, dan operasi tidak
//! boleh salah sasaran.

mod common;

use std::{
    fs,
    path::{Path, PathBuf},
};

use common::{NoTrash, ODD_NAMES, Remotes, commit, git, real, repository, save, status, write};
use gitok_core::{
    Area, Change, ChangeKind, Diff, Workspace, add_worktree, details, diff, discard, log,
    remove_worktree, stage, unstage, worktrees,
};

fn root(folder: &Path) -> PathBuf {
    Workspace::open(folder).unwrap().root().path.clone()
}

fn patch(dir: &Path, change: &Change) -> String {
    match diff(dir, Area::Unstaged, change).unwrap() {
        Diff::Patch(patch) => patch,
        Diff::TooLarge => panic!("too large"),
    }
}

#[test]
fn unusual_names_survive_every_step() {
    // Lebih panjang dari batas lama Windows, yaitu 260 karakter.
    let long = format!("{}/file.txt", ["a very long folder name"; 14].join("/"));
    assert!(long.len() > 260);
    let mut names = vec![
        long.as_str(),
        "日本語/ملف 🦀.txt",
        // `é` sebagai satu karakter.
        "caf\u{e9}.txt",
        "dot..two",
        " leading space",
    ];
    names.extend(ODD_NAMES);
    let temp = repository(&[("a.txt", b"initial\n")]);
    let dir = temp.path();
    git(dir, &["config", "core.longpaths", "true"]);
    for name in &names {
        write(dir, name, "one\n");
    }

    let shown = status(dir).unstaged;
    let mut found = shown.iter().map(|change| &change.path).collect::<Vec<_>>();
    let mut expected = names.iter().map(Path::new).collect::<Vec<_>>();
    found.sort();
    expected.sort();
    assert_eq!(found, expected);
    for change in &shown {
        assert!(patch(dir, change).ends_with("+one\n"), "{change:?}");
    }

    stage(dir, &shown).unwrap();
    let staged = status(dir).staged;
    assert_eq!(staged.len(), names.len());
    unstage(dir, &staged[..1]).unwrap();
    assert_eq!(status(dir).unstaged.len(), 1);
    stage(dir, &status(dir).unstaged).unwrap();
    commit(dir, "name").unwrap();
    let commit = &log(dir, 1).unwrap().commits[0];
    assert_eq!(details(dir, commit).unwrap().changes.len(), names.len());

    for name in &names {
        write(dir, name, "two\n");
    }
    discard(dir, &status(dir).unstaged, &NoTrash).unwrap();
    for name in &names {
        assert_eq!(fs::read(dir.join(name)).unwrap(), b"one\n", "{name}");
    }
    assert!(status(dir).is_clean());
}

#[test]
fn renaming_only_the_letter_case_keeps_the_file() {
    let temp = repository(&[("name.txt", b"initial\n")]);
    let dir = temp.path();
    git(dir, &["mv", "name.txt", "NAME.txt"]);
    write(dir, "NAME.txt", "initial\nedit\n");

    let change = status(dir).staged.remove(0);
    assert_eq!(change.kind, ChangeKind::Renamed);
    assert_eq!(change.path, Path::new("NAME.txt"));
    assert_eq!(change.original.as_deref(), Some(Path::new("name.txt")));
    unstage(dir, &[change]).unwrap();
    assert_eq!(fs::read(dir.join("NAME.txt")).unwrap(), b"initial\nedit\n");
    stage(dir, &status(dir).unstaged).unwrap();
    commit(dir, "replace").unwrap();
    assert!(status(dir).is_clean());
    assert_eq!(fs::read(dir.join("NAME.txt")).unwrap(), b"initial\nedit\n");
}

#[test]
fn a_project_is_the_same_however_it_is_opened() {
    let remotes = Remotes::new(&["app", "sub"]);
    let (sub, _) = remotes.pair("sub");
    let app = remotes.clone("app", "Main Project");
    git(
        &app,
        &["submodule", "-q", "add", sub.to_str().unwrap(), "libs/sub"],
    );
    git(&app, &["commit", "-qm", "initial"]);
    let submodule = app.join("libs/sub");

    let mut routes = vec![app.clone(), app.join("libs"), app.join("libs/..")];
    #[cfg(unix)]
    {
        let link = remotes.path().join("link");
        std::os::unix::fs::symlink(&app, &link).unwrap();
        routes.extend([link.join("libs"), link]);
    }
    // Hanya di sistem file yang tidak membedakan huruf besar dan kecil.
    let lower = remotes.path().join("main project");
    if lower.exists() {
        routes.push(lower);
    }
    for route in routes {
        let workspace = Workspace::open(&route).unwrap();
        assert_eq!(workspace.root().path, app, "{route:?}");
        assert_eq!(workspace.repos[1].path, submodule, "{route:?}");
    }
    // Submodule yang dibuka sendiri tetap repo yang sama.
    assert_eq!(root(&submodule), submodule);
}

#[test]
fn worktrees_of_one_repository_are_told_apart() {
    let temp = repository(&[("a.txt", b"initial\n")]);
    let main = real(temp.path());
    let folders = tempfile::TempDir::new().unwrap();
    // Dibaca per baris, yang kedua akan disangka folder yang pertama.
    let names = if cfg!(windows) {
        ["two", "two lines"]
    } else {
        ["two", "two\nlines"]
    };
    let paths = names.map(|name| real(folders.path()).join(name));
    for (path, branch) in paths.iter().zip(["one", "two"]) {
        add_worktree(&main, path, branch).unwrap();
    }

    let all = worktrees(&main, &main).unwrap().entries;
    let listed = all.iter().map(|entry| &entry.path).collect::<Vec<_>>();
    assert_eq!(listed, [&main, &paths[0], &paths[1]]);
    assert!(all.iter().all(|entry| !entry.is_missing));
    for path in &paths {
        assert_eq!(&root(path), path);
        let here = worktrees(path, path).unwrap().entries;
        let current = here.iter().filter(|entry| entry.is_current);
        assert_eq!(current.map(|entry| &entry.path).collect::<Vec<_>>(), [path]);
    }

    // Didaftarkan dari terminal lewat symlink: tetap folder yang sama.
    #[cfg(unix)]
    {
        let link = real(folders.path()).join("link");
        std::os::unix::fs::symlink(folders.path(), &link).unwrap();
        let path = link.join("via-link");
        git(
            &main,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "three",
                path.to_str().unwrap(),
            ],
        );
        let listed = worktrees(&main, &main).unwrap().entries.pop().unwrap();
        assert_eq!(listed.path, real(folders.path()).join("via-link"));
        assert_eq!(root(&path), listed.path);
    }

    // Yang diubah hanya worktree yang dipilih.
    save(&paths[0], "a.txt", "edit\n");
    assert_eq!(fs::read(main.join("a.txt")).unwrap(), b"initial\n");
    remove_worktree(&main, &all[2].path).unwrap();
    assert!(!paths[1].exists() && paths[0].join("a.txt").exists());
}

#[cfg(unix)]
#[test]
fn new_symlinks_show_where_they_point() {
    let temp = repository(&[("folder/a.txt", b"initial\n")]);
    let dir = temp.path();
    for (name, target) in [("to-folder", "folder"), ("dangling", "does/not/exist")] {
        std::os::unix::fs::symlink(target, dir.join(name)).unwrap();
        let shown = status(dir).unstaged;
        let change = shown.iter().find(|change| change.path == Path::new(name));
        let shown = patch(dir, change.unwrap());
        assert!(shown.contains(&format!("\n+{target}\n")), "{shown}");

        // Sama dengan patch git setelah di-stage, kecuali baris hash-nya.
        git(dir, &["add", name]);
        let staged = git(dir, &["diff", "--cached", "--no-color", "--", name]);
        let staged = staged.lines().filter(|line| !line.starts_with("index "));
        assert!(shown.lines().eq(staged), "{shown}");
        git(dir, &["reset", "-q"]);
    }
}
