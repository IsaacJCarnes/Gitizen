//! Remotes and syncing: listing and adding remotes, publishing the
//! repository to the signed-in GitHub account, and fetch, pull and push for
//! the current branch.
//!
//! Network commands can take a while, so they run on a blocking thread
//! (like the AI command) and the window keeps answering meanwhile. git never
//! prompts in a terminal (see `runner.rs`); credentials come from git's
//! credential helper, which on Windows is Git Credential Manager's own window.

use ts_rs::TS;
use std::path::Path;

use serde::Serialize;

use crate::conflicts::unless_conflicted;
use crate::git::repository::{current_branch, has_commits, require_current_branch, Repo};
use crate::git::runner::run_git;
use crate::github::{create_repository, GitHub};
use crate::util::blocking;

/// A configured remote, e.g. `origin` and its fetch URL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct Remote {
    pub name: String,
    pub url: String,
}

/// Every remote with its URL, in the order git lists them.
pub(crate) fn remotes_in(dir: &Path) -> Vec<Remote> {
    // Prints "remote.<name>.url <url>" per remote; exits 1 when there are
    // none, which is just an empty list.
    let output = run_git(dir, ["config", "--get-regexp", r"^remote\..*\.url$"]).unwrap_or_default();
    parse_remote_urls(&output)
}

/// Parses `git config --get-regexp` lines like "remote.origin.url <url>".
/// Remote names may contain dots, so the name is everything between the
/// "remote." prefix and the ".url" suffix of the key.
fn parse_remote_urls(output: &str) -> Vec<Remote> {
    output
        .lines()
        .filter_map(|line| {
            let (key, url) = line.split_once(' ')?;
            let name = key.strip_prefix("remote.")?.strip_suffix(".url")?;
            Some(Remote { name: name.to_string(), url: url.trim().to_string() })
        })
        .collect()
}

/// Adds a remote (normally `origin`) pointing at an existing repository URL.
#[tauri::command]
pub async fn add_remote(repo: Repo<'_>, name: String, url: String) -> Result<(), String> {
    add_remote_in(&repo.require()?, name.trim(), url.trim())
}

/// `add_remote` in the repository at `dir`, refusing names and URLs git
/// would read as options.
fn add_remote_in(dir: &Path, name: &str, url: &str) -> Result<(), String> {
    // Neither may look like an option, or git would read it as one.
    if name.is_empty() || name.starts_with('-') || name.contains(char::is_whitespace) {
        return Err("Enter a remote name without spaces, such as origin".into());
    }
    if url.is_empty() || url.starts_with('-') {
        return Err("Enter the URL of the remote repository".into());
    }
    run_git(dir, ["remote", "add", name, url]).map(drop)
}

/// Creates a new repository on the signed-in GitHub account, adds it as
/// `origin` and pushes the current branch to it (an empty repository is
/// only created, since there is nothing to push yet).
#[tauri::command]
pub async fn publish_repository(
    repo: Repo<'_>,
    github: GitHub<'_>,
    name: String,
    description: String,
    private: bool,
) -> Result<(), String> {
    let dir = repo.require()?;
    let github = github.inner().clone();
    blocking(move || {
        publish_in(&dir, name.trim(), |name| {
            create_repository(&github.token()?, name, description.trim(), private)
        })
    })
    .await
}

/// Publishes with `create`, which makes the remote repository called
/// `name` and returns its URL.
fn publish_in(dir: &Path, name: &str, create: impl FnOnce(&str) -> Result<String, String>) -> Result<(), String> {
    if name.is_empty() || name.starts_with('-') {
        return Err("Enter a name for the GitHub repository".into());
    }
    if remotes_in(dir).iter().any(|remote| remote.name == "origin") {
        return Err("This repository already has an origin remote".into());
    }
    let url = create(name)?;
    add_remote_in(dir, "origin", &url)?;
    if has_commits(dir) && current_branch(dir).is_some() {
        push_in(dir, false)?;
    }
    Ok(())
}

/// Downloads new commits from every remote (removing remote branches that
/// were deleted there), so the ahead/behind counts are current. A
/// `background` fetch (the automatic one every few minutes) never shows a
/// sign-in window: without a saved sign-in it just fails.
#[tauri::command]
pub async fn fetch(repo: Repo<'_>, background: Option<bool>) -> Result<(), String> {
    let dir = repo.require()?;
    blocking(move || fetch_in(&dir, background == Some(true))).await
}

/// `fetch` in the repository at `dir`.
fn fetch_in(dir: &Path, background: bool) -> Result<(), String> {
    let mut args = Vec::new();
    if background {
        // Git Credential Manager's setting for "never show a window".
        args.extend(["-c", "credential.interactive=never"]);
    }
    args.extend(["fetch", "--all", "--prune"]);
    run_git(dir, args).map(drop)
}

