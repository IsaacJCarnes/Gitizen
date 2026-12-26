//! Everything the window shows about the open repository, loaded in one
//! command for each refresh: status, history, branches, remotes, the
//! stopped operation (if any), every branch's stash and which commits may be
//! rewritten.
//!
//! One command instead of one per part lets the parts share what more than
//! one of them needs (the `git status` output gives the checked-out branch,
//! whether it has commits, and the conflicted files), and the independent
//! git calls run side by side on their own threads.
//!
//! Staging, discarding and editing files change only the working state (the
//! status, conflicted files and stamps), so after those the UI asks for
//! `working_state` alone: one `git status`.

use ts_rs::TS;
use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;
use std::time::UNIX_EPOCH;

use serde::Serialize;

use crate::branches::branches_in;
use crate::conflicts::{conflict_state, parse_unmerged, ConflictState};
use crate::git::parsers::{head_is_unborn, parse_log, parse_status, LOG_FORMAT};
use crate::git::repository::{git_path, Repo};
use crate::git::runner::run_git;
use crate::git::types::{GitBranch, GitCommit, GitStatus};
use crate::history::rewritable_on;
use crate::remote::{remotes_in, Remote};
use crate::stash::{stashes_in, BranchStash};

/// Everything the window shows about the open repository, loaded together for each refresh.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct RepositoryState {
    #[serde(flatten)]
    pub working: WorkingState,
    pub commits: Vec<GitCommit>,
    pub branches: Vec<GitBranch>,
    pub remotes: Vec<Remote>,
    pub stashes: Vec<BranchStash>,
    /// Hashes of the commits that may be rewritten (see `history::rewritable_in`).
    pub rewritable: Vec<String>,
}

/// The part of `RepositoryState` that working on files changes: what
/// `working_state` returns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct WorkingState {
    pub status: GitStatus,
    pub conflicts: ConflictState,
    /// For each changed file's path, a stamp that changes whenever its
    /// combined diff might (the file or the index was written), so the UI
    /// reloads a file's diff only then. Together with HEAD's commit, which
    /// the history gives.
    pub stamps: HashMap<String, String>,
}

/// When `path` was last written and its size ("" if it doesn't exist).
fn file_stamp(path: &Path) -> String {
    std::fs::metadata(path).map_or_else(
        |_| String::new(),
        |meta| {
            let written = meta.modified().ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok());
            format!("{}:{}", written.map_or(0, |time| time.as_nanos()), meta.len())
        },
    )
}

/// `stamps` for the files of `status`: the index's stamp and the file's.
fn stamps_of(dir: &Path, status: &GitStatus) -> HashMap<String, String> {
    let index = git_path(dir, "index").map(|index| file_stamp(&index)).unwrap_or_default();
    status
        .files
        .iter()
        .map(|file| (file.path.clone(), format!("{index}/{}", file_stamp(&dir.join(&file.path)))))
        .collect()
}

/// The working state from `git status --porcelain --branch -z` output.
fn working_from(dir: &Path, output: &str) -> WorkingState {
    let status = parse_status(output);
    let stamps = stamps_of(dir, &status);
    WorkingState { conflicts: conflict_state(dir, parse_unmerged(output)), status, stamps }
}

/// -z: NUL-separated entries, so paths with spaces or quotes come through as is.
fn status_output(dir: &Path) -> Result<String, String> {
    run_git(dir, ["status", "--porcelain=v1", "--branch", "-z", "--untracked-files=all"])
}

/// Just the working state, after an action that only changes files or the
/// index (one `git status`).
#[tauri::command]
pub async fn working_state(repo: Repo<'_>) -> Result<WorkingState, String> {
    working_in(&repo.require()?)
}

/// `working_state` for the repository at `dir`.
pub(crate) fn working_in(dir: &Path) -> Result<WorkingState, String> {
    Ok(working_from(dir, &status_output(dir)?))
}

/// Everything the window shows about the open repository (see
/// `RepositoryState`), for one refresh.
#[tauri::command]
pub async fn repository_state(repo: Repo<'_>) -> Result<RepositoryState, String> {
    state_in(&repo.require()?)
}

