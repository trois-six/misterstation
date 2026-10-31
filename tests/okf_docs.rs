//! Checks that the repository's markdown follows OKF v0.2 conformance
//! (§11): every concept document has a frontmatter block with a non-empty
//! `type`, `index.md` files carry no frontmatter (except `okf_version` at
//! the bundle root) and `log.md` files use `YYYY-MM-DD` date headings. The
//! repository's `README.md` is GitHub's landing page and stays plain.

use std::fs;
use std::path::{Path, PathBuf};

fn markdown_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if path.is_dir() {
            if !name.starts_with('.') && name != "target" {
                markdown_files(&path, out);
            }
        } else if name.ends_with(".md")
            && !(name == "README.md" && dir == Path::new(env!("CARGO_MANIFEST_DIR")))
        {
            out.push(path);
        }
    }
}

/// Returns the frontmatter lines, if the file starts with a `---` block.
fn frontmatter(text: &str) -> Option<Vec<&str>> {
    let mut lines = text.lines();
    if lines.next()?.trim_end() != "---" {
        return None;
    }
    let mut block = Vec::new();
    for line in lines {
        if line.trim_end() == "---" {
            return Some(block);
        }
        block.push(line);
    }
    None
}

fn check(path: &Path, bundle_root: &Path) -> Result<(), String> {
    let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let name = path.file_name().unwrap().to_string_lossy();
    match name.as_ref() {
        "index.md" => match frontmatter(&text) {
            None => Ok(()),
            Some(fm) if path.parent() == Some(bundle_root) => {
                let keys: Vec<_> = fm.iter().filter(|l| !l.trim().is_empty()).collect();
                if keys.iter().all(|l| l.starts_with("okf_version:")) {
                    Ok(())
                } else {
                    Err("bundle-root index.md frontmatter may only hold okf_version".into())
                }
            }
            Some(_) => Err("index.md must not have frontmatter".into()),
        },
        "log.md" => {
            for line in text.lines().filter(|l| l.starts_with("## ")) {
                let date = line[3..].trim();
                let ok = date.len() == 10
                    && date.chars().enumerate().all(|(i, c)| {
                        if i == 4 || i == 7 {
                            c == '-'
                        } else {
                            c.is_ascii_digit()
                        }
                    });
                if !ok {
                    return Err(format!("log.md heading is not YYYY-MM-DD: {line}"));
                }
            }
            Ok(())
        }
        _ => {
            let fm = frontmatter(&text).ok_or("missing YAML frontmatter block")?;
            let has_type = fm.iter().any(|l| {
                l.strip_prefix("type:")
                    .is_some_and(|v| !v.trim().is_empty())
            });
            if has_type {
                Ok(())
            } else {
                Err("frontmatter lacks a non-empty `type`".into())
            }
        }
    }
}

#[test]
fn markdown_documents_conform_to_okf_0_2() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let bundle_root = root.join("docs");
    let mut files = Vec::new();
    markdown_files(root, &mut files);
    let failures: Vec<String> = files
        .iter()
        .filter_map(|f| {
            check(f, &bundle_root)
                .err()
                .map(|e| format!("{}: {e}", f.strip_prefix(root).unwrap().display()))
        })
        .collect();
    assert!(
        failures.is_empty(),
        "OKF v0.2 violations:\n{}",
        failures.join("\n")
    );
}