/// Pulls the current branch's upstream into it. Without a `pull.rebase`
/// setting this merges, as GitHub Desktop does; git's own settings win
/// otherwise. Stopping on conflicts succeeds, leaving them to the conflict
/// editor.
#[tauri::command]
pub async fn pull(repo: Repo<'_>) -> Result<(), String> {
    let dir = repo.require()?;
    blocking(move || pull_in(&dir)).await
}

/// `pull` in the repository at `dir`.
fn pull_in(dir: &Path) -> Result<(), String> {
    let branch = require_current_branch(dir, "pulling")?;
    let config = SyncConfig::of(dir, &branch);
    if config.upstream().is_none() {
        return Err("This branch isn't on the remote yet. Push it first.".into());
    }
    let mut args = vec!["pull", "--no-edit"];
    // Recent git refuses to pull diverged branches until told how; merge
    // unless the user already chose.
    if !config.pull_rebase_set {
        args.push("--no-rebase");
    }
    unless_conflicted(dir, run_git(dir, args).map(drop))
}

/// Pushes the current branch. A branch with an upstream goes to it; a new
/// branch is published to `origin` (or the only remote) under its own name
/// and starts tracking it. Annotated tags on the pushed commits go along.
/// `force` replaces the remote branch after an amend or undo of a pushed
/// commit, but only if it is still where it was last fetched.
#[tauri::command]
pub async fn push(repo: Repo<'_>, force: Option<bool>) -> Result<(), String> {
    let dir = repo.require()?;
    blocking(move || push_in(&dir, force == Some(true))).await
}

/// `push` in the repository at `dir`.
fn push_in(dir: &Path, force: bool) -> Result<(), String> {
    let branch = require_current_branch(dir, "pushing")?;
    let local = format!("refs/heads/{branch}");
    if let Some((remote, merge)) = SyncConfig::of(dir, &branch).upstream() {
        // Explicit "<local>:<upstream>" pushes to the tracked branch even
        // when its name differs, whatever `push.default` says.
        let refspec = format!("{local}:{merge}");
        let mut args = vec!["push", "--follow-tags", remote.as_str(), refspec.as_str()];
        // --force-with-lease refuses if someone else pushed since our last
        // fetch, so a force push can only drop the commit we rewrote.
        if force {
            args.push("--force-with-lease");
        }
        return run_git(dir, args).map(drop);
    }
    let remote = default_remote(dir)
        .ok_or("This repository has no remote yet. Publish it or add a remote first.")?;
    // -u records the new remote branch as the upstream for later pulls and pushes.
    let refspec = format!("{local}:{local}");
    run_git(dir, ["push", "--follow-tags", "-u", remote.as_str(), refspec.as_str()]).map(drop)
}

/// The settings pull and push need for a branch, read with one `git config`.
#[derive(Debug, Default, PartialEq, Eq)]
struct SyncConfig {
    /// `branch.<name>.remote` and `branch.<name>.merge`.
    remote: Option<String>,
    merge: Option<String>,
    /// Whether `pull.rebase` is set at all.
    pull_rebase_set: bool,
}

impl SyncConfig {
    /// Reads `branch`'s settings from the repository at `dir`.
    fn of(dir: &Path, branch: &str) -> Self {
        // -z: "<key>\n<value>" entries ended by NUL. Exits 1 when nothing matches.
        let output = run_git(dir, ["config", "-z", "--get-regexp", r"^(branch\..*\.(remote|merge)|pull\.rebase)$"])
            .unwrap_or_default();
        Self::parse(&output, branch)
    }

    /// Picks `branch`'s settings out of `git config -z --get-regexp` output.
    fn parse(output: &str, branch: &str) -> Self {
        let (remote_key, merge_key) = (format!("branch.{branch}.remote"), format!("branch.{branch}.merge"));
        let mut config = Self::default();
        for entry in output.split('\0') {
            let (key, value) = entry.split_once('\n').unwrap_or((entry, ""));
            let value = Some(value.trim().to_string()).filter(|value| !value.is_empty());
            // The last value wins, as with `git config --get`.
            if key == remote_key {
                config.remote = value;
            } else if key == merge_key {
                config.merge = value;
            } else if key == "pull.rebase" {
                config.pull_rebase_set = true;
            }
        }
        config
    }

    /// The branch's upstream as (remote, "refs/heads/<branch>").
    fn upstream(&self) -> Option<(String, String)> {
        let remote = self.remote.clone()?;
        // "." means the upstream is a local branch, which isn't a push target.
        (remote != ".").then_some((remote, self.merge.clone()?))
    }
}

