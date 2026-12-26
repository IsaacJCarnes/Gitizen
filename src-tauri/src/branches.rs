//! Managing local branches: switching to one with uncommitted changes
//! (leaving them stashed or bringing them along), and from their
//! right-click menu renaming and deleting them, and bringing another branch
//! into the current one by merging (and undoing that while it is only
//! local), rebasing onto it, or squashing it into a single commit.

use ts_rs::TS;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Deserialize;

use crate::conflicts::{require_no_operation, unless_conflicted};
use crate::git::repository::{
    assert_branch_name, assert_hash, assert_new_branch_name, current_branch, git_path, require_clean,
    require_current_branch, Repo,
};
use crate::git::runner::run_git;
use crate::git::types::GitBranch;
use crate::stash::{bring_in, has_changes, stash_in, StashOutcome};

/// How many commits `branch` has that HEAD doesn't (ahead), and HEAD has
/// that `branch` doesn't (behind). Both 0 when HEAD has no commits yet.
pub(crate) fn ahead_behind(dir: &Path, branch: &str) -> (u32, u32) {
    // "<left>\t<right>": left counts HEAD's own commits, right the branch's.
    let range = format!("HEAD...refs/heads/{branch}");
    let counts = run_git(dir, ["rev-list", "--left-right", "--count", range.as_str()]).unwrap_or_default();
    let mut numbers = counts.split_whitespace().map(|n| n.parse().unwrap_or(0));
    let behind = numbers.next().unwrap_or(0);
    let ahead = numbers.next().unwrap_or(0);
    (ahead, behind)
}

/// Whether this git can't do `%(ahead-behind:...)` (before 2.41), learnt
/// the first time it refuses, so later refreshes go straight to the old way.
static NO_AHEAD_BEHIND_FIELD: AtomicBool = AtomicBool::new(false);

/// Local branches, each with how far it is ahead of and behind HEAD. git
/// 2.41+ counts them all in one `for-each-ref`; older git needs a
/// `rev-list` per branch, which then run side by side.
pub(crate) fn branches_in(dir: &Path) -> Result<Vec<GitBranch>, String> {
    if !NO_AHEAD_BEHIND_FIELD.load(Ordering::Relaxed) {
        // "<*| >\0<name>\0<ahead> <behind>"; `ahead-behind:HEAD` counts the
        // branch's own commits first. It fails before the first commit.
        let format = "--format=%(HEAD)%00%(refname:short)%00%(ahead-behind:HEAD)";
        match run_git(dir, ["for-each-ref", format, "refs/heads"]) {
            Ok(output) => return Ok(parse_branches(&output)),
            Err(error) if error.contains("unknown field name") => {
                NO_AHEAD_BEHIND_FIELD.store(true, Ordering::Relaxed);
            }
            Err(_) => {}
        }
    }
    let output = run_git(dir, ["for-each-ref", "--format=%(HEAD)%(refname:short)", "refs/heads"])?;
    let names: Vec<&str> = output.lines().filter(|line| !line.is_empty()).collect();
    Ok(std::thread::scope(|scope| {
        let counting: Vec<_> = names
            .iter()
            .map(|line| {
                // %(HEAD) is "*" for the checked-out branch and " " otherwise.
                let (marker, name) = line.split_at(1);
                (marker == "*", name, scope.spawn(move || ahead_behind(dir, name)))
            })
            .collect();
        counting
            .into_iter()
            .map(|(current, name, counts)| {
                let (ahead, behind) = counts.join().unwrap_or_default();
                GitBranch { name: name.to_string(), current, ahead, behind }
            })
            .collect()
    }))
}

/// Parses the `for-each-ref` output `branches_in` asks git 2.41+ for.
fn parse_branches(output: &str) -> Vec<GitBranch> {
    output
        .lines()
        .filter_map(|line| {
            let mut fields = line.split('\0');
            let (marker, name, counts) = (fields.next()?, fields.next()?, fields.next().unwrap_or_default());
            let mut numbers = counts.split_whitespace().map(|n| n.parse().unwrap_or(0));
            let (ahead, behind) = (numbers.next().unwrap_or(0), numbers.next().unwrap_or(0));
            Some(GitBranch { name: name.to_string(), current: marker == "*", ahead, behind })
        })
        .collect()
}

