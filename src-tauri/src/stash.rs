//! A branch's stashes: stashing all changes or single files, popping one
//! back, applying one (or some of its files) while keeping it, or discarding
//! one. A branch can have several stashes, and all of
//! them are listed; new changes become a stash of their own or are added to
//! one it already has (see `StashTarget`).
//!
//! Adding to a stash merges both sets of changes in the working tree (where
//! they may conflict, to be resolved in the conflict editor) and saves them
//! again as one stash, which is then the newest.
//! Popping or applying a stash whose changes conflict with the branch stops
//! the same way. While either is stopped, a small JSON file in the git folder says
//! what was going on, so it can be finished or undone later, even after a
//! restart.

use ts_rs::TS;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{LazyLock, Mutex};

use serde::{Deserialize, Serialize};

use crate::working_tree::{diff_options, run_diff};
use crate::conflicts::{conflicted_files, require_no_operation, Operation};
use crate::git::parsers::parse_name_status;
use crate::git::repository::{
    assert_branch_name, assert_hash, current_branch, git_path, read_git_file, require_current_branch, Repo, EMPTY_TREE,
};
use crate::git::runner::{git_command, run_command, run_git};
use crate::git::types::{CommitFile, GitCommit, RefType};
use crate::util::{file_in_repo, unique_temp_dir};

/// The message (after "On <branch>: ") of stashes Gitizen makes for itself
/// while adding to a branch's stash. They never count as the branch's stash.
const INTERNAL: &str = "Gitizen (in progress, do not drop)";

/// What a stopped stash operation records, in `gitizen-stash.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct InProgress {
    kind: Kind,
    /// The branch whose stash it is.
    branch: String,
    /// The stash (its commit hash) being added to, popped or applied. When
    /// applying only some of its files, a commit made of just those.
    existing: String,
    /// Adding: the stash holding the changes being added.
    added: Option<String>,
    /// Adding: the stash holding the other changes, set aside meanwhile.
    rest: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Kind {
    /// Adding changes to the branch's stash.
    Add,
    /// Popping the branch's stash.
    Pop,
    /// Applying a stash, which stays in the list.
    Apply,
}

/// What stashing or popping did: finished, or stopped on conflicts that
/// the conflict editor now shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum StashOutcome {
    Done,
    Conflicts,
}

/// Where stashed changes go.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum StashTarget {
    /// Added to the branch's newest stash, or a new one when it has none.
    #[default]
    Newest,
    /// A stash of their own, beside any the branch has.
    New,
    /// Added to the branch's stash `hash`.
    Existing { hash: String },
}

/// One of a branch's stashes, as the history and sidebar show it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct BranchStash {
    pub hash: String,
    /// Its place in git's stash list, `stash@{index}`: 0 is the newest.
    pub index: u32,
    /// The branch it was made on.
    pub branch: String,
    /// The commit the stash was made on (its first parent).
    pub base: String,
    /// Where the history graph attaches it: `base` while that commit is
    /// still on the branch, else the branch's tip (after the commit was
    /// undone or amended away, or when a tool made it as a snapshot for the
    /// stash), so the stash stays with its branch.
    pub anchor: String,
    /// The stash's message, without git's "On <branch>: " prefix.
    pub message: String,
    /// The files it changes, untracked ones included.
    pub files: Vec<CommitFile>,
}

/// Which stash operation is stopped, if any (for `conflicts::operation_in`).
pub(crate) fn operation(dir: &Path) -> Option<Operation> {
    read_in_progress(dir).map(|state| match state.kind {
        Kind::Add => Operation::Stash,
        Kind::Pop => Operation::StashPop,
        Kind::Apply => Operation::StashApply,
    })
}

/// The note's name in the git folder.
const MARKER: &str = "gitizen-stash.json";

/// The note of a stopped stash operation, if one is stopped.
fn read_in_progress(dir: &Path) -> Option<InProgress> {
    serde_json::from_str(&read_git_file(dir, MARKER)?).ok()
}

/// Writes the note that a stash operation stopped, to finish or undo later.
fn write_in_progress(dir: &Path, state: &InProgress) -> Result<(), String> {
    let text = serde_json::to_string_pretty(state).map_err(|error| error.to_string())?;
    std::fs::write(git_path(dir, MARKER)?, text).map_err(|error| error.to_string())
}

/// Removes the note, once the stopped operation is finished or undone.
fn clear_in_progress(dir: &Path) -> Result<(), String> {
    let path = git_path(dir, MARKER)?;
    if path.exists() {
        std::fs::remove_file(path).map_err(|error| error.to_string())?;
    }
    Ok(())
}

/// Every stash entry, newest (stash@{0}) first: its hash and reflog subject,
/// e.g. "On main: my message" or "WIP on main: abc123 Last commit".
fn stash_entries(dir: &Path) -> Result<Vec<(String, String)>, String> {
    let output = run_git(dir, ["stash", "list", "--format=%H%x00%gs"])?;
    Ok(output
        .lines()
        .filter_map(|line| line.split_once('\0'))
        .map(|(hash, subject)| (hash.to_string(), subject.to_string()))
        .collect())
}

/// The branch a stash was made on and its message, from its reflog subject
/// ("On <branch>: <message>" or "WIP on <branch>: <hash> <subject>"). None
/// for stashes made on a detached HEAD and Gitizen's in-progress ones.
///
/// A stash saved with `git stash store -m <message>` (as scripts and other
/// tools do) has no "On <branch>: " prefix, so its branch isn't recorded:
/// it counts as `unprefixed_branch`'s (the checked-out branch, only looked up
/// for such a stash), with the whole subject as its message, or is left out
/// when that is None.
fn parse_subject(subject: &str, unprefixed_branch: impl Fn() -> Option<String>) -> Option<(String, String)> {
    // A message written by a tool that adds a UTF-8 byte order mark.
    let subject = subject.trim_start_matches('\u{feff}');
    let prefixed = subject.strip_prefix("On ").or_else(|| subject.strip_prefix("WIP on "));
    // Branch names can't contain ':', so the first ": " ends the name. There
    // is none in e.g. "On second thought" from `git stash store`.
    let Some((branch, message)) = prefixed.and_then(|rest| rest.split_once(": ")) else {
        return unprefixed_branch().map(|branch| (branch, subject.to_string()));
    };
    (branch != "(no branch)" && message != INTERNAL).then(|| (branch.to_string(), message.to_string()))
}

/// The hash and message of each stash made on `branch`, newest first
/// (without Gitizen's own in-progress ones).
fn stashes_on(dir: &Path, branch: &str) -> Result<Vec<(String, String)>, String> {
    Ok(stash_entries(dir)?
        .into_iter()
        .filter_map(|(hash, subject)| {
            let (on, message) = parse_subject(&subject, || Some(branch.to_string()))?;
            (on == branch).then_some((hash, message))
        })
        .collect())
}

