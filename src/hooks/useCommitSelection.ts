import { useCallback, useEffect, useRef, useState } from "react";
import type { CommitFile, GitCommit } from "../../shared/gitTypes";
import { gitizen } from "../api/gitizen";
import { commitsBetween } from "../utils/history";
import { loadOrReset, loadUnlessCancelled } from "../utils/load";
import type { GitOperations, SelectHow } from "./useGitOperations";

type CommitSelection = Pick<
  GitOperations,
  | "selectedCommit"
  | "selectedCommits"
  | "selectionBase"
  | "commitFiles"
  | "selectedCommitFile"
  | "setSelectedCommitFile"
  | "commitDiff"
  | "selectCommit"
>;

interface CommitSelectionOptions {
  /** The history, newest first. */
  commits: GitCommit[];
  hideWhitespace: boolean;
  reportError: (caught: unknown) => void;
  /** Called on every selection change, e.g. to leave the stash. Must be stable. */
  onSelect: () => void;
}

/**
 * The commits selected in the history (one, several with Ctrl/Shift+click,
 * or none for "Uncommitted changes"), the files they changed together, and
 * the diff of the file picked among them. Part of `useGitOperations`, which
 * documents the fields it returns.
 */
export function useCommitSelection({
  commits,
  hideWhitespace,
  reportError,
  onSelect,
}: CommitSelectionOptions): CommitSelection {
  // The selected commits, newest first, and the one clicked last, which a
  // Shift+click range starts from.
  const [selection, setSelection] = useState<GitCommit[]>([]);
  const selectionRef = useRef(selection);
  selectionRef.current = selection;
  const selectionAnchor = useRef<string | null>(null);
  const commitsRef = useRef(commits);
  commitsRef.current = commits;
  const selectedCommit = selection[0] ?? null;
  const selectionBase = selection.length > 1 ? selection[selection.length - 1] : null;
  const [commitFiles, setCommitFiles] = useState<CommitFile[]>([]);
  const [selectedCommitFile, setSelectedCommitFile] = useState<CommitFile | null>(null);
  const [commitDiff, setCommitDiff] = useState("");

  // Clear the old commit's files and diff together so a stale file is never
  // diffed against the newly selected commit.
  const selectCommit = useCallback(
    (commit: GitCommit | null, how: SelectHow = "only"): void => {
      const order = commitsRef.current;
      /** Where `hash` is in the history (-1 if it isn't). */
      const position = (hash: string): number => order.findIndex((each) => each.hash === hash);
      let next: GitCommit[] = [];
      if (commit && how === "toggle") {
        const current = selectionRef.current;
        next = current.some((each) => each.hash === commit.hash)
          ? current.filter((each) => each.hash !== commit.hash)
          : [...current, commit];
        selectionAnchor.current = commit.hash;
      } else if (commit && how === "range" && selectionAnchor.current) {
        // Along the branch line when one commit descends from the other.
        const between = commitsBetween(order, selectionAnchor.current, commit.hash);
        next = between.length > 0 ? between : [commit];
      } else if (commit) {
        next = [commit];
        selectionAnchor.current = commit.hash;
      } else {
        selectionAnchor.current = null;
      }
      setSelection(next.sort((a, b) => position(a.hash) - position(b.hash)));
      onSelect();
      setCommitFiles([]);
      setSelectedCommitFile(null);
      setCommitDiff("");
    },
    [onSelect],
  );

  // After a refresh the selection takes the refreshed commits, so their
  // refs (a branch or tag added, HEAD moved away) are current. Commits
  // rewritten or gone (amended, squashed, reset) leave the selection; with
  // none left, the working tree shows again.
  useEffect(() => {
    const byHash = new Map(commits.map((commit) => [commit.hash, commit]));
    const current = selectionRef.current;
    const kept = current.flatMap((commit) => byHash.get(commit.hash) ?? []);
    if (kept.length === 0 && current.length > 0) selectCommit(null);
    else if (kept.length !== current.length || kept.some((commit, index) => commit !== current[index])) {
      setSelection(kept);
    }
  }, [commits, selectCommit]);

  // The loads below follow the selected hashes, not the commit objects, so
  // a refresh that only swaps in fresh objects doesn't load them again.
  const selectedHash = selectedCommit?.hash;
  const baseHash = selectionBase?.hash;

  // Files changed by the selected commit (or commits, together).
  useEffect(() => {
    if (!selectedHash) return;
    return loadUnlessCancelled(gitizen.commitFiles(selectedHash, baseHash), setCommitFiles, reportError);
  }, [selectedHash, baseHash, reportError]);

  // Diff of the file chosen within the selected commit.
  useEffect(
    () =>
      loadOrReset(
        selectedHash && selectedCommitFile
          ? gitizen.commitDiff(
              selectedHash,
              selectedCommitFile.path,
              selectedCommitFile.oldPath,
              hideWhitespace,
              baseHash,
            )
          : null,
        setCommitDiff,
        "",
        reportError,
      ),
    [selectedHash, baseHash, selectedCommitFile, hideWhitespace, reportError],
  );

  return {
    selectedCommit,
    selectedCommits: selection,
    selectionBase,
    commitFiles,
    selectedCommitFile,
    setSelectedCommitFile,
    commitDiff,
    selectCommit,
  };
}
