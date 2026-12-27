//! Program git pilihan pengguna dipakai semua perintah.

mod common;

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use common::Remotes;

fn script(folder: &Path, name: &str, unix: &str, windows: &str) -> PathBuf {
    if cfg!(windows) {
        let program = folder.join(format!("{name}.cmd"));
        fs::write(&program, windows.replace('\n', "\r\n")).unwrap();
        program
    } else {
        let program = folder.join(name);
        // Ditulis oleh proses lain: Linux menolak menjalankan program yang masih
        // terbuka untuk ditulis.
        let write = Command::new("/bin/sh")
            .args(["-c", r#"printf '%s' "$2" > "$1"; chmod 755 "$1""#, "sh"])
            .arg(&program)
            .arg(unix)
            .status();
        assert!(write.unwrap().success());
        program
    }
}

#[test]
fn every_command_uses_the_chosen_git_program() {
    let remotes = Remotes::new(&["app"]);
    let (repo, _) = remotes.pair("app");
    let folder = remotes.path();
    let real = gitok_core::find_program("git").unwrap();
    let log = folder.join("calls.txt");
    let wrapper = script(
        &folder,
        "my git",
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nexec '{}' \"$@\"\n",
            log.display(),
            real.display()
        ),
        &format!(
            "@echo off\necho %*>> \"{}\"\n\"{}\" %*\n",
            log.display(),
            real.display()
        ),
    );

    assert!(gitok_core::git_version(Path::new("git")).is_err());
    let version = gitok_core::git_version(&wrapper).unwrap();
    assert!(version.starts_with("git version"), "{version}");
    let not_git = script(
        &folder,
        "other",
        "#!/bin/sh\necho hello\n",
        "@echo off\necho hello\n",
    );
    let error = gitok_core::git_version(&not_git).unwrap_err().to_string();
    assert!(error.contains("is not Git"), "{error}");
    let error = gitok_core::git_version(&folder.join("missing"))
        .unwrap_err()
        .to_string();
    assert!(error.contains("could not be run"), "{error}");

    gitok_core::set_git_program(Some(wrapper));
    let entries = gitok_core::remotes(&repo).unwrap();
    assert_eq!(entries.len(), 1);
    gitok_core::add_remote(&repo, "backup", "https://example.org/backup.git").unwrap();
    let called = fs::read_to_string(&log).unwrap();
    assert!(called.contains("remote -v"), "{called}");
    assert!(called.contains("remote add"), "{called}");
    assert_eq!(common::status(&repo).branch.label(), "main");

    gitok_core::set_git_program(None);
    assert_eq!(gitok_core::remotes(&repo).unwrap().len(), 2);
}