/// The hash of `branch`'s stash `hash`, or of its newest stash when `hash`
/// is None. Refuses a stash that isn't one of `branch`'s.
fn pick_branch_stash(dir: &Path, branch: &str, hash: Option<&str>) -> Result<String, String> {
    let mut hashes = stashes_on(dir, branch)?.into_iter().map(|(hash, _)| hash);
    match hash {
        None => hashes.next().ok_or_else(|| format!("{branch} has no stash.")),
        Some(hash) => hashes
            .find(|entry| entry == hash)
            .ok_or_else(|| format!("That stash is no longer one of {branch}'s stashes.")),
    }
}

/// Removes the stash entry whose commit is `hash` (by its current position,
/// which moves as other entries come and go).
fn drop_stash_entry(dir: &Path, hash: &str) -> Result<(), String> {
    let index = stash_entries(dir)?
        .iter()
        .position(|(entry, _)| entry == hash)
        .ok_or("That stash no longer exists")?;
    run_git(dir, ["stash", "drop", "-q", &format!("stash@{{{index}}}")]).map(drop)
}

/// True if git lists any change (untracked files included) to `paths`, or
/// anywhere when `paths` is empty.
pub(crate) fn has_changes(dir: &Path, paths: &[String]) -> Result<bool, String> {
    let mut args = vec!["status".to_string(), "--porcelain".into(), "--untracked-files=all".into(), "--".into()];
    args.extend(paths.iter().cloned());
    Ok(!run_git(dir, args)?.trim().is_empty())
}

/// Stashes `paths` (every change when empty), untracked files included,
/// and returns the new stash's hash.
fn push(dir: &Path, message: &str, paths: &[String]) -> Result<String, String> {
    // "--message=<m>" can't be read as an option even if it starts with "-".
    let mut args = vec!["stash".to_string(), "push".into(), "--include-untracked".into()];
    args.push(format!("--message={message}"));
    if !paths.is_empty() {
        args.push("--".into());
        args.extend(paths.iter().cloned());
    }
    run_git(dir, args)?;
    Ok(run_git(dir, ["rev-parse", "stash@{0}"])?.trim().to_string())
}

/// `git stash apply <hash>`, trying to restore what was staged too.
fn apply(dir: &Path, hash: &str, index: bool) -> Result<(), String> {
    if index && run_git(dir, ["stash", "apply", "-q", "--index", hash]).is_ok() {
        return Ok(());
    }
    run_git(dir, ["stash", "apply", "-q", hash]).map(drop)
}

/// The checked-out branch, refusing while another operation is stopped.
fn branch_for_stash(dir: &Path) -> Result<String, String> {
    require_no_operation(dir, "using the stash")?;
    require_current_branch(dir, "using its stash")
}

/// Every stash made on a branch, newest (stash@{0}) first, so the history
/// can show them all, not only the checked-out branch's. `history` gives the
/// loaded commits (see `state::log_in`), which usually tell where a stash
/// attaches without asking git; it is only called if there are stashes.
pub(crate) fn stashes_in<'a>(
    dir: &Path,
    history: impl Fn() -> &'a [GitCommit] + Sync,
) -> Result<Vec<BranchStash>, String> {
    // Like `stash_entries`, plus each stash's parents: the first is the
    // commit it was made on.
    let output = run_git(dir, ["stash", "list", "--format=%H%x00%P%x00%gs"])?;
    // Every line counts towards the index, even the ones left out later.
    let lines: Vec<(u32, &str)> = (0..).zip(output.lines()).collect();
    if lines.is_empty() {
        return Ok(Vec::new());
    }
    // Asked of git by the first stash that needs it, if any does.
    let checked_out = LazyLock::new(|| current_branch(dir));
    let describe = |&(index, line): &(u32, &str)| describe(dir, &history, index, line, || checked_out.clone());
    // A stash seen for the first time takes a git call of its own (its
    // files), so a few threads share the stashes out.
    const WORKERS: usize = 8;
    Ok(std::thread::scope(|scope| {
        let working: Vec<_> = lines
            .chunks(lines.len().div_ceil(WORKERS))
            .map(|lines| scope.spawn(|| lines.iter().filter_map(describe).collect::<Vec<_>>()))
            .collect();
        // Joined in the order they were started, which keeps the newest first.
        working.into_iter().flat_map(|stashes| stashes.join().expect("a stash loads")).collect()
    }))
}

/// The stash on `line` of the list `stashes_in` asks for, as the history
/// shows it, or None for one it leaves out (see `parse_subject`).
fn describe<'a>(
    dir: &Path,
    history: impl Fn() -> &'a [GitCommit],
    index: u32,
    line: &str,
    checked_out: impl Fn() -> Option<String>,
) -> Option<BranchStash> {
    let mut fields = line.splitn(3, '\0');
    let (hash, parents, subject) = (fields.next()?.to_string(), fields.next()?, fields.next()?);
    let (branch, message) = parse_subject(subject, checked_out)?;
    let base = parents.split_whitespace().next().unwrap_or_default().to_string();
    // The files first: the history may still be loading meanwhile.
    let files = stash_files(dir, &hash);
    let anchor = anchor_for(dir, history(), &base, &branch);
    Some(BranchStash { hash, index, branch, base, anchor, message, files })
}

/// The files stash `hash` changes, untracked ones included. A stash commit
/// never changes, so each one's list is asked of git once and remembered
/// (every refresh shows every branch's stash).
fn stash_files(dir: &Path, hash: &str) -> Vec<CommitFile> {
    static KNOWN: LazyLock<Mutex<HashMap<String, Vec<CommitFile>>>> = LazyLock::new(Default::default);
    if let Some(files) = KNOWN.lock().ok().and_then(|known| known.get(hash).cloned()) {
        return files;
    }
    let output = run_git(dir, ["stash", "show", "--name-status", "-z", "--include-untracked", hash]);
    let files = parse_name_status(output.as_deref().unwrap_or_default());
    // A failure isn't remembered, so it is asked again next time.
    if let (Ok(_), Ok(mut known)) = (output, KNOWN.lock()) {
        known.insert(hash.to_string(), files.clone());
    }
    files
}

/// Where the graph attaches a stash made on `base` of `branch`: `base`
/// while the branch still contains it, else the branch's tip. A branch
/// that no longer exists leaves it on `base`. Worked out from `commits`, the
/// loaded history, when that reaches back far enough, else asked of git.
fn anchor_for(dir: &Path, commits: &[GitCommit], base: &str, branch: &str) -> String {
    let is_tip = |commit: &&GitCommit| {
        commit.refs.iter().any(|each| each.ref_type == RefType::Branch && each.name == branch)
    };
    if let (Some(tip), true) = (commits.iter().find(is_tip), commits.iter().any(|commit| commit.hash == base)) {
        // Children come before parents, so one pass from the tip down finds
        // every commit of the branch down to `base`.
        let mut on_branch = HashSet::from([tip.hash.as_str()]);
        for commit in commits.iter().take_while(|commit| commit.hash != base) {
            if on_branch.contains(commit.hash.as_str()) {
                on_branch.extend(commit.parents.iter().map(String::as_str));
            }
        }
        return if on_branch.contains(base) { base.to_string() } else { tip.hash.clone() };
    }
    let tip = format!("refs/heads/{branch}");
    // The usual case (the branch still has it) takes one git call.
    if run_git(dir, ["merge-base", "--is-ancestor", base, tip.as_str()]).is_ok() {
        return base.to_string();
    }
    run_git(dir, ["rev-parse", "--verify", "--quiet", &format!("{tip}^{{commit}}")])
        .map_or_else(|_| base.to_string(), |tip| tip.trim().to_string())
}

