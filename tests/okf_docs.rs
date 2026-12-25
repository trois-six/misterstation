//! Checks that the repository's markdown follows OKF v0.2 conformance
//! (§11): every concept document has a frontmatter block with a non-empty
//! `type`, `index.md` files carry no frontmatter (except `okf_version` at
//! the bundle root). Git holds the history: no `log.md`, no `generated` or
//! `verified` date in a frontmatter, no date in the text of `docs/`. The
//! repository's `README.md` is GitHub's landing page and stays plain.
//! Links between documents are relative (OKF §6) so GitHub follows them,
//! and must point at a file or directory that exists.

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

/// The first line of the text (after the frontmatter) with a `20YY-MM-DD`
/// date. A version tag (`UpdateAll_2026-12-10`) or a longer name keeps its
/// date: only one with nothing glued before it counts.
fn dated_line(text: &str) -> Option<&str> {
    let skip = frontmatter(text).map_or(0, |fm| fm.len() + 2);
    text.lines().skip(skip).find(|line| {
        let b = line.as_bytes();
        b.windows(10).enumerate().any(|(i, w)| {
            let shape = w.iter().enumerate().all(|(k, c)| match k {
                4 | 7 => *c == b'-',
                _ => c.is_ascii_digit(),
            });
            let glued = i > 0 && (b[i - 1].is_ascii_alphanumeric() || b"_-/".contains(&b[i - 1]));
            shape && w.starts_with(b"20") && !glued
        })
    })
}

fn check(path: &Path, bundle_root: &Path) -> Result<(), String> {
    let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let name = path.file_name().unwrap().to_string_lossy();
    if path.starts_with(bundle_root)
        && let Some(l) = dated_line(&text)
    {
        return Err(format!("dates are in git, not in the document: {l}"));
    }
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
        "log.md" => Err("the history of the documents is in git".into()),
        _ => {
            let fm = frontmatter(&text).ok_or("missing YAML frontmatter block")?;
            let has_type = fm.iter().any(|l| {
                l.strip_prefix("type:")
                    .is_some_and(|v| !v.trim().is_empty())
            });
            if !has_type {
                return Err("frontmatter lacks a non-empty `type`".into());
            }
            let dated = |l: &&&str| l.starts_with("generated:") || l.starts_with("verified:");
            match fm.iter().find(dated) {
                Some(l) => Err(format!("dates are in git, not in the document: {l}")),
                None => Ok(()),
            }
        }
    }
}

#[test]
fn dates_are_found_and_version_tags_are_not() {
    assert!(dated_line("---\nx: 2026-01-02\n---\nplain").is_none());
    assert!(dated_line("measured (2026-01-02)").is_some());
    assert!(dated_line("release `UpdateAll_2026-12-10_22.45`").is_none());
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

/// Returns the targets of the inline links of `text`, outside fenced
/// blocks and code spans.
fn link_targets(text: &str) -> Vec<&str> {
    let mut targets = Vec::new();
    let mut fence = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fence = !fence;
            continue;
        }
        if fence {
            continue;
        }
        // Even pieces are outside code spans.
        for piece in line.split('`').step_by(2) {
            let mut rest = piece;
            while let Some(start) = rest.find("](") {
                rest = &rest[start + 2..];
                let end = rest.find(')').unwrap_or(rest.len());
                targets.push(&rest[..end]);
                rest = &rest[end..];
            }
        }
    }
    targets
}

#[test]
fn markdown_links_are_relative_and_resolve() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    markdown_files(root, &mut files);
    files.push(root.join("README.md"));
    let mut failures = Vec::new();
    for file in &files {
        let text = fs::read_to_string(file).unwrap();
        let shown = file.strip_prefix(root).unwrap().display();
        for target in link_targets(&text) {
            let path = target.split('#').next().unwrap();
            if path.is_empty() || path.contains("://") || path.starts_with("mailto:") {
                continue;
            }
            if path.starts_with('/') {
                failures.push(format!(
                    "{shown}: {target}: root links break on GitHub, use a relative path"
                ));
            } else if !file.parent().unwrap().join(path).exists() {
                failures.push(format!("{shown}: {target}: no such file"));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "broken markdown links:\n{}",
        failures.join("\n")
    );
}
