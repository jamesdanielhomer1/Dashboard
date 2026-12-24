//! Git, for agents that change code: each works in its own copy of the project, on its own
//! branch. Hooks never run here, because a project's hooks are programs that nobody allowed.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use crate::{record::FileChange, settings::DIFF_LINES};

/// Runs Git and gives what it printed, or its error.
fn git(folder: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(folder)
        .args(["-c", "core.hooksPath=/dev/null"])
        .args(["-c", "core.fsmonitor=false"])
        .args(["-c", "commit.gpgSign=false"])
        .args(["-c", "core.quotePath=false"])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Git could not start: {e}"))?;
    let words = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    match output.status.success() {
        true => Ok(words(&output.stdout)),
        false => {
            let error = words(&output.stderr);
            let error = error.trim().lines().last().unwrap_or("Git failed");
            Err(error.trim_start_matches("fatal: ").to_string())
        }
    }
}

fn one_line(folder: &Path, args: &[&str]) -> Result<String, String> {
    git(folder, args).map(|text| text.trim().to_string())
}

/// The top folder of the repository around `folder`, and the branch it is on. None without a
/// repository, or when it has no commit or no branch to come back to.
pub fn repository(folder: &Path) -> Option<(PathBuf, String)> {
    let top = one_line(folder, &["rev-parse", "--show-toplevel"]).ok()?;
    let branch = one_line(folder, &["symbolic-ref", "--short", "HEAD"]).ok()?;
    head(folder).ok()?;
    Some((top.into(), branch))
}

pub fn head(folder: &Path) -> Result<String, String> {
    one_line(folder, &["rev-parse", "--verify", "HEAD"])
}

/// Letters, digits and dashes from a title, for the name of a branch.
pub fn branch_name(title: &str) -> String {
    let mut name = String::new();
    for c in title.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            name.push(c);
        } else if !name.ends_with('-') {
            name.push('-');
        }
    }
    let name: String = name.trim_matches('-').chars().take(40).collect();
    match name.trim_matches('-') {
        "" => "agent".into(),
        name => name.into(),
    }
}

/// A name that no branch has yet.
pub fn free_branch(repo: &Path, title: &str) -> String {
    let base = branch_name(title);
    let taken = |name: &str| {
        git(
            repo,
            &[
                "show-ref",
                "--verify",
                "--quiet",
                &format!("refs/heads/{name}"),
            ],
        )
        .is_ok()
    };
    let numbered = (2..).map(|n| format!("{base}-{n}"));
    let mut names = std::iter::once(base.clone()).chain(numbered);
    names.find(|name| !taken(name)).unwrap_or(base)
}

/// Makes the agent's own copy. The branch is made too, if it is not there yet.
pub fn add_tree(repo: &Path, tree: &Path, branch: &str, from: &str) -> Result<(), String> {
    let _ = git(repo, &["worktree", "prune"]);
    let place = tree.to_string_lossy();
    let exists = git(
        repo,
        &["rev-parse", "--verify", &format!("refs/heads/{branch}")],
    )
    .is_ok();
    match exists {
        true => git(repo, &["worktree", "add", "--quiet", &place, branch]),
        false => git(
            repo,
            &["worktree", "add", "--quiet", "-b", branch, &place, from],
        ),
    }?;
    Ok(())
}

pub fn remove_tree(repo: &Path, tree: &Path) -> Result<(), String> {
    if tree.exists() {
        git(
            repo,
            &["worktree", "remove", "--force", &tree.to_string_lossy()],
        )?;
    }
    Ok(())
}

pub fn delete_branch(repo: &Path, branch: &str) -> Result<(), String> {
    git(repo, &["branch", "-D", "--", branch]).map(drop)
}

/// Commits everything that changed. Gives the newest commit, also when nothing did.
pub fn commit(tree: &Path, title: &str, note: &str) -> Result<String, String> {
    git(tree, &["add", "--all"])?;
    if git(tree, &["diff", "--cached", "--quiet"]).is_err() {
        let mut args = Vec::new();
        // Someone who never told Git their name can still have an agent
        if one_line(tree, &["config", "user.email"]).is_err() {
            args.extend(["-c", "user.name=Agent", "-c", "user.email=agent@localhost"]);
        }
        args.extend(["commit", "--quiet", "--no-verify", "-m", title]);
        if !note.is_empty() {
            args.extend(["-m", note]);
        }
        git(tree, &args)?;
    }
    head(tree)
}

/// `to` is a commit, or None for the files as they are now.
fn range<'a>(from: &'a str, to: Option<&'a str>) -> Vec<&'a str> {
    let mut args = vec![
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--no-renames",
        from,
    ];
    args.extend(to);
    args
}