/// The diff of one file in stash `hash`: against the commit it was made on,
/// or as a whole new file for an untracked file (kept in the stash's third
/// parent).
#[tauri::command]
pub async fn stash_diff(
    repo: Repo<'_>,
    hash: String,
    path: String,
    ignore_whitespace: Option<bool>,
) -> Result<String, String> {
    stash_diff_in(&repo.require()?, &hash, &path, ignore_whitespace)
}

/// `stash_diff` in the repository at `dir`.
fn stash_diff_in(dir: &Path, hash: &str, path: &str, ignore_whitespace: Option<bool>) -> Result<String, String> {
    let hash = assert_hash(hash)?;
    let untracked = format!("{hash}^3");
    let is_untracked = run_git(dir, ["ls-tree", "--name-only", untracked.as_str(), "--", path])
        .is_ok_and(|listed| !listed.trim().is_empty());
    let (from, to) = if is_untracked {
        (EMPTY_TREE.to_string(), untracked)
    } else {
        (format!("{hash}^1"), hash.to_string())
    };
    let mut args = diff_options(ignore_whitespace);
    args.extend([from.as_str(), to.as_str(), "--", path]);
    run_diff(dir, args)
}

/// Stashes `paths` (all changes when empty) on the current branch, `into`
/// a new stash or one the branch has (its newest when left out). Adding to
/// one may stop on conflicts between the two, which `finish_in` (after
/// resolving) or `abort_in` then settle.
#[tauri::command]
pub async fn stash_changes(
    repo: Repo<'_>,
    message: String,
    paths: Option<Vec<String>>,
    into: Option<StashTarget>,
) -> Result<StashOutcome, String> {
    stash_into(&repo.require()?, message.trim(), &paths.unwrap_or_default(), &into.unwrap_or_default())
}

/// Stashes `paths` into the current branch's newest stash (see `stash_into`).
pub(crate) fn stash_in(dir: &Path, message: &str, paths: &[String]) -> Result<StashOutcome, String> {
    stash_into(dir, message, paths, &StashTarget::Newest)
}

/// `stash_changes` in the repository at `dir`, with `message` already
/// trimmed. A stash that is added to keeps its own message.
fn stash_into(dir: &Path, message: &str, paths: &[String], into: &StashTarget) -> Result<StashOutcome, String> {
    let branch = branch_for_stash(dir)?;
    if !has_changes(dir, paths)? {
        return Err("There are no changes to stash.".into());
    }
    let existing = match into {
        StashTarget::Newest => stashes_on(dir, &branch)?.into_iter().next().map(|(hash, _)| hash),
        StashTarget::New => None,
        StashTarget::Existing { hash } => Some(pick_branch_stash(dir, &branch, Some(hash))?),
    };
    let Some(existing) = existing else {
        let message = if message.is_empty() { "Stashed with Gitizen" } else { message };
        push(dir, message, paths)?;
        return Ok(StashOutcome::Done);
    };

    // Set the new changes aside, then everything else, leaving a clean
    // working tree to combine the two stashes in.
    let added = push(dir, INTERNAL, paths)?;
    let rest = if has_changes(dir, &[])? { Some(push(dir, INTERNAL, &[])?) } else { None };
    let state = InProgress { kind: Kind::Add, branch, existing: existing.clone(), added: Some(added.clone()), rest };
    write_in_progress(dir, &state)?;

    // The new changes go in first (they fit HEAD exactly), staged so the
    // stash can merge into them; then the existing stash on top.
    let combined = apply(dir, &added, false)
        .and_then(|()| run_git(dir, ["add", "--all"]).map(drop))
        .map_err(|error| (error, false))
        .and_then(|()| run_git(dir, ["stash", "apply", existing.as_str()]).map(drop).map_err(|error| (error, true)));
    match combined {
        Ok(()) => finish_in(dir).map(|()| StashOutcome::Done),
        Err((_, true)) if !conflicted_files(dir)?.is_empty() => Ok(StashOutcome::Conflicts),
        Err((error, _)) => {
            // Put everything back as it was before failing.
            abort_in(dir)?;
            Err(error)
        }
    }
}

/// Switches to `target` taking every uncommitted change along, for when git
/// won't carry them over itself because `target` changes the same files:
/// they are stashed, the branch is switched, and the stash is applied there
/// and dropped. If they conflict with `target`, it stops like popping a
/// stash ("conflicts"): finishing keeps the merged changes on `target`;
/// aborting leaves them in a stash on the branch they came from.
pub(crate) fn bring_in(dir: &Path, target: &str) -> Result<StashOutcome, String> {
    let source = branch_for_stash(dir)?;
    let stash = push(dir, &format!("Bringing changes to {target}"), &[])?;
    if let Err(error) = run_git(dir, ["checkout", target]) {
        // Still on the source branch: put the changes back.
        apply(dir, &stash, true)?;
        drop_stash_entry(dir, &stash)?;
        return Err(error);
    }
    match apply(dir, &stash, true) {
        Ok(()) => drop_stash_entry(dir, &stash).map(|()| StashOutcome::Done),
        Err(_) if !conflicted_files(dir)?.is_empty() => {
            let state = InProgress { kind: Kind::Pop, branch: target.into(), existing: stash, added: None, rest: None };
            write_in_progress(dir, &state)?;
            Ok(StashOutcome::Conflicts)
        }
        Err(error) => Err(format!(
            "Switched to {target}, but your changes couldn't be applied there, so they are kept as \
             {source}'s stash: {error}"
        )),
    }
}

/// Applies one of the current branch's stashes (`hash`, or its newest when
/// left out) and drops it. If its changes conflict
/// with the branch, stops with them for the conflict editor (the stash is
/// only dropped once they are resolved). Needs nothing staged, so stopping
/// can be undone without losing anything.
#[tauri::command]
pub async fn pop_stash(repo: Repo<'_>, hash: Option<String>) -> Result<StashOutcome, String> {
    pop_in(&repo.require()?, hash.as_deref())
}

/// `pop_stash` in the repository at `dir`.
fn pop_in(dir: &Path, hash: Option<&str>) -> Result<StashOutcome, String> {
    let branch = branch_for_stash(dir)?;
    let existing = pick_branch_stash(dir, &branch, hash)?;
    bring_back(dir, Kind::Pop, branch, existing)
}

