//! The current git branch, read from `.git/HEAD` without running git.

use std::fs;
use std::path::Path;

/// The repository's top folder.
pub fn repo_root(cwd: &str) -> Option<String> {
    let mut dir = Path::new(cwd);
    loop {
        if dir.join(".git").exists() {
            return dir.to_str().map(String::from);
        }
        dir = dir.parent()?;
    }
}

pub fn branch(cwd: &str) -> Option<String> {
    let mut dir = Path::new(cwd);
    loop {
        let dot_git = dir.join(".git");
        if dot_git.is_dir() {
            return head_branch(&dot_git.join("HEAD"));
        }
        if dot_git.is_file() {
            // A worktree or submodule: ".git" is a file pointing at the real git dir.
            let text = fs::read_to_string(&dot_git).ok()?;
            let target = text.strip_prefix("gitdir:")?.trim();
            let git_dir = if Path::new(target).is_absolute() {
                target.into()
            } else {
                dir.join(target)
            };
            return head_branch(&git_dir.join("HEAD"));
        }
        dir = dir.parent()?;
    }
}

fn head_branch(head: &Path) -> Option<String> {
    let text = fs::read_to_string(head).ok()?;
    let text = text.trim();
    match text.strip_prefix("ref: refs/heads/") {
        Some(name) => Some(name.to_string()),
        None => Some(text.chars().take(7).collect()), // detached HEAD: short hash
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_branch_and_detached_head() {
        let dir = std::env::temp_dir().join(format!("blockterm-git-{}", std::process::id()));
        let sub = dir.join("a/b");
        fs::create_dir_all(&sub).unwrap();
        fs::create_dir_all(dir.join(".git")).unwrap();
        fs::write(dir.join(".git/HEAD"), "ref: refs/heads/feature/x\n").unwrap();
        assert_eq!(branch(sub.to_str().unwrap()).as_deref(), Some("feature/x"));
        fs::write(dir.join(".git/HEAD"), "0123456789abcdef\n").unwrap();
        assert_eq!(branch(sub.to_str().unwrap()).as_deref(), Some("0123456"));
        fs::remove_dir_all(&dir).unwrap();
    }
}
