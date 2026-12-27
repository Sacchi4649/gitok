//! Cegah nama lama dari audit penamaan muncul lagi di kedua crate.
//! Baca token agar komentar, pesan, dan data contoh tidak dianggap nama kode.

use std::{fs, path::Path};

use proc_macro2::{TokenStream, TokenTree};

const RENAMED: &[(&str, &str)] = &[
    ("bermasalah", "conflicting"),
    ("fitur", "feature"),
    ("induk", "parent"),
    ("inti", "core"),
    ("modul", "module"),
    ("topik", "topic"),
];

// Cocokkan kata utuh dalam snake_case, SCREAMING_SNAKE_CASE dan UpperCamelCase.
// Misalnya, `module` tidak boleh dianggap sebagai nama lama `modul`.
fn name_words(name: &str) -> impl Iterator<Item = &str> {
    name.trim_start_matches("r#").split('_').flat_map(|part| {
        let mut start = 0;
        part.match_indices(char::is_uppercase)
            .map(|(index, _)| index)
            .filter(move |&index| index > 0 && part.as_bytes()[index - 1].is_ascii_lowercase())
            .chain([part.len()])
            .map(move |end| {
                let word = &part[start..end];
                start = end;
                word
            })
    })
}

fn check_tokens(tokens: TokenStream, path: &Path, problems: &mut Vec<String>) {
    for token in tokens {
        match token {
            TokenTree::Group(group) => check_tokens(group.stream(), path, problems),
            TokenTree::Ident(ident) => {
                let name = ident.to_string();
                for word in name_words(&name) {
                    if let Some((_, replacement)) = RENAMED
                        .iter()
                        .find(|(old, _)| word.eq_ignore_ascii_case(old))
                    {
                        let line = ident.span().start().line;
                        problems.push(format!(
                            "{}:{line}: use '{replacement}' instead of '{word}' in '{name}'",
                            path.display()
                        ));
                    }
                }
            }
            TokenTree::Punct(_) | TokenTree::Literal(_) => {}
        }
    }
}

#[test]
fn only_complete_identifier_words_are_checked() {
    let mut problems = Vec::new();
    let (old, _) = RENAMED[0];
    let names = [
        format!("{}Branch", old[..1].to_uppercase() + &old[1..]),
        format!("check_{old}"),
        old.to_uppercase(),
    ];
    let [branch, function, constant] = &names;
    let code = format!(
        r#"
        // {old}
        struct {branch};
        fn {function}() {{ assert_eq!(module, "{old}"); }}
        const {constant}: usize = 0;
    "#
    );
    check_tokens(code.parse().unwrap(), Path::new("sample.rs"), &mut problems);
    assert_eq!(problems.len(), 3, "{problems:?}");
    for (problem, name) in problems.iter().zip(&names) {
        assert!(problem.contains(name), "{problem}");
    }
}

fn check_folder(folder: &Path, problems: &mut Vec<String>) {
    for entry in fs::read_dir(folder).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            check_folder(&path, problems);
        } else if kind.is_file() && path.extension().is_some_and(|ext| ext == "rs") {
            let source = fs::read_to_string(&path).unwrap();
            let tokens = source
                .parse()
                .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            check_tokens(tokens, &path, problems);
        }
    }
}

#[test]
fn retired_identifiers_stay_out_of_rust_code() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut problems = Vec::new();
    for package in ["gitok-app", "gitok-core"] {
        for folder in ["src", "tests"] {
            check_folder(&crates.join(package).join(folder), &mut problems);
        }
    }
    problems.sort();
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