/// Applies stash `hash` (any branch's) to the current branch and keeps it in
/// the list, or only its changes to `paths` when given (both paths of a
/// rename). Stops on conflicts like `pop_stash`, and also needs nothing staged.
#[tauri::command]
pub async fn apply_stash(repo: Repo<'_>, hash: String, paths: Option<Vec<String>>) -> Result<StashOutcome, String> {
    apply_stash_in(&repo.require()?, &hash, &paths.unwrap_or_default())
}

/// `apply_stash` in the repository at `dir` (every file when `paths` is empty).
fn apply_stash_in(dir: &Path, hash: &str, paths: &[String]) -> Result<StashOutcome, String> {
    let branch = branch_for_stash(dir)?;
    if !stash_entries(dir)?.iter().any(|(entry, _)| entry == hash) {
        return Err("That stash no longer exists.".into());
    }
    let existing = if paths.is_empty() { hash.to_string() } else { stash_of_files(dir, hash, paths)? };
    bring_back(dir, Kind::Apply, branch, existing)
}

/// The untracked files stash `hash` holds (in its third parent).
fn untracked_in(dir: &Path, hash: &str) -> Vec<String> {
    let untracked = format!("{hash}^3");
    let names = run_git(dir, ["ls-tree", "-r", "-z", "--name-only", untracked.as_str()]).unwrap_or_default();
    names.split('\0').filter(|name| !name.is_empty()).map(str::to_string).collect()
}

/// A commit shaped like stash `hash` but holding only its changes to
/// `paths`, so `git stash apply` can merge just those. It is on no list:
/// only a stopped apply's note refers to it.
fn stash_of_files(dir: &Path, hash: &str, paths: &[String]) -> Result<String, String> {
    let temp = unique_temp_dir("stash")?;
    // `from`'s tree (empty when None) with `paths` as they are in `source`,
    // built in an index of its own so the real one isn't touched.
    let tree_of = |name: &str, from: Option<&str>, source: &str| -> Result<String, String> {
        let run = |args: &[&str]| -> Result<String, String> {
            let mut command = git_command(dir, args);
            command.env("GIT_INDEX_FILE", temp.join(name));
            run_command(command).map(|output| String::from_utf8_lossy(&output).trim().to_string())
        };
        run(&["read-tree", from.unwrap_or("--empty")])?;
        let mut args = vec!["--literal-pathspecs", "reset", "-q", source, "--"];
        args.extend(paths.iter().map(String::as_str));
        run(&args)?;
        run(&["write-tree"])
    };
    let commit = |tree: &str, parents: &[&str]| -> Result<String, String> {
        let mut args = vec!["commit-tree", tree, "-m", INTERNAL];
        args.extend(parents.iter().flat_map(|parent| ["-p", parent]));
        run_git(dir, args).map(|made| made.trim().to_string())
    };
    // A closure so `?` inside it can't skip removing the temp folder below.
    let made = (|| {
        let base = run_git(dir, ["rev-parse", &format!("{hash}^1")])?.trim().to_string();
        let base_tree = run_git(dir, ["rev-parse", &format!("{base}^{{tree}}")])?.trim().to_string();
        let tracked = tree_of("tracked", Some(&base), hash)?;
        let any_untracked = untracked_in(dir, hash).iter().any(|name| paths.contains(name));
        if tracked == base_tree && !any_untracked {
            return Err("The stash doesn't change that file.".to_string());
        }
        // Like a real stash: made on `base`, with a commit for the index and
        // one for the untracked files.
        let index = commit(&base_tree, &[&base])?;
        if !any_untracked {
            return commit(&tracked, &[&base, &index]);
        }
        let untracked = commit(&tree_of("untracked", None, &format!("{hash}^3"))?, &[])?;
        commit(&tracked, &[&base, &index, &untracked])
    })();
    let _ = std::fs::remove_dir_all(&temp);
    made
}

/// Brings stash `existing` back to the working directory: `kind` says
/// whether it is popped (dropped once its changes are in) or applied (kept).
fn bring_back(dir: &Path, kind: Kind, branch: String, existing: String) -> Result<StashOutcome, String> {
    let doing = if kind == Kind::Pop { "popping" } else { "applying" };
    if run_git(dir, ["diff", "--cached", "--quiet"]).is_err() {
        return Err(format!("Commit or unstage your staged changes before {doing} the stash."));
    }
    // git never overwrites a file with a stash's untracked one, but only
    // finds out after changing the other files: refuse before that.
    if let Some(name) = untracked_in(dir, &existing).into_iter().find(|name| dir.join(name).exists()) {
        return Err(format!(
            "The stash adds {name}, which is already in the working directory. Move or delete it before {doing} the stash."
        ));
    }
    match run_git(dir, ["stash", "apply", existing.as_str()]) {
        Ok(_) if kind == Kind::Pop => drop_stash_entry(dir, &existing).map(|()| StashOutcome::Done),
        Ok(_) => Ok(StashOutcome::Done),
        Err(_) if !conflicted_files(dir)?.is_empty() => {
            write_in_progress(dir, &InProgress { kind, branch, existing, added: None, rest: None })?;
            Ok(StashOutcome::Conflicts)
        }
        // git refuses to apply over uncommitted changes to the same files.
        Err(_) if has_changes(dir, &[])? => bring_back_over_changes(dir, kind, branch, existing),
        Err(error) => Err(error),
    }
}

/// Brings `existing` back over uncommitted changes that touch the same
/// files: sets the changes aside, applies the stash to the clean working
/// tree, then merges the changes back in, where they may conflict with the
/// stash (for the conflict editor; `finish_in` or `abort_in` settle it).
fn bring_back_over_changes(dir: &Path, kind: Kind, branch: String, existing: String) -> Result<StashOutcome, String> {
    let rest = push(dir, INTERNAL, &[])?;
    let state = InProgress { kind, branch, existing: existing.clone(), added: None, rest: Some(rest.clone()) };
    write_in_progress(dir, &state)?;
    // The stash goes in first (it fits HEAD), staged so the changes can
    // merge into it; then the changes on top.
    let merged = run_git(dir, ["stash", "apply", existing.as_str()])
        .and_then(|_| run_git(dir, ["add", "--all"]))
        .map_err(|error| (error, false))
        .and_then(|_| run_git(dir, ["stash", "apply", rest.as_str()]).map_err(|error| (error, true)));
    match merged {
        Ok(_) => finish_in(dir).map(|()| StashOutcome::Done),
        Err((_, true)) if !conflicted_files(dir)?.is_empty() => Ok(StashOutcome::Conflicts),
        Err((error, _)) => {
            // Put the stash and the changes back as they were.
            abort_in(dir)?;
            Err(error)
        }
    }
}

/// True while a stopped pop or apply is merging uncommitted changes (set
/// aside first) back into the stash, rather than the stash into the branch.
pub(crate) fn pop_set_aside_changes(dir: &Path) -> bool {
    read_in_progress(dir).is_some_and(|state| state.kind != Kind::Add && state.rest.is_some())
}