/// Fails unless `name` is an existing local branch.
fn require_branch<'a>(dir: &Path, name: &'a str) -> Result<&'a str, String> {
    let name = assert_branch_name(name)?;
    let full = format!("refs/heads/{name}");
    run_git(dir, ["show-ref", "--verify", "--quiet", full.as_str()])
        .map(|_| name)
        .map_err(|_| format!("There is no branch named {name}"))
}

/// What happens to uncommitted changes when switching branches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum ChangesOnSwitch {
    /// Stash them on the branch being left, to pop later.
    Leave,
    /// Carry them over to the other branch, as `git checkout` does.
    Bring,
}

/// The full name of remote branch `remote_branch` ("origin/x"), failing
/// unless it exists.
fn require_remote_branch(dir: &Path, remote_branch: &str) -> Result<String, String> {
    let full = format!("refs/remotes/{remote_branch}");
    run_git(dir, ["show-ref", "--verify", "--quiet", full.as_str()])
        .map(|_| full)
        .map_err(|_| format!("There is no remote branch named {remote_branch}"))
}

/// Switches to local branch `name`, first doing `changes` with any
/// uncommitted changes. Leaving them stashes them on the current branch;
/// if that branch already has a stash and the two conflict, it stops there
/// ("conflicts", without switching) for the conflict editor, like stashing
/// does. Bringing them goes through a stash if `name` changes the same files,
/// which may stop on conflicts there (see `bring_in`). With `remote_branch` ("origin/x"), a `name` that doesn't exist yet
/// is first made there, tracking it.
#[tauri::command]
pub async fn switch_branch(
    repo: Repo<'_>,
    name: String,
    changes: ChangesOnSwitch,
    remote_branch: Option<String>,
) -> Result<StashOutcome, String> {
    switch_in(&repo.require()?, &name, changes, remote_branch.as_deref())
}

/// `switch_branch` in the repository at `dir`.
fn switch_in(
    dir: &Path,
    name: &str,
    changes: ChangesOnSwitch,
    remote_branch: Option<&str>,
) -> Result<StashOutcome, String> {
    // Set when `name` has to be made first, to the remote branch it tracks.
    let tracks = match (require_branch(dir, name), remote_branch) {
        (Err(_), Some(remote_branch)) => {
            assert_new_branch_name(dir, name)?;
            Some(require_remote_branch(dir, remote_branch)?)
        }
        (found, _) => found.map(|_| None)?,
    };
    let dirty = has_changes(dir, &[])?;
    if dirty && changes == ChangesOnSwitch::Leave {
        let current = require_current_branch(dir, "leaving changes on it")?;
        if stash_in(dir, &format!("Left on {current} when switching to {name}"), &[])? == StashOutcome::Conflicts {
            return Ok(StashOutcome::Conflicts);
        }
    }
    if let Some(remote) = &tracks {
        run_git(dir, ["branch", "--track", name, remote.as_str()])?;
    }
    let switched = match run_git(dir, ["checkout", name]) {
        Ok(_) => Ok(StashOutcome::Done),
        // `name` changes some of the same files, so git won't carry the
        // changes over by itself: move them through a stash instead, which
        // may stop on conflicts for the conflict editor.
        Err(error) if dirty && error.contains("would be overwritten") => bring_in(dir, name),
        Err(error) => Err(error),
    };
    // A switch that failed doesn't leave the branch made for it behind (it
    // has nothing the remote branch doesn't).
    if switched.is_err() && tracks.is_some() && current_branch(dir).as_deref() != Some(name) {
        let _ = run_git(dir, ["branch", "-D", name]);
    }
    switched
}

/// Renames branch `name` to `new_name`. Its upstream setting moves along.
#[tauri::command]
pub async fn rename_branch(repo: Repo<'_>, name: String, new_name: String) -> Result<(), String> {
    rename_in(&repo.require()?, &name, new_name.trim())
}