/// The files that changed since a commit, new ones included.
pub fn changes(tree: &Path, from: &str, to: Option<&str>) -> Result<Vec<FileChange>, String> {
    if to.is_none() {
        // Tells Git about new files without adding what is in them
        git(tree, &["add", "--all", "--intent-to-add"])?;
    }
    let mut args = vec!["diff", "--numstat", "-z"];
    args.extend(range(from, to));
    args.push("--");
    let text = git(tree, &args)?;
    let files = text.split('\0').filter_map(|entry| {
        let mut parts = entry.splitn(3, '\t');
        let (plus, minus, path) = (parts.next()?, parts.next()?, parts.next()?);
        Some(FileChange {
            path: path.to_string(),
            // A binary file has a dash here
            plus: plus.parse().unwrap_or(0),
            minus: minus.parse().unwrap_or(0),
        })
    });
    Ok(files.collect())
}

/// The changed lines of one file, without the lines above the first part.
pub fn diff(tree: &Path, from: &str, to: Option<&str>, path: &str) -> Result<String, String> {
    let mut args = vec!["diff"];
    args.extend(range(from, to));
    let path = format!(":(top,literal){path}");
    args.extend(["--", &path]);
    let text = git(tree, &args)?;
    let mut lines = text.lines().skip_while(|l| !l.starts_with("@@"));
    let shown: Vec<_> = lines.by_ref().take(DIFF_LINES).collect();
    let mut shown = shown.join("\n");
    if shown.is_empty() && !text.is_empty() {
        return Ok("This file has no lines to compare.".into());
    }
    let more = lines.count();
    if more > 0 {
        shown.push_str(&format!("\n… and {more} more lines"));
    }
    Ok(shown)
}

pub fn count(tree: &Path, from: &str) -> u32 {
    let text = one_line(tree, &["rev-list", "--count", &format!("{from}..HEAD")]);
    text.ok().and_then(|n| n.parse().ok()).unwrap_or(0)
}

pub enum Merged {
    Yes,
    /// Nothing was changed. These files have changes on both sides.
    Conflicts(Vec<String>),
}