/// Throws one of a branch's stashes away for good: `branch`'s (the current
/// branch's when it is left out) stash `hash`, or its newest when left out.
#[tauri::command]
pub async fn drop_stash(repo: Repo<'_>, branch: Option<String>, hash: Option<String>) -> Result<(), String> {
    drop_in(&repo.require()?, branch.as_deref(), hash.as_deref())
}

/// `drop_stash` in the repository at `dir`.
fn drop_in(dir: &Path, branch: Option<&str>, hash: Option<&str>) -> Result<(), String> {
    let branch = match branch {
        Some(branch) => {
            require_no_operation(dir, "discarding a stash")?;
            assert_branch_name(branch)?.to_string()
        }
        None => branch_for_stash(dir)?,
    };
    let existing = pick_branch_stash(dir, &branch, hash)?;
    drop_stash_entry(dir, &existing)
}

/// Finishes a stopped stash operation once its conflicts are resolved:
/// saves the combined stash (bringing back the changes set aside), or
/// leaves the popped or applied changes unstaged, dropping a popped stash.
pub(crate) fn finish_in(dir: &Path) -> Result<(), String> {
    let state = read_in_progress(dir).ok_or("No stash is in progress")?;
    if !conflicted_files(dir)?.is_empty() {
        return Err("Resolve every conflicted file first.".into());
    }
    match state.kind {
        Kind::Pop | Kind::Apply => {
            run_git(dir, ["reset", "-q"])?;
            if state.kind == Kind::Pop {
                drop_stash_entry(dir, &state.existing)?;
            }
            // The changes set aside are merged back in already.
            if let Some(rest) = &state.rest {
                drop_stash_entry(dir, rest)?;
            }
        }
        Kind::Add => {
            let message = stashes_on(dir, &state.branch)?
                .into_iter()
                .find(|(hash, _)| *hash == state.existing)
                .map(|(_, message)| message)
                .unwrap_or_else(|| "Stashed with Gitizen".into());
            if has_changes(dir, &[])? {
                push(dir, &message, &[])?;
            }
            drop_stash_entry(dir, &state.existing)?;
            if let Some(added) = &state.added {
                drop_stash_entry(dir, added)?;
            }
            if let Some(rest) = &state.rest {
                apply(dir, rest, true)
                    .map_err(|error| format!("Your other changes are still in the stash list ({rest}): {error}"))?;
                drop_stash_entry(dir, rest)?;
            }
        }
    }
    clear_in_progress(dir)
}