/// `rename_branch` in the repository at `dir`.
fn rename_in(dir: &Path, name: &str, new_name: &str) -> Result<(), String> {
    let name = require_branch(dir, name)?;
    let new_name = assert_new_branch_name(dir, new_name)?;
    run_git(dir, ["branch", "-m", name, new_name]).map(drop)
}

/// Deletes local branch `name` (never the checked-out one). Without
/// `force`, git refuses if the branch has commits merged nowhere else.
#[tauri::command]
pub async fn delete_branch(repo: Repo<'_>, name: String, force: bool) -> Result<(), String> {
    delete_in(&repo.require()?, &name, force)
}

/// `delete_branch` in the repository at `dir`.
fn delete_in(dir: &Path, name: &str, force: bool) -> Result<(), String> {
    let name = require_branch(dir, name)?;
    if current_branch(dir).as_deref() == Some(name) {
        return Err(format!("{name} is checked out. Switch to another branch to delete it."));
    }
    run_git(dir, ["branch", if force { "-D" } else { "-d" }, name]).map(drop)
}

/// Merges `name` into the current branch, always with a merge commit, or
/// with `fast_forward` by only moving the current branch up to `name`
/// (refused when the current branch has commits `name` doesn't).
/// Stopping on conflicts succeeds, leaving them to the conflict editor.
#[tauri::command]
pub async fn merge_branch(repo: Repo<'_>, name: String, fast_forward: Option<bool>) -> Result<(), String> {
    merge_in(&repo.require()?, &name, fast_forward.unwrap_or(false))
}

/// `merge_branch` in the repository at `dir`.
fn merge_in(dir: &Path, name: &str, fast_forward: bool) -> Result<(), String> {
    let name = require_branch(dir, name)?;
    let current = require_current_branch(dir, "merging")?;
    if !fast_forward {
        return unless_conflicted(dir, run_git(dir, ["merge", "--no-ff", "--no-edit", name]).map(drop));
    }
    let (_, behind) = ahead_behind(dir, name);
    if behind > 0 {
        return Err(format!(
            "{current} has commits that {name} doesn't, so it can't be fast-forwarded. Merge with a merge commit instead."
        ));
    }
    run_git(dir, ["merge", "--ff-only", name]).map(drop)
}

/// Undoes merge commit `hash`, the last commit of the current branch, by
/// moving the branch back to where it was before the merge. Only for a merge
/// no remote branch has yet. Uncommitted changes to files the merge didn't
/// touch are kept; it is refused if they touch the same files.
#[tauri::command]
pub async fn undo_merge(repo: Repo<'_>, hash: String) -> Result<(), String> {
    undo_merge_in(&repo.require()?, &hash)
}

/// `undo_merge` in the repository at `dir`.
fn undo_merge_in(dir: &Path, hash: &str) -> Result<(), String> {
    let hash = assert_hash(hash)?;
    let branch = require_current_branch(dir, "undoing a merge")?;
    require_no_operation(dir, "undoing a merge")?;
    // "<head> <parent> <parent>...": a merge has at least two parents.
    let line = run_git(dir, ["rev-list", "--parents", "-n", "1", "HEAD"])?;
    let mut commits = line.split_whitespace();
    if commits.next() != Some(hash) {
        return Err(format!("Only the last commit of {branch} can be undone."));
    }
    let (Some(before), Some(_)) = (commits.next(), commits.next()) else {
        return Err("That commit isn't a merge.".into());
    };
    let remotes = run_git(dir, ["for-each-ref", "--contains", hash, "--format=%(refname:short)", "refs/remotes"])?;
    if let Some(remote) = remotes.lines().next() {
        return Err(format!("This merge is already on {remote}, so it can't be undone. Revert it instead."));
    }
    // --keep never touches uncommitted changes: it refuses instead when the
    // merge changed the same files.
    run_git(dir, ["reset", "-q", "--keep", before]).map(drop).map_err(|error| {
        if has_changes(dir, &[]).unwrap_or(false) {
            format!("Commit or stash your changes before undoing the merge: it changed some of the same files. {error}")
        } else {
            error
        }
    })
}

