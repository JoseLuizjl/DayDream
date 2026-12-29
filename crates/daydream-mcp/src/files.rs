//! Clients name files; they never choose paths.

use std::path::{Path, PathBuf};

use daydream_core::project::EXTENSION;

const RESERVED: [&str; 4] = ["con", "prn", "aux", "nul"];

/// Accept a plain file name without extension, separators or device names.
pub fn check_name(name: &str) -> Result<&str, String> {
    let lower = name.to_ascii_lowercase();
    let device = RESERVED.contains(&lower.as_str())
        || (lower.len() == 4 && (lower.starts_with("com") || lower.starts_with("lpt")) && lower.ends_with(|c: char| c.is_ascii_digit()));
    let plain = name.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'));
    if name.is_empty() || name.chars().count() > 64 || !plain || name.trim() != name || device {
        return Err("a file name takes 1 to 64 letters, digits, spaces, dashes or underscores, without extension".into());
    }
    Ok(name)
}

/// The file for `name` inside `folder`. Links are refused so that a name can
/// never lead outside the folder.
pub fn resolve(folder: &Path, name: &str, extension: &str) -> Result<PathBuf, String> {
    let path = folder.join(format!("{}.{extension}", check_name(name)?));
    match path.symlink_metadata() {
        Ok(m) if !m.is_file() => Err(format!("{name}.{extension} is not a regular file")),
        _ => Ok(path),
    }
}

pub fn list_projects(folder: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut names: Vec<String> = entries
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == EXTENSION))
        .filter_map(|p| Some(p.file_stem()?.to_str()?.to_owned()))
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_cannot_leave_the_folder() {
        for bad in ["", "..", "../x", "a/b", "a\\b", "C:x", "a.b", " a", "nul", "COM1", "x\0", &"a".repeat(65)] {
            assert!(check_name(bad).is_err(), "{bad:?} should be refused");
        }
        for good in ["Mira", "study 2", "José_final-3"] {
            assert!(check_name(good).is_ok(), "{good:?} should be accepted");
        }
    }
}