/// Undoes a stopped stash operation: the branch's stash stays as it was,
/// and the working tree goes back to how it was before.
pub(crate) fn abort_in(dir: &Path) -> Result<(), String> {
    let state = read_in_progress(dir).ok_or("No stash is in progress")?;
    match state.kind {
        Kind::Pop | Kind::Apply if state.rest.is_some() => {
            // The changes were set aside before popping, so the working tree
            // can be emptied and they come back exactly as they were.
            run_git(dir, ["reset", "--hard", "-q"])?;
            run_git(dir, ["clean", "-fdq"])?;
            if let Some(rest) = &state.rest {
                apply(dir, rest, true)?;
                drop_stash_entry(dir, rest)?;
            }
        }
        Kind::Pop | Kind::Apply => {
            // Puts back what the stash changed, keeping unstaged local edits.
            run_git(dir, ["reset", "--merge", "-q"])?;
            // Untracked files the stash brought back.
            for name in untracked_in(dir, assert_hash(&state.existing)?) {
                if let Ok(file) = file_in_repo(dir, &name) {
                    let _ = std::fs::remove_file(file);
                }
            }
        }
        Kind::Add => {
            // Everything of the user's is in the two stashes set aside, so
            // the working tree can be emptied (ignored files are kept).
            run_git(dir, ["reset", "--hard", "-q"])?;
            run_git(dir, ["clean", "-fdq"])?;
            for hash in [&state.added, &state.rest].into_iter().flatten() {
                apply(dir, hash, true)?;
                drop_stash_entry(dir, hash)?;
            }
        }
    }
    clear_in_progress(dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conflicts::operation_in;

    use crate::util::test_support::{commit_file, git, new_repo};

    fn read(dir: &Path, name: &str) -> String {
        std::fs::read_to_string(dir.join(name)).unwrap_or_default()
    }

    /// `stashes_in`, checking that the loaded history and git itself agree on
    /// where each stash attaches.
    fn list_stashes(dir: &Path) -> Vec<BranchStash> {
        let commits = crate::state::log_in(dir).unwrap();
        let stashes = stashes_in(dir, || &commits).unwrap();
        assert_eq!(stashes, stashes_in(dir, || &[]).unwrap());
        stashes
    }

    /// The current branch's newest stash, if it has one.
    fn branch_stash(dir: &Path) -> Option<BranchStash> {
        // While adding to a stash, it is still the branch's (now being rebuilt).
        let branch = read_in_progress(dir).map(|state| state.branch).or_else(|| current_branch(dir))?;
        list_stashes(dir).into_iter().find(|stash| stash.branch == branch)
    }

    fn stash_count(dir: &Path) -> usize {
        stash_entries(dir).unwrap().len()
    }

    /// a.txt "1\n2\n3\n" and b.txt "b\n" on main.
    fn repo() -> std::path::PathBuf {
        let dir = new_repo("stash");
        commit_file(&dir, "a.txt", "1\n2\n3\n");
        commit_file(&dir, "b.txt", "b\n");
        dir
    }

    #[test]
    fn stashes_files_into_one_stash_per_branch() {
        let dir = repo();
        assert!(stash_in(&dir, "", &[]).unwrap_err().contains("no changes"));

        // Stash one file; the other change stays.
        std::fs::write(dir.join("a.txt"), "1\nA\n3\n").unwrap();
        std::fs::write(dir.join("b.txt"), "B\n").unwrap();
        assert_eq!(stash_in(&dir, "First", &["a.txt".into()]).unwrap(), StashOutcome::Done);
        assert_eq!(read(&dir, "a.txt"), "1\n2\n3\n");
        assert_eq!(read(&dir, "b.txt"), "B\n");
        let stash = branch_stash(&dir).unwrap();
        assert_eq!(stash.message, "First");
        assert_eq!(stash.files.iter().map(|file| file.path.as_str()).collect::<Vec<_>>(), ["a.txt"]);
        assert_eq!(stash.base, git(&dir, &["rev-parse", "HEAD"]).trim());
        assert!(stash_diff_in(&dir, &stash.hash, "a.txt", None).unwrap().contains("-2\n+A"));

        // Adding a new file and a staged edit: still one stash, holding all.
        std::fs::write(dir.join("new.txt"), "new\n").unwrap();
        std::fs::write(dir.join("keep.txt"), "keep\n").unwrap();
        git(&dir, &["add", "b.txt"]);
        let paths = ["new.txt".to_string(), "b.txt".to_string()];
        assert_eq!(stash_in(&dir, "", &paths).unwrap(), StashOutcome::Done);
        assert_eq!(stash_count(&dir), 1);
        assert!(read_in_progress(&dir).is_none());
        let stash = branch_stash(&dir).unwrap();
        assert_eq!(stash.message, "First");
        let mut files: Vec<_> = stash.files.iter().map(|file| file.path.clone()).collect();
        files.sort();
        assert_eq!(files, ["a.txt", "b.txt", "new.txt"]);
        // An untracked file shows as entirely new.
        assert!(stash_diff_in(&dir, &stash.hash, "new.txt", None).unwrap().contains("+new"));
        assert!(stash_diff_in(&dir, "HEAD", "a.txt", None).is_err());
        // The change that wasn't stashed is back, untracked as before.
        assert_eq!(git(&dir, &["status", "--porcelain"]), "?? keep.txt\n");

        // The newest stash made on the branch is its stash; other branches
        // don't see it. Popping brings everything back.
        git(&dir, &["stash", "push", "-q", "-u", "-m", "keep it"]);
        git(&dir, &["checkout", "-q", "-b", "other"]);
        assert!(branch_stash(&dir).is_none());
        git(&dir, &["checkout", "-q", "main"]);
        assert_eq!(branch_stash(&dir).unwrap().message, "keep it");
        drop_in(&dir, None, None).unwrap();
        assert_eq!(pop_in(&dir, None).unwrap(), StashOutcome::Done);
        assert_eq!(stash_count(&dir), 0);
        assert_eq!((read(&dir, "a.txt"), read(&dir, "b.txt"), read(&dir, "new.txt")), ("1\nA\n3\n".into(), "B\n".into(), "new\n".into()));
        assert!(pop_in(&dir, None).unwrap_err().contains("no stash"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lists_every_stash_of_a_branch_and_pops_or_drops_any_of_them() {
        let dir = repo();
        // Stashes made outside Gitizen, which would add to the newest instead.
        for (text, message) in [("one", "first"), ("two", "second"), ("three", "third")] {
            std::fs::write(dir.join("a.txt"), format!("1\n{text}\n3\n")).unwrap();
            git(&dir, &["stash", "push", "-q", "-m", message]);
        }
        let stashes = list_stashes(&dir);
        let listed: Vec<_> = stashes.iter().map(|stash| (stash.index, stash.message.as_str())).collect();
        assert_eq!(listed, [(0, "third"), (1, "second"), (2, "first")]);
        assert!(stashes.iter().all(|stash| stash.branch == "main"));

        // Pops the oldest, leaving the others.
        assert_eq!(pop_in(&dir, Some(&stashes[2].hash)).unwrap(), StashOutcome::Done);
        assert_eq!(read(&dir, "a.txt"), "1\none\n3\n");
        git(&dir, &["checkout", "-q", "--", "a.txt"]);
        // Drops the middle one, by hash even though its index moved.
        drop_in(&dir, Some("main"), Some(&stashes[1].hash)).unwrap();
        let left: Vec<_> = list_stashes(&dir).into_iter().map(|stash| stash.message).collect();
        assert_eq!(left, ["third"]);
        assert!(pop_in(&dir, Some(&stashes[1].hash)).unwrap_err().contains("no longer"));
        git(&dir, &["checkout", "-q", "-b", "other"]);
        assert!(drop_in(&dir, None, Some(&stashes[0].hash)).unwrap_err().contains("no longer"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stashes_into_a_new_stash_or_the_one_picked() {
        let dir = repo();
        let stash = |file: &str, message: &str, into: &StashTarget| {
            std::fs::write(dir.join(file), format!("{file}\n")).unwrap();
            stash_into(&dir, message, &[], into)
        };
        // Three stashes side by side on the same commit.
        for message in ["first", "second", "third"] {
            assert_eq!(stash(message, message, &StashTarget::New).unwrap(), StashOutcome::Done);
        }
        let messages = || list_stashes(&dir).into_iter().map(|stash| stash.message).collect::<Vec<_>>();
        assert_eq!(messages(), ["third", "second", "first"]);

        // Added to the middle one, which keeps its message; the others stay.
        let before = list_stashes(&dir);
        let second = StashTarget::Existing { hash: before[1].hash.clone() };
        assert_eq!(stash("more.txt", "", &second).unwrap(), StashOutcome::Done);
        assert_eq!(messages(), ["second", "third", "first"]);
        let after = list_stashes(&dir);
        let mut files: Vec<_> = after[0].files.iter().map(|file| file.path.as_str()).collect();
        files.sort();
        assert_eq!(files, ["more.txt", "second"]);
        assert_eq!((&after[1].hash, &after[2].hash), (&before[0].hash, &before[2].hash));
        assert_eq!(git(&dir, &["status", "--porcelain"]), "");

        // A stash that is gone is refused, leaving the changes alone.
        assert!(stash("late.txt", "", &second).unwrap_err().contains("no longer"));
        assert_eq!(git(&dir, &["status", "--porcelain"]), "?? late.txt\n");
        let parsed: StashTarget = serde_json::from_str(r#"{"kind":"existing","hash":"abcd"}"#).unwrap();
        assert_eq!(parsed, StashTarget::Existing { hash: "abcd".into() });

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn applies_a_stash_or_some_of_its_files_and_keeps_it() {
        let dir = repo();
        git(&dir, &["mv", "b.txt", "moved.txt"]);
        std::fs::write(dir.join("a.txt"), "1\nstashed\n3\n").unwrap();
        std::fs::write(dir.join("new[1].txt"), "new\n").unwrap();
        std::fs::write(dir.join("other.txt"), "other\n").unwrap();
        stash_in(&dir, "Mine", &[]).unwrap();
        let hash = list_stashes(&dir)[0].hash.clone();
        let list = || git(&dir, &["stash", "list", "--format=%H"]).trim().to_string();
        let clean = || {
            git(&dir, &["reset", "-q", "--hard"]);
            git(&dir, &["clean", "-fdq"]);
        };

        // All of it, on another branch too: the stash stays where it was.
        git(&dir, &["checkout", "-q", "-b", "elsewhere"]);
        assert_eq!(apply_stash_in(&dir, &hash, &[]).unwrap(), StashOutcome::Done);
        assert_eq!((read(&dir, "a.txt"), read(&dir, "new[1].txt")), ("1\nstashed\n3\n".into(), "new\n".into()));
        assert!(dir.join("moved.txt").exists() && dir.join("other.txt").exists() && !dir.join("b.txt").exists());
        assert_eq!(list(), hash);
        clean();

        // One changed file, one untracked file, then a rename.
        assert_eq!(apply_stash_in(&dir, &hash, &["a.txt".into()]).unwrap(), StashOutcome::Done);
        assert_eq!(git(&dir, &["status", "--porcelain"]), " M a.txt\n");
        assert_eq!(apply_stash_in(&dir, &hash, &["new[1].txt".into()]).unwrap(), StashOutcome::Done);
        assert_eq!(read(&dir, "new[1].txt"), "new\n");
        assert!(!dir.join("other.txt").exists() && dir.join("b.txt").exists());
        clean();
        assert_eq!(apply_stash_in(&dir, &hash, &["b.txt".into(), "moved.txt".into()]).unwrap(), StashOutcome::Done);
        assert!(dir.join("moved.txt").exists() && !dir.join("b.txt").exists());
        assert_eq!(read(&dir, "a.txt"), "1\n2\n3\n");
        clean();
        assert!(apply_stash_in(&dir, &hash, &["missing.txt".into()]).unwrap_err().contains("doesn't change"));

        // An untracked file already there: refused before touching anything.
        std::fs::write(dir.join("other.txt"), "local\n").unwrap();
        assert!(apply_stash_in(&dir, &hash, &[]).unwrap_err().contains("other.txt"));
        assert_eq!(git(&dir, &["status", "--porcelain"]), "?? other.txt\n");
        assert_eq!(read(&dir, "other.txt"), "local\n");

        // Applied again over the same change: nothing to do, nothing lost.
        clean();
        for _ in 0..2 {
            assert_eq!(apply_stash_in(&dir, &hash, &["a.txt".into()]).unwrap(), StashOutcome::Done);
            assert_eq!(git(&dir, &["status", "--porcelain"]), " M a.txt\n");
        }
        assert_eq!(list(), hash);
        assert!(apply_stash_in(&dir, "abcd1234", &[]).unwrap_err().contains("no longer"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn conflicting_applies_keep_the_stash_when_resolved_or_undone() {
        let dir = repo();
        std::fs::write(dir.join("a.txt"), "1\nstashed\n3\n").unwrap();
        std::fs::write(dir.join("untracked.txt"), "u\n").unwrap();
        stash_in(&dir, "Mine", &[]).unwrap();
        let hash = list_stashes(&dir)[0].hash.clone();
        commit_file(&dir, "a.txt", "1\ncommitted\n3\n");

        // With the branch: abort takes the untracked file away again.
        assert_eq!(apply_stash_in(&dir, &hash, &[]).unwrap(), StashOutcome::Conflicts);
        assert_eq!(operation_in(&dir), Some(Operation::StashApply));
        abort_in(&dir).unwrap();
        assert_eq!(git(&dir, &["status", "--porcelain"]), "");

        // One file: resolving it keeps the stash.
        assert_eq!(apply_stash_in(&dir, &hash, &["a.txt".into()]).unwrap(), StashOutcome::Conflicts);
        assert!(!dir.join("untracked.txt").exists());
        std::fs::write(dir.join("a.txt"), "1\nresolved\n3\n").unwrap();
        git(&dir, &["add", "a.txt"]);
        finish_in(&dir).unwrap();
        assert_eq!(operation_in(&dir), None);
        assert_eq!(git(&dir, &["status", "--porcelain"]), " M a.txt\n");
        assert_eq!(git(&dir, &["stash", "list", "--format=%H"]).trim(), hash);

        // With uncommitted changes, set aside meanwhile: abort restores them.
        git(&dir, &["checkout", "-q", "HEAD~1", "--", "a.txt"]);
        git(&dir, &["commit", "-q", "-m", "Back"]);
        std::fs::write(dir.join("a.txt"), "1\nlocal\n3\n").unwrap();
        assert_eq!(apply_stash_in(&dir, &hash, &["a.txt".into()]).unwrap(), StashOutcome::Conflicts);
        assert!(pop_set_aside_changes(&dir));
        abort_in(&dir).unwrap();
        assert_eq!(read(&dir, "a.txt"), "1\nlocal\n3\n");
        assert_eq!(git(&dir, &["stash", "list", "--format=%H"]).trim(), hash);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lists_stashes_stored_without_a_branch_as_the_checked_out_branchs() {
        let dir = repo();
        // As scripts do: `git stash create` + `git stash store -m`, which
        // records the message without "On <branch>: " (here with a BOM).
        std::fs::write(dir.join("a.txt"), "1\nfix\n3\n").unwrap();
        let hash = git(&dir, &["stash", "create"]).trim().to_string();
        git(&dir, &["checkout", "-q", "--", "a.txt"]);
        git(&dir, &["stash", "store", "-m", "\u{feff}1 of 2: Fix the warnings", &hash]);

        let stashes = list_stashes(&dir);
        let found: Vec<_> = stashes.iter().map(|stash| (stash.branch.as_str(), stash.message.as_str())).collect();
        assert_eq!(found, [("main", "1 of 2: Fix the warnings")]);
        assert_eq!(stashes[0].hash, hash);

        // It can be popped like any of the branch's stashes.
        assert_eq!(pop_in(&dir, Some(&hash)).unwrap(), StashOutcome::Done);
        assert_eq!(read(&dir, "a.txt"), "1\nfix\n3\n");
        assert_eq!(stash_count(&dir), 0);

        // On a detached HEAD there's no branch to put it on.
        git(&dir, &["checkout", "-q", "--", "a.txt"]);
        std::fs::write(dir.join("a.txt"), "1\nfix\n3\n").unwrap();
        let hash = git(&dir, &["stash", "create"]).trim().to_string();
        git(&dir, &["checkout", "-q", "--", "a.txt"]);
        git(&dir, &["stash", "store", "-m", "Detached fix", &hash]);
        git(&dir, &["checkout", "-q", "--detach"]);
        assert!(list_stashes(&dir).is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lists_every_branch_stash_and_keeps_it_on_its_branch() {
        let dir = repo();
        std::fs::write(dir.join("a.txt"), "1\nmain\n3\n").unwrap();
        stash_in(&dir, "On main", &[]).unwrap();
        git(&dir, &["checkout", "-q", "-b", "side"]);
        commit_file(&dir, "c.txt", "c\n");
        std::fs::write(dir.join("b.txt"), "side\n").unwrap();
        stash_in(&dir, "On side", &[]).unwrap();

        // Both stashes are listed, each with its own branch.
        let stashes = list_stashes(&dir);
        let mut found: Vec<_> = stashes.iter().map(|stash| (stash.branch.as_str(), stash.message.as_str())).collect();
        found.sort();
        assert_eq!(found, [("main", "On main"), ("side", "On side")]);
        let side_tip = git(&dir, &["rev-parse", "side"]).trim().to_string();
        let side = stashes.iter().find(|stash| stash.branch == "side").unwrap();
        assert_eq!((side.base.as_str(), side.anchor.as_str()), (side_tip.as_str(), side_tip.as_str()));

        // Undoing the commit it was made on: it moves to the branch's tip,
        // and the history leaves the undone commit out.
        git(&dir, &["reset", "-q", "--soft", "HEAD~1"]);
        git(&dir, &["commit", "-q", "-m", "Redone"]);
        let new_tip = git(&dir, &["rev-parse", "side"]).trim().to_string();
        let side = list_stashes(&dir).into_iter().find(|stash| stash.branch == "side").unwrap();
        assert_eq!(side.base, side_tip);
        assert_eq!(side.anchor, new_tip);
        let history = crate::state::log_in(&dir).unwrap();
        assert!(!history.iter().any(|commit| commit.hash == side_tip));

        // Another branch's stash can be discarded without switching to it.
        drop_in(&dir, Some("main"), None).unwrap();
        assert_eq!(list_stashes(&dir).len(), 1);
        assert!(drop_in(&dir, Some("main"), None).unwrap_err().contains("no stash"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pops_over_uncommitted_changes_to_the_same_file() {
        let dir = repo();
        commit_file(&dir, "long.txt", "1\n2\n3\n4\n5\n6\n7\n");
        std::fs::write(dir.join("long.txt"), "stashed\n2\n3\n4\n5\n6\n7\n").unwrap();
        stash_in(&dir, "Mine", &[]).unwrap();

        // Changes elsewhere in the same file merge without conflicts.
        std::fs::write(dir.join("long.txt"), "1\n2\n3\n4\n5\n6\nlocal\n").unwrap();
        assert_eq!(pop_in(&dir, None).unwrap(), StashOutcome::Done);
        assert_eq!(read(&dir, "long.txt"), "stashed\n2\n3\n4\n5\n6\nlocal\n");
        assert_eq!(stash_count(&dir), 0);
        assert_eq!(git(&dir, &["status", "--porcelain"]), " M long.txt\n");

        // The same line: stops for the conflict editor, labelled as the
        // stash and your changes. Abort puts both back.
        git(&dir, &["checkout", "-q", "--", "long.txt"]);
        std::fs::write(dir.join("a.txt"), "1\nstashed\n3\n").unwrap();
        stash_in(&dir, "Mine", &[]).unwrap();
        std::fs::write(dir.join("a.txt"), "1\nlocal\n3\n").unwrap();
        std::fs::write(dir.join("loose.txt"), "loose\n").unwrap();
        assert_eq!(pop_in(&dir, None).unwrap(), StashOutcome::Conflicts);
        assert_eq!(operation_in(&dir), Some(Operation::StashPop));
        assert!(pop_set_aside_changes(&dir));
        abort_in(&dir).unwrap();
        assert_eq!((read(&dir, "a.txt"), read(&dir, "loose.txt")), ("1\nlocal\n3\n".into(), "loose\n".into()));
        assert_eq!(stash_count(&dir), 1);

        // Resolving it: the stash is gone and the resolution is unstaged.
        assert_eq!(pop_in(&dir, None).unwrap(), StashOutcome::Conflicts);
        std::fs::write(dir.join("a.txt"), "1\nboth\n3\n").unwrap();
        git(&dir, &["add", "a.txt"]);
        finish_in(&dir).unwrap();
        assert_eq!(stash_count(&dir), 0);
        assert_eq!(read(&dir, "a.txt"), "1\nboth\n3\n");
        assert!(dir.join("loose.txt").exists());
        assert!(git(&dir, &["diff", "--cached", "--name-only"]).trim().is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn conflicting_additions_are_resolved_or_undone() {
        let dir = repo();
        std::fs::write(dir.join("a.txt"), "1\nstashed\n3\n").unwrap();
        stash_in(&dir, "Mine", &[]).unwrap();

        // The same line changed again: adding it conflicts.
        std::fs::write(dir.join("a.txt"), "1\nnew\n3\n").unwrap();
        std::fs::write(dir.join("b.txt"), "other\n").unwrap();
        std::fs::write(dir.join("loose.txt"), "loose\n").unwrap();
        assert_eq!(stash_in(&dir, "", &["a.txt".into()]).unwrap(), StashOutcome::Conflicts);
        assert_eq!(operation_in(&dir), Some(Operation::Stash));
        assert_eq!(conflicted_files(&dir).unwrap().len(), 1);
        assert!(stash_in(&dir, "", &[]).unwrap_err().contains("Finish or abort"));
        assert_eq!(branch_stash(&dir).unwrap().message, "Mine");

        // Abort: the stash and every change are as they were.
        abort_in(&dir).unwrap();
        assert_eq!(operation_in(&dir), None);
        assert_eq!(stash_count(&dir), 1);
        assert_eq!((read(&dir, "a.txt"), read(&dir, "b.txt"), read(&dir, "loose.txt")), ("1\nnew\n3\n".into(), "other\n".into(), "loose\n".into()));

        // Again, resolving it: the stash holds the resolution.
        assert_eq!(stash_in(&dir, "", &["a.txt".into()]).unwrap(), StashOutcome::Conflicts);
        std::fs::write(dir.join("a.txt"), "1\nboth\n3\n").unwrap();
        git(&dir, &["add", "a.txt"]);
        finish_in(&dir).unwrap();
        assert_eq!(operation_in(&dir), None);
        assert_eq!(stash_count(&dir), 1);
        assert_eq!(read(&dir, "a.txt"), "1\n2\n3\n");
        assert_eq!((read(&dir, "b.txt"), read(&dir, "loose.txt")), ("other\n".into(), "loose\n".into()));
        let stash = branch_stash(&dir).unwrap();
        assert_eq!(git(&dir, &["show", &format!("{}:a.txt", stash.hash)]), "1\nboth\n3\n");
        assert_eq!(stash.message, "Mine");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn conflicting_pops_are_resolved_or_undone() {
        let dir = repo();
        std::fs::write(dir.join("a.txt"), "1\nstashed\n3\n").unwrap();
        std::fs::write(dir.join("untracked.txt"), "u\n").unwrap();
        stash_in(&dir, "Mine", &[]).unwrap();
        commit_file(&dir, "a.txt", "1\ncommitted\n3\n");
        std::fs::write(dir.join("b.txt"), "local\n").unwrap();

        assert_eq!(pop_in(&dir, None).unwrap(), StashOutcome::Conflicts);
        assert_eq!(operation_in(&dir), Some(Operation::StashPop));
        assert!(dir.join("untracked.txt").exists());
        abort_in(&dir).unwrap();
        assert_eq!(git(&dir, &["status", "--porcelain"]), " M b.txt\n");
        assert_eq!(stash_count(&dir), 1);

        assert_eq!(pop_in(&dir, None).unwrap(), StashOutcome::Conflicts);
        std::fs::write(dir.join("a.txt"), "1\nresolved\n3\n").unwrap();
        git(&dir, &["add", "a.txt"]);
        finish_in(&dir).unwrap();
        assert_eq!(stash_count(&dir), 0);
        let mut status: Vec<_> = git(&dir, &["status", "--porcelain"]).lines().map(str::to_string).collect();
        status.sort();
        assert_eq!(status, [" M a.txt", " M b.txt", "?? untracked.txt"]);

        // Popping needs nothing staged.
        std::fs::write(dir.join("a.txt"), "x\n").unwrap();
        stash_in(&dir, "", &["a.txt".into()]).unwrap();
        git(&dir, &["add", "b.txt"]);
        assert!(pop_in(&dir, None).unwrap_err().contains("staged"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