/// `repository_state` for the repository at `dir`: `git status` on this
/// thread while the history, branches, stashes and remotes load on others.
pub(crate) fn state_in(dir: &Path) -> Result<RepositoryState, String> {
    // Loaded once by whichever thread asks first; the other waits for it.
    let loaded = OnceLock::new();
    let history = || loaded.get_or_init(|| log_in(dir));
    let mut state = std::thread::scope(|scope| {
        scope.spawn(history);
        let branches = scope.spawn(|| branches_in(dir));
        let stashes = scope.spawn(|| stashes_in(dir, || history().as_deref().unwrap_or_default()));
        let remotes = scope.spawn(|| remotes_in(dir));

        // Status first on this thread; the working state and the
        // rewritable commits are worked out from it.
        let output = status_output(dir)?;
        let working = working_from(dir, &output);
        let rewritable = rewritable_on(dir, working.status.branch.as_deref(), !head_is_unborn(&output))?;

        let joined = |name: &str| format!("Loading the {name} failed");
        Ok::<_, String>(RepositoryState {
            commits: Vec::new(), // moved in below, once no thread reads them
            branches: branches.join().map_err(|_| joined("branches"))??,
            stashes: stashes.join().map_err(|_| joined("stashes"))??,
            remotes: remotes.join().map_err(|_| joined("remotes"))?,
            working,
            rewritable,
        })
    })?;
    state.commits = loaded.into_inner().ok_or("Loading the history failed")??;
    Ok(state)
}

/// Every branch, remote and tag (stashes excluded), newest first with
/// children always before parents, which is what the commit graph needs.
pub(crate) fn log_in(dir: &Path) -> Result<Vec<GitCommit>, String> {
    let format = format!("--format={LOG_FORMAT}");
    let output = run_git(
        dir,
        ["log", "--decorate=full", "--exclude=refs/stash", "--all", "--date-order", "--max-count=500", &format],
    )?;
    Ok(parse_log(&output))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::test_support::{commit_file, git, new_repo};

    #[test]
    fn loads_every_part_together() {
        let dir = new_repo("state");
        let empty = state_in(&dir).unwrap();
        assert_eq!(empty.working.status.branch.as_deref(), Some("main"));
        assert!(empty.commits.is_empty() && empty.branches.is_empty() && empty.rewritable.is_empty());

        commit_file(&dir, "a.txt", "a\n");
        git(&dir, &["branch", "side"]);
        commit_file(&dir, "b.txt", "b\n");
        std::fs::write(dir.join("b.txt"), "changed\n").unwrap();
        let state = state_in(&dir).unwrap();
        assert_eq!(state.commits.len(), 2);
        assert_eq!(state.working.status.files.len(), 1);
        assert_eq!(state.rewritable, vec![state.commits[0].hash.clone()]);
        assert_eq!(state.working.conflicts.operation, None);
        assert!(state.remotes.is_empty() && state.stashes.is_empty());
        // The stamp changes when the file is written, and when it is staged.
        let stamp = |state: &RepositoryState| state.working.stamps["b.txt"].clone();
        let before = stamp(&state);
        assert_eq!(stamp(&state_in(&dir).unwrap()), before);
        std::fs::write(dir.join("b.txt"), "changed again\n").unwrap();
        let written = stamp(&state_in(&dir).unwrap());
        assert_ne!(written, before);
        git(&dir, &["add", "b.txt"]);
        assert_ne!(stamp(&state_in(&dir).unwrap()), written);
        let side = state.branches.iter().find(|branch| branch.name == "side").unwrap();
        assert_eq!((side.current, side.ahead, side.behind), (false, 0, 1));

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// How long opening a repository takes until there is something to show:
    /// opening it, then the first full refresh, then a second one. Each round
    /// uses a new repository, since what is learnt about one is remembered. Set
    /// GITIZEN_REPO to a folder to time that one instead (it is only read). Run
    /// with `cargo test --release time_an_open -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn time_an_open() {
        let time = |dir: &Path| {
            let start = std::time::Instant::now();
            crate::git::repository::OpenRepository::default().open(dir.to_path_buf()).unwrap();
            let opened = start.elapsed();
            let stashes = state_in(dir).unwrap().stashes.len();
            let shown = start.elapsed();
            state_in(dir).unwrap();
            println!("{stashes} stashes: opened {opened:?}, shown {shown:?}, next refresh {:?}", start.elapsed() - shown);
        };
        if let Some(dir) = std::env::var_os("GITIZEN_REPO") {
            return time(Path::new(&dir));
        }
        for stashes in [0, 0, 0, 1, 1, 1, 6, 6, 6] {
            let dir = new_repo("open-time");
            commit_file(&dir, "a.txt", "a\n");
            for number in 0..stashes {
                std::fs::write(dir.join("a.txt"), format!("{number} {dir:?}\n")).unwrap();
                git(&dir, &["stash", "push", "-q", "-m", "timed"]);
            }
            time(&dir);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