/// Replays the current branch's own commits on top of `name`. Needs a
/// clean working tree. Stopping on conflicts succeeds, as for a merge.
#[tauri::command]
pub async fn rebase_onto_branch(repo: Repo<'_>, name: String) -> Result<(), String> {
    rebase_in(&repo.require()?, &name)
}

/// `rebase_onto_branch` in the repository at `dir`.
fn rebase_in(dir: &Path, name: &str) -> Result<(), String> {
    let name = require_branch(dir, name)?;
    let current = require_current_branch(dir, "rebasing")?;
    require_clean(dir, &format!("rebasing {current}"))?;
    unless_conflicted(dir, run_git(dir, ["rebase", name]).map(drop))
}

/// Brings every change of `name` into the current branch as one new
/// commit with `message`, leaving `name` itself as it is. On conflicts the
/// message is kept for the commit that finishes it, once they are resolved.
#[tauri::command]
pub async fn squash_merge_branch(repo: Repo<'_>, name: String, message: String) -> Result<(), String> {
    squash_in(&repo.require()?, &name, message.trim())
}

/// `squash_merge_branch` in the repository at `dir`.
fn squash_in(dir: &Path, name: &str, message: &str) -> Result<(), String> {
    let name = require_branch(dir, name)?;
    require_current_branch(dir, "squash merging")?;
    if message.is_empty() {
        return Err("Enter a commit message for the squashed changes.".into());
    }
    let (ahead, _) = ahead_behind(dir, name);
    if ahead == 0 {
        return Err(format!("{name} has no commits to squash into the current branch."));
    }
    match run_git(dir, ["merge", "--squash", name]) {
        Ok(_) => run_git(dir, ["commit", "-m", message]).map(drop),
        Err(error) => {
            let stopped = unless_conflicted(dir, Err(error));
            // Stopped on conflicts: commit later with this message (git
            // reads MERGE_MSG first), via the commit form. Any other failure
            // left no merge behind, so no message is written for one.
            if stopped.is_ok() {
                if let Ok(path) = git_path(dir, "MERGE_MSG") {
                    let _ = std::fs::write(path, format!("{message}\n"));
                }
            }
            stopped
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::util::test_support::{commit_file, git, new_repo};

    /// main: base.txt; side (from it): s1.txt, s2.txt; main then: m.txt.
    fn diverged() -> std::path::PathBuf {
        let dir = new_repo("branches");
        commit_file(&dir, "base.txt", "base\n");
        git(&dir, &["checkout", "-q", "-b", "side"]);
        commit_file(&dir, "s1.txt", "1\n");
        commit_file(&dir, "s2.txt", "2\n");
        git(&dir, &["checkout", "-q", "main"]);
        commit_file(&dir, "m.txt", "m\n");
        dir
    }

    fn count(dir: &Path, spec: &str) -> String {
        git(dir, &["rev-list", "--count", spec]).trim().to_string()
    }

    #[test]
    fn switches_leaving_or_bringing_changes() {
        let dir = diverged();
        let porcelain = || git(&dir, &["status", "--porcelain"]);
        let stashes = || git(&dir, &["stash", "list"]);

        // Bring: the edit (and a new file) come along to side.
        std::fs::write(dir.join("base.txt"), "edited\n").unwrap();
        std::fs::write(dir.join("new.txt"), "new\n").unwrap();
        assert_eq!(switch_in(&dir, "side", ChangesOnSwitch::Bring, None).unwrap(), StashOutcome::Done);
        assert_eq!(current_branch(&dir).as_deref(), Some("side"));
        assert_eq!(porcelain(), " M base.txt\n?? new.txt\n");

        // Leave: they are stashed on side, and main is clean.
        assert_eq!(switch_in(&dir, "main", ChangesOnSwitch::Leave, None).unwrap(), StashOutcome::Done);
        assert_eq!(current_branch(&dir).as_deref(), Some("main"));
        assert_eq!(porcelain(), "");
        assert!(stashes().contains("On side: Left on side when switching to main"), "{}", stashes());

        assert!(switch_in(&dir, "missing", ChangesOnSwitch::Bring, None).is_err());

        // A clean tree just switches, whatever the choice.
        switch_in(&dir, "side", ChangesOnSwitch::Leave, None).unwrap();
        assert_eq!(current_branch(&dir).as_deref(), Some("side"));
        assert_eq!(stashes().lines().count(), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn switches_to_a_remote_branch_by_making_a_local_one() {
        // A clone of `diverged` with feature/x only on its remote, "origin".
        let origin = diverged();
        git(&origin, &["branch", "feature/x", "side"]);
        let dir = new_repo("remote-switch");
        git(&dir, &["remote", "add", "origin", &origin.to_string_lossy()]);
        git(&dir, &["fetch", "-q", "origin"]);
        git(&dir, &["checkout", "-q", "-B", "main", "origin/main"]);
        let exists = |name: &str| require_branch(&dir, name).is_ok();

        // Without the remote branch named, or with one that doesn't exist, it fails.
        assert!(switch_in(&dir, "feature/x", ChangesOnSwitch::Bring, None).is_err());
        assert!(switch_in(&dir, "nope", ChangesOnSwitch::Bring, Some("origin/nope")).unwrap_err().contains("origin/nope"));
        assert!(switch_in(&dir, "-f", ChangesOnSwitch::Bring, Some("origin/feature/x")).is_err());

        // With the index locked, the switch fails and leaves no branch behind.
        let lock = dir.join(".git").join("index.lock");
        std::fs::write(&lock, "").unwrap();
        assert!(switch_in(&dir, "feature/x", ChangesOnSwitch::Bring, Some("origin/feature/x")).is_err());
        std::fs::remove_file(&lock).unwrap();
        assert!(!exists("feature/x"));
        assert_eq!(current_branch(&dir).as_deref(), Some("main"));

        // Leaving changes on main: they are stashed there, and the new
        // branch tracks the remote one.
        std::fs::write(dir.join("base.txt"), "edited\n").unwrap();
        let switched = switch_in(&dir, "feature/x", ChangesOnSwitch::Leave, Some("origin/feature/x"));
        assert_eq!(switched.unwrap(), StashOutcome::Done);
        assert_eq!(current_branch(&dir).as_deref(), Some("feature/x"));
        assert_eq!(git(&dir, &["rev-parse", "--abbrev-ref", "@{upstream}"]).trim(), "origin/feature/x");
        assert!(dir.join("s2.txt").exists());
        assert!(git(&dir, &["stash", "list"]).contains("On main: Left on main"));

        // Once it exists, the local branch is used as it is.
        commit_file(&dir, "mine.txt", "mine\n");
        switch_in(&dir, "main", ChangesOnSwitch::Bring, None).unwrap();
        switch_in(&dir, "feature/x", ChangesOnSwitch::Bring, Some("origin/feature/x")).unwrap();
        assert!(dir.join("mine.txt").exists());

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&origin);
    }

    #[test]
    fn brings_changes_to_files_the_other_branch_changes_too() {
        use crate::conflicts::{abort_in, conflicts_in, continue_in, Operation};

        // f.txt has five lines; side changes the first, main the last.
        let dir = new_repo("bring");
        commit_file(&dir, "f.txt", "1\n2\n3\n4\n5\n");
        git(&dir, &["checkout", "-q", "-b", "side"]);
        commit_file(&dir, "f.txt", "one\n2\n3\n4\n5\n");
        git(&dir, &["checkout", "-q", "main"]);
        commit_file(&dir, "f.txt", "1\n2\n3\n4\nfive\n");

        // An edit to the middle line comes along, merged with side's change.
        std::fs::write(dir.join("f.txt"), "1\n2\nthree\n4\nfive\n").unwrap();
        assert_eq!(switch_in(&dir, "side", ChangesOnSwitch::Bring, None).unwrap(), StashOutcome::Done);
        assert_eq!(current_branch(&dir).as_deref(), Some("side"));
        assert_eq!(std::fs::read_to_string(dir.join("f.txt")).unwrap(), "one\n2\nthree\n4\n5\n");
        assert_eq!(git(&dir, &["stash", "list"]), "");

        // An edit to the line main changed conflicts on the way back.
        std::fs::write(dir.join("f.txt"), "one\n2\nthree\n4\nFIVE\n").unwrap();
        assert_eq!(switch_in(&dir, "main", ChangesOnSwitch::Bring, None).unwrap(), StashOutcome::Conflicts);
        assert_eq!(current_branch(&dir).as_deref(), Some("main"));
        assert_eq!(conflicts_in(&dir).unwrap().operation, Some(Operation::StashPop));

        // Aborting keeps the changes as side's stash; resolving keeps them here.
        abort_in(&dir).unwrap();
        assert_eq!(git(&dir, &["status", "--porcelain"]), "");
        assert!(git(&dir, &["stash", "list"]).contains("On side: Bringing changes to main"));
        git(&dir, &["checkout", "-q", "side"]);
        git(&dir, &["stash", "pop", "-q"]);
        assert_eq!(switch_in(&dir, "main", ChangesOnSwitch::Bring, None).unwrap(), StashOutcome::Conflicts);
        std::fs::write(dir.join("f.txt"), "one\n2\nthree\n4\nFIVE\n").unwrap();
        git(&dir, &["add", "f.txt"]);
        continue_in(&dir).unwrap();
        assert_eq!(conflicts_in(&dir).unwrap().operation, None);
        assert_eq!(git(&dir, &["status", "--porcelain"]), " M f.txt\n");
        assert_eq!(git(&dir, &["stash", "list"]), "");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn renames_and_deletes_branches() {
        let dir = diverged();
        assert_eq!(ahead_behind(&dir, "side"), (2, 1));
        assert_eq!(ahead_behind(&dir, "main"), (0, 0));
        // One for-each-ref (git 2.41+) counts the same as a rev-list per branch.
        let counts = |branches: Vec<GitBranch>| -> Vec<(String, bool, u32, u32)> {
            branches.into_iter().map(|b| (b.name, b.current, b.ahead, b.behind)).collect()
        };
        let expected = vec![("main".to_string(), true, 0, 0), ("side".to_string(), false, 2, 1)];
        assert_eq!(counts(branches_in(&dir).unwrap()), expected);
        let output = git(&dir, &["for-each-ref", "--format=%(HEAD)%00%(refname:short)%00%(ahead-behind:HEAD)", "refs/heads"]);
        assert_eq!(counts(parse_branches(&output)), expected);
        NO_AHEAD_BEHIND_FIELD.store(true, Ordering::Relaxed);
        let old_way = branches_in(&dir).unwrap();
        NO_AHEAD_BEHIND_FIELD.store(false, Ordering::Relaxed);
        assert_eq!(counts(old_way), expected);

        rename_in(&dir, "side", "feature/side").unwrap();
        assert!(require_branch(&dir, "feature/side").is_ok() && require_branch(&dir, "side").is_err());
        assert!(rename_in(&dir, "feature/side", "bad..name").is_err());
        assert!(rename_in(&dir, "missing", "x").is_err());
        assert!(rename_in(&dir, "feature/side", "-f").is_err());

        // Unmerged commits need force; the checked-out branch can't go.
        assert!(delete_in(&dir, "feature/side", false).is_err());
        assert!(delete_in(&dir, "main", true).unwrap_err().contains("checked out"));
        delete_in(&dir, "feature/side", true).unwrap();
        assert!(require_branch(&dir, "feature/side").is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn merges_rebases_and_squashes() {
        // Merge: a merge commit with both parents.
        let dir = diverged();
        assert!(merge_in(&dir, "side", true).unwrap_err().contains("can't be fast-forwarded"));
        merge_in(&dir, "side", false).unwrap();
        assert_eq!(git(&dir, &["rev-list", "--parents", "-n", "1", "HEAD"]).split_whitespace().count(), 3);
        let _ = std::fs::remove_dir_all(&dir);

        // With nothing of its own, main can fast-forward to side (no new
        // commit), while a normal merge still makes a merge commit.
        let dir = diverged();
        git(&dir, &["reset", "-q", "--hard", "HEAD~1"]);
        let before = git(&dir, &["rev-parse", "HEAD"]).trim().to_string();
        merge_in(&dir, "side", true).unwrap();
        assert_eq!(git(&dir, &["rev-parse", "HEAD"]), git(&dir, &["rev-parse", "side"]));
        assert_eq!(current_branch(&dir).as_deref(), Some("main"));
        git(&dir, &["reset", "-q", "--hard", &before]);
        merge_in(&dir, "side", false).unwrap();
        assert_eq!(git(&dir, &["rev-list", "--parents", "-n", "1", "HEAD"]).split_whitespace().count(), 3);
        let _ = std::fs::remove_dir_all(&dir);

        // Rebase: main's commit replayed on top of side, history stays linear.
        let dir = diverged();
        std::fs::write(dir.join("m.txt"), "dirty\n").unwrap();
        assert!(rebase_in(&dir, "side").unwrap_err().contains("Commit or stash"));
        git(&dir, &["checkout", "--", "m.txt"]);
        rebase_in(&dir, "side").unwrap();
        assert_eq!(count(&dir, "HEAD"), "4");
        assert_eq!(count(&dir, "side..HEAD"), "1");
        assert_eq!(git(&dir, &["rev-list", "--merges", "--count", "HEAD"]).trim(), "0");
        let _ = std::fs::remove_dir_all(&dir);

        // Squash: one ordinary commit with side's files; side is untouched.
        let dir = diverged();
        assert!(squash_in(&dir, "side", "").is_err());
        squash_in(&dir, "side", "Squash side").unwrap();
        assert_eq!(git(&dir, &["log", "-1", "--format=%s"]).trim(), "Squash side");
        assert_eq!(git(&dir, &["rev-list", "--parents", "-n", "1", "HEAD"]).split_whitespace().count(), 2);
        assert!(dir.join("s1.txt").exists() && dir.join("s2.txt").exists());
        assert_eq!(count(&dir, "side"), "3");
        assert!(squash_in(&dir, "main", "Nothing").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn undoes_a_merge_that_is_only_local() {
        let dir = diverged();
        let head = || git(&dir, &["rev-parse", "HEAD"]).trim().to_string();
        let before = head();
        assert!(undo_merge_in(&dir, &before).unwrap_err().contains("isn't a merge"));
        merge_in(&dir, "side", false).unwrap();
        let merge = head();
        assert!(undo_merge_in(&dir, &before).unwrap_err().contains("last commit"));

        // Changes to a file the merge brought in: refused, nothing moves.
        std::fs::write(dir.join("s1.txt"), "edited\n").unwrap();
        assert!(undo_merge_in(&dir, &merge).unwrap_err().contains("Commit or stash"));
        assert_eq!((head(), std::fs::read_to_string(dir.join("s1.txt")).unwrap()), (merge.clone(), "edited\n".into()));
        git(&dir, &["checkout", "-q", "--", "s1.txt"]);

        // Other changes, staged or new, are kept; side stays as it was.
        std::fs::write(dir.join("base.txt"), "edited\n").unwrap();
        std::fs::write(dir.join("new.txt"), "new\n").unwrap();
        git(&dir, &["add", "base.txt", "new.txt"]);
        undo_merge_in(&dir, &merge).unwrap();
        assert_eq!(head(), before);
        assert!(!dir.join("s1.txt").exists() && dir.join("m.txt").exists());
        assert_eq!(std::fs::read_to_string(dir.join("base.txt")).unwrap(), "edited\n");
        assert_eq!(std::fs::read_to_string(dir.join("new.txt")).unwrap(), "new\n");
        assert_eq!(count(&dir, "side"), "3");
        git(&dir, &["reset", "-q", "--hard"]);

        // Once a remote branch has the merge (even below its tip), it stays.
        merge_in(&dir, "side", false).unwrap();
        let merge = head();
        let later = git(&dir, &["commit-tree", "HEAD^{tree}", "-p", "HEAD", "-m", "Later"]);
        git(&dir, &["update-ref", "refs/remotes/origin/main", later.trim()]);
        assert!(undo_merge_in(&dir, &merge).unwrap_err().contains("origin/main"));
        assert_eq!(head(), merge);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rebases_through_several_conflicting_steps() {
        use crate::conflicts::{conflicts_in, continue_in, Operation, RebaseStep};

        // main: m1 and m2 both change f.txt, m3 adds g.txt; side changes f.txt.
        let dir = new_repo("rebase-steps");
        commit_file(&dir, "f.txt", "base\n");
        git(&dir, &["checkout", "-q", "-b", "side"]);
        commit_file(&dir, "f.txt", "side\n");
        git(&dir, &["checkout", "-q", "main"]);
        commit_file(&dir, "f.txt", "m1\n");
        commit_file(&dir, "f.txt", "m2\n");
        commit_file(&dir, "g.txt", "g\n");

        rebase_in(&dir, "side").unwrap();
        let state = conflicts_in(&dir).unwrap();
        assert_eq!(state.operation, Some(Operation::Rebase));
        assert_eq!(state.step, Some(RebaseStep { current: 1, total: 3 }));
        // HEAD sits on side (stage 2), and main's commits come in (stage 3).
        assert_eq!((state.incoming.as_deref(), state.current.as_deref()), (Some("main"), Some("side")));

        // Step 1 resolved to side's text: nothing left to commit, so the
        // commit is dropped and the rebase moves on instead of failing.
        std::fs::write(dir.join("f.txt"), "side\n").unwrap();
        git(&dir, &["add", "f.txt"]);
        continue_in(&dir).unwrap();
        assert_eq!(conflicts_in(&dir).unwrap().step, Some(RebaseStep { current: 2, total: 3 }));

        // Step 2 resolved with a real change; step 3 applies by itself.
        std::fs::write(dir.join("f.txt"), "m2 on side\n").unwrap();
        git(&dir, &["add", "f.txt"]);
        continue_in(&dir).unwrap();
        let state = conflicts_in(&dir).unwrap();
        assert_eq!((state.operation, state.step), (None, None));
        assert_eq!(git(&dir, &["log", "--format=%s", "side..main"]), "g.txt\nf.txt\n");
        assert_eq!(git(&dir, &["show", "HEAD:f.txt"]), "m2 on side\n");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn squash_conflicts_go_to_the_conflict_editor() {
        use crate::conflicts::{abort_in, conflicts_in, continue_in, Operation};

        let dir = new_repo("squash-conflict");
        commit_file(&dir, "f.txt", "base\n");
        git(&dir, &["checkout", "-q", "-b", "side"]);
        commit_file(&dir, "f.txt", "side\n");
        let tip = git(&dir, &["rev-parse", "HEAD"]).trim().to_string();
        git(&dir, &["checkout", "-q", "main"]);
        commit_file(&dir, "f.txt", "main\n");

        squash_in(&dir, "side", "Squash side").unwrap();
        let state = conflicts_in(&dir).unwrap();
        assert_eq!(state.operation, Some(Operation::Squash));
        assert_eq!(state.message.as_deref(), Some("Squash side"));
        assert_eq!(state.incoming.as_deref(), Some("side"));
        assert_eq!(state.files.len(), 1);

        // Abort puts main back; doing it again and resolving commits it.
        abort_in(&dir).unwrap();
        assert_eq!(conflicts_in(&dir).unwrap().operation, None);
        assert_eq!(git(&dir, &["status", "--porcelain"]), "");
        squash_in(&dir, "side", "Squash side").unwrap();
        std::fs::write(dir.join("f.txt"), "both\n").unwrap();
        git(&dir, &["add", "f.txt"]);
        continue_in(&dir).unwrap();
        assert_eq!(conflicts_in(&dir).unwrap().operation, None);
        assert_eq!(git(&dir, &["log", "-1", "--format=%s"]).trim(), "Squash side");
        assert_ne!(git(&dir, &["rev-parse", "HEAD^"]).trim(), tip);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