/// Merges the agent's branch into the branch that the project folder is on.
pub fn merge(repo: &Path, base: &str, branch: &str, title: &str) -> Result<Merged, String> {
    let now = one_line(repo, &["symbolic-ref", "--short", "HEAD"]).unwrap_or_default();
    if now != base {
        return Err(format!(
            "The project folder is not on {base} now. Switch it to {base} first"
        ));
    }
    let open = git(repo, &["status", "--porcelain", "--untracked-files=no"])?;
    if !open.trim().is_empty() {
        return Err(format!(
            "The project folder has changes that are not committed: {}. Commit or undo them first",
            open.lines()
                .take(3)
                .map(|l| l[3..].to_string())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    let mut args = Vec::new();
    if one_line(repo, &["config", "user.email"]).is_err() {
        args.extend(["-c", "user.name=Agent", "-c", "user.email=agent@localhost"]);
    }
    let words = format!("Merge {branch}: {title}");
    args.extend([
        "merge",
        "--no-ff",
        "--no-verify",
        "--quiet",
        "-m",
        &words,
        "--",
        branch,
    ]);
    let Err(error) = git(repo, &args) else {
        return Ok(Merged::Yes);
    };
    let files = git(repo, &["diff", "--name-only", "--diff-filter=U", "-z"]).unwrap_or_default();
    let files: Vec<_> = files
        .split('\0')
        .filter(|f| !f.is_empty())
        .map(String::from)
        .collect();
    let _ = git(repo, &["merge", "--abort"]);
    match files.is_empty() {
        true => Err(format!("Git could not merge: {error}")),
        false => Ok(Merged::Conflicts(files)),
    }
}

/// What is in a project folder that would change how an agent works, and stays off until a
/// person trusts the folder.
pub fn own_rules(folder: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let is = |name: &str| folder.join(name).exists();
    if is("CLAUDE.md") || is(".claude/CLAUDE.md") || is(".claude/rules") || is("CLAUDE.local.md") {
        found.push("Instructions for agents (CLAUDE.md)".to_string());
    }
    for name in [".claude/settings.json", ".claude/settings.local.json"] {
        let text = fs::read_to_string(folder.join(name)).unwrap_or_default();
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
            continue;
        };
        for (event, list) in value["hooks"].as_object().into_iter().flatten() {
            let hooks = list.as_array().into_iter().flatten();
            for hook in hooks.flat_map(|h| h["hooks"].as_array().cloned().unwrap_or_default()) {
                let command = hook["command"].as_str().unwrap_or("something");
                found.push(format!("On {event} it runs: {command}"));
            }
        }
        for (kind, words) in [
            ("allow", "Allows without asking"),
            ("deny", "Forbids"),
            ("ask", "Always asks for"),
        ] {
            let list = value["permissions"][kind].as_array().into_iter().flatten();
            let rules: Vec<_> = list.filter_map(|r| r.as_str()).collect();
            if !rules.is_empty() {
                found.push(format!("{words}: {}", rules.join(", ")));
            }
        }
    }
    let text = fs::read_to_string(folder.join(".mcp.json")).unwrap_or_default();
    let servers: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    for (name, server) in servers["mcpServers"].as_object().into_iter().flatten() {
        let what = server["command"].as_str().or(server["url"].as_str());
        found.push(format!(
            "Starts the tool server {name}: {}",
            what.unwrap_or("?")
        ));
    }
    if is(".claude/skills") || is(".claude/agents") || is(".claude/commands") {
        found.push("Its own skills, helpers and commands".into());
    }
    found
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::testing::temp_dir;

    pub fn run(folder: &Path, args: &[&str]) -> String {
        one_line(folder, args).unwrap()
    }

    /// A repository with one commit, on the branch main.
    pub fn project() -> PathBuf {
        let dir = temp_dir().join("app");
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(dir.join("src/a.txt"), "one\ntwo\nthree\n").unwrap();
        run(&dir, &["init", "--quiet", "-b", "main"]);
        commit(&dir, "Start", "").unwrap();
        dir
    }

    fn change(path: &str, plus: u32, minus: u32) -> FileChange {
        FileChange {
            path: path.into(),
            plus,
            minus,
        }
    }

    #[test]
    fn a_branch_gets_a_free_and_plain_name() {
        assert_eq!(branch_name("Fix the Login (again)!"), "fix-the-login-again");
        assert_eq!(branch_name("---"), "agent");
        assert_eq!(branch_name("é"), "agent");
        assert_eq!(branch_name(&"ab ".repeat(30)).len(), 40);
        let repo = project();
        assert_eq!(free_branch(&repo, "Main"), "main-2");
        run(&repo, &["branch", "main-2"]);
        assert_eq!(free_branch(&repo, "Main"), "main-3");
        assert_eq!(free_branch(&repo, "Other"), "other");
    }

    #[test]
    fn a_folder_without_commits_has_no_repository_to_work_in() {
        let dir = temp_dir();
        assert!(repository(&dir).is_none());
        run(&dir, &["init", "--quiet", "-b", "main"]);
        assert!(repository(&dir).is_none());
        let repo = project();
        let (top, branch) = repository(&repo.join("src")).unwrap();
        assert_eq!(
            (top.canonicalize().unwrap(), branch),
            (repo.canonicalize().unwrap(), "main".into())
        );
    }

    #[test]
    fn work_in_the_copy_is_seen_committed_and_merged() {
        let repo = project();
        // A hook of the project must never run
        let hooks = repo.join(".git/hooks");
        fs::create_dir_all(&hooks).unwrap();
        for hook in [
            "pre-commit",
            "post-checkout",
            "commit-msg",
            "post-merge",
            "pre-merge-commit",
        ] {
            use std::os::unix::fs::PermissionsExt;
            let mark = repo.with_file_name("hook-ran");
            let file = hooks.join(hook);
            fs::write(&file, format!("#!/bin/sh\ntouch {}\n", mark.display())).unwrap();
            fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let tree = repo.with_file_name("tree");
        let start = head(&repo).unwrap();
        add_tree(&repo, &tree, "work", &start).unwrap();
        fs::write(tree.join("src/a.txt"), "one\n2\nthree\n").unwrap();
        fs::write(tree.join("new file.txt"), "x\ny\n").unwrap();
        let both = [change("new file.txt", 2, 0), change("src/a.txt", 1, 1)];
        assert_eq!(changes(&tree, &start, None).unwrap(), both);
        let new = diff(&tree, &start, None, "new file.txt").unwrap();
        assert!(new.starts_with("@@") && new.ends_with("+x\n+y"), "{new}");

        let first = commit(&tree, "Change it", "A note").unwrap();
        assert_ne!(first, start);
        let said = one_line(&tree, &["log", "-1", "--format=%s: %b"]).unwrap();
        assert_eq!(said, "Change it: A note");
        assert_eq!(commit(&tree, "Nothing", "").unwrap(), first);
        fs::write(tree.join("later"), "z\n").unwrap();
        assert_eq!(changes(&tree, &start, Some(&first)).unwrap(), both);
        assert_eq!(
            changes(&tree, &first, None).unwrap(),
            [change("later", 1, 0)]
        );
        assert_eq!(count(&tree, &start), 1);
        assert_eq!(
            fs::read_to_string(repo.join("src/a.txt")).unwrap(),
            "one\ntwo\nthree\n"
        );

        assert!(matches!(
            merge(&repo, "main", "work", "T").unwrap(),
            Merged::Yes
        ));
        assert_eq!(
            fs::read_to_string(repo.join("src/a.txt")).unwrap(),
            "one\n2\nthree\n"
        );
        assert_eq!(run(&repo, &["log", "-1", "--format=%s"]), "Merge work: T");
        remove_tree(&repo, &tree).unwrap();
        assert!(!tree.exists());
        remove_tree(&repo, &tree).unwrap();
        // The branch is still there, so work can go on
        add_tree(&repo, &tree, "work", "main").unwrap();
        assert_eq!(head(&tree).unwrap(), first);
        remove_tree(&repo, &tree).unwrap();
        delete_branch(&repo, "work").unwrap();
        assert!(!repo.with_file_name("hook-ran").exists());
    }

    #[test]
    fn a_merge_that_cannot_work_changes_nothing() {
        let repo = project();
        let tree = repo.with_file_name("tree");
        add_tree(&repo, &tree, "work", "main").unwrap();
        fs::write(tree.join("src/a.txt"), "one\nTWO\nthree\n").unwrap();
        commit(&tree, "Theirs", "").unwrap();
        fs::write(repo.join("src/a.txt"), "one\nzwei\nthree\n").unwrap();
        let open = merge(&repo, "main", "work", "T").err().unwrap();
        assert!(open.contains("src/a.txt"), "{open}");
        let mine = commit(&repo, "Mine", "").unwrap();
        let Merged::Conflicts(files) = merge(&repo, "main", "work", "T").unwrap() else {
            panic!("it merged");
        };
        assert_eq!(files, ["src/a.txt"]);
        assert_eq!(head(&repo).unwrap(), mine);
        assert_eq!(
            fs::read_to_string(repo.join("src/a.txt")).unwrap(),
            "one\nzwei\nthree\n"
        );
        run(&repo, &["checkout", "--quiet", "-b", "other"]);
        let elsewhere = merge(&repo, "main", "work", "T").err().unwrap();
        assert!(elsewhere.contains("not on main"));
    }

    #[test]
    fn long_and_binary_changes_are_kept_short() {
        let repo = project();
        let start = head(&repo).unwrap();
        fs::write(repo.join("long"), "x\n".repeat(DIFF_LINES + 10)).unwrap();
        fs::write(repo.join("bin"), [0, 1, 2]).unwrap();
        assert_eq!(
            changes(&repo, &start, None).unwrap()[0],
            change("bin", 0, 0)
        );
        let long = diff(&repo, &start, None, "long").unwrap();
        assert!(
            long.ends_with("… and 11 more lines"),
            "{}",
            &long[long.len() - 40..]
        );
        assert!(
            diff(&repo, &start, None, "bin")
                .unwrap()
                .contains("no lines")
        );
        assert_eq!(diff(&repo, &start, None, "src/a.txt").unwrap(), "");
    }

    #[test]
    fn each_kind_of_rules_is_noticed_alone() {
        for name in [
            "CLAUDE.md",
            "CLAUDE.local.md",
            ".claude/CLAUDE.md",
            ".claude/rules",
            ".claude/skills",
            ".claude/agents",
            ".claude/commands",
        ] {
            let dir = temp_dir();
            fs::create_dir_all(dir.join(name)).unwrap();
            assert_eq!(own_rules(&dir).len(), 1, "{name}");
        }
    }

    #[test]
    fn what_a_folder_brings_along_is_listed() {
        let dir = temp_dir();
        assert!(own_rules(&dir).is_empty());
        fs::create_dir_all(dir.join(".claude/skills")).unwrap();
        fs::write(dir.join("CLAUDE.md"), "Rules").unwrap();
        fs::write(
            dir.join(".claude/settings.json"),
            r#"{"permissions":{"allow":["Bash(ls)","Read"],"deny":[]},
                "hooks":{"Stop":[{"hooks":[{"type":"command","command":"make check"}]}]}}"#,
        )
        .unwrap();
        fs::write(
            dir.join(".mcp.json"),
            r#"{"mcpServers":{"db":{"command":"db-tools"}}}"#,
        )
        .unwrap();
        let all = own_rules(&dir).join("\n");
        for part in [
            "CLAUDE.md",
            "On Stop it runs: make check",
            "Bash(ls), Read",
            "db: db-tools",
            "skills",
        ] {
            assert!(all.contains(part), "{part} in {all}");
        }
        assert!(!all.contains("Forbids"));
    }
}
