//! Dijalankan untuk kedua kanal: tanpa fitur, dan dengan `--features production`.

use std::process::Command;

#[test]
fn version_names_the_channel() {
    let (name, id) = if cfg!(feature = "production") {
        ("Gitok", "local.gitok")
    } else {
        ("Gitok Dev", "local.gitok.dev")
    };
    let output = Command::new(env!("CARGO_BIN_EXE_gitok"))
        .arg("--version")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().trim(),
        format!("{name} {} ({id})", env!("CARGO_PKG_VERSION"))
    );
}