/// `origin` if it exists, else the only remote, else none.
pub(crate) fn default_remote(dir: &Path) -> Option<String> {
    let remotes = remotes_in(dir);
    if remotes.iter().any(|remote| remote.name == "origin") {
        return Some("origin".into());
    }
    match remotes.as_slice() {
        [only] => Some(only.name.clone()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::test_support::{commit_file, git, new_repo};
    use crate::util::unique_temp_dir;

    #[test]
    fn reads_the_branch_settings_from_one_listing() {
        let output = "branch.main.remote\norigin\0branch.main.merge\nrefs/heads/main\0\
                      branch.v1.2.remote\nupstream\0branch.local.remote\n.\0pull.rebase\nfalse\0";
        let main = SyncConfig::parse(output, "main");
        assert_eq!(main.upstream(), Some(("origin".into(), "refs/heads/main".into())));
        assert!(main.pull_rebase_set);
        assert_eq!(SyncConfig::parse(output, "v1.2").remote.as_deref(), Some("upstream"));
        assert_eq!(SyncConfig::parse(output, "v1.2").upstream(), None);
        assert_eq!(SyncConfig::parse(output, "local").upstream(), None);
        assert_eq!(SyncConfig::parse("", "main"), SyncConfig::default());
    }

    #[test]
    fn parses_remote_names_with_dots() {
        let remotes = parse_remote_urls(
            "remote.origin.url https://github.com/a/b.git\nremote.my.fork.url git@github.com:c/d.git\n",
        );
        assert_eq!(
            remotes,
            vec![
                Remote { name: "origin".into(), url: "https://github.com/a/b.git".into() },
                Remote { name: "my.fork".into(), url: "git@github.com:c/d.git".into() },
            ]
        );
    }

    /// Two clones of one bare repository: publishing a branch, pushing,
    /// fetching and pulling between them.
    #[test]
    fn publishes_pushes_and_pulls_through_a_remote() {
        let server = unique_temp_dir("remote-server").unwrap();
        git(&server, &["init", "-q", "--bare", "-b", "main"]);
        let server_url = server.to_string_lossy().into_owned();

        let alice = new_repo("remote-alice");
        assert!(remotes_in(&alice).is_empty());
        commit_file(&alice, "a.txt", "one\n");
        let error = push_in(&alice, false).unwrap_err();
        assert!(error.contains("no remote"), "{error}");
        assert!(add_remote_in(&alice, "-x", &server_url).is_err());
        add_remote_in(&alice, "origin", &server_url).unwrap();
        assert_eq!(remotes_in(&alice)[0].name, "origin");
        assert!(pull_in(&alice).unwrap_err().contains("Push it first"));

        // First push publishes main and sets it as the upstream.
        push_in(&alice, false).unwrap();
        assert_eq!(SyncConfig::of(&alice, "main").upstream(), Some(("origin".into(), "refs/heads/main".into())));

        let bob = unique_temp_dir("remote-bob").unwrap();
        git(&bob, &["clone", "-q", &server_url, "."]);
        git(&bob, &["config", "user.name", "Bob"]);
        git(&bob, &["config", "user.email", "bob@example.com"]);
        commit_file(&bob, "b.txt", "two\n");
        push_in(&bob, false).unwrap();

        // Alice diverges, then pulls Bob's commit in with a merge.
        commit_file(&alice, "c.txt", "three\n");
        fetch_in(&alice, true).unwrap();
        assert_eq!(git(&alice, &["rev-list", "--count", "main..origin/main"]).trim(), "1");
        pull_in(&alice).unwrap();
        assert!(alice.join("b.txt").exists());
        let parents = git(&alice, &["rev-list", "--parents", "-n", "1", "HEAD"]);
        assert_eq!(parents.split_whitespace().count(), 3, "pull should merge");
        push_in(&alice, false).unwrap();

        // Rewording the pushed merge needs a force push.
        git(&alice, &["commit", "-q", "--amend", "-m", "Reworded"]);
        assert!(push_in(&alice, false).is_err());
        push_in(&alice, true).unwrap();

        // Detached HEAD can't push.
        git(&alice, &["checkout", "-q", "--detach"]);
        assert!(push_in(&alice, false).unwrap_err().contains("detached"));

        // Publishing adds what the host created as origin and pushes to it.
        let carol = new_repo("remote-carol");
        commit_file(&carol, "c.txt", "c\n");
        let hosted = unique_temp_dir("remote-hosted").unwrap();
        git(&hosted, &["init", "-q", "--bare", "-b", "main"]);
        let hosted_url = hosted.to_string_lossy().into_owned();
        assert!(publish_in(&carol, "", |_| unreachable!()).is_err());
        publish_in(&carol, "carol", |name| {
            assert_eq!(name, "carol");
            Ok(hosted_url.clone())
        })
        .unwrap();
        assert_eq!(remotes_in(&carol)[0], Remote { name: "origin".into(), url: hosted_url.clone() });
        assert_eq!(git(&hosted, &["log", "--format=%s", "main"]), "c.txt\n");
        let error = publish_in(&carol, "again", |_| unreachable!()).unwrap_err();
        assert!(error.contains("already has an origin"), "{error}");

        for dir in [server, alice, bob, carol, hosted] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}
