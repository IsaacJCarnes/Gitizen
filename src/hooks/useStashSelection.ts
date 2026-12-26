import { useCallback, useEffect, useMemo, useState } from "react";
import type { BranchStash, CommitFile } from "../../shared/gitTypes";
import { gitizen } from "../api/gitizen";
import { loadOrReset } from "../utils/load";
import { stashesByBranch } from "../utils/stashes";

interface StashSelectionOptions {
  /** Every stash, from the last refresh (newest first). */
  stashes: BranchStash[];
  hideWhitespace: boolean;
  reportError: (caught: unknown) => void;
}

interface StashSelection {
  /** The stash selected in the history, or null. */
  selectedStash: BranchStash | null;
  /**
   * Every stash of the selected stash's branch, oldest (first made) first,
   * to step through them; empty while no stash is selected.
   */
  selectedBranchStashes: BranchStash[];
  /**
   * Selects `branch`'s stash `hash`, or its oldest when left out; call
   * `selectCommit(null)` first, which leaves any other.
   */
  selectStashOf: (branch: string, hash?: string) => void;
  /** Deselects the stash (a commit or "Uncommitted changes" was picked). Stable. */
  leaveStash: () => void;
  /** File of the selected stash picked in the sidebar, and its diff. */
  selectedStashFile: CommitFile | null;
  setSelectedStashFile: (file: CommitFile | null) => void;
  stashDiff: string;
}

/**
 * The stash selected in the history (like a commit), the file picked
 * among its files and that file's diff. Part of `useGitOperations`, as
 * `useCommitSelection` is for commits.
 */
export function useStashSelection({ stashes, hideWhitespace, reportError }: StashSelectionOptions): StashSelection {
  // The branch whose stash is selected and which of its stashes (null for
  // its oldest), so a refresh keeps it selected.
  const [selected, setSelected] = useState<{ branch: string; hash: string | null } | null>(null);
  const [selectedStashFile, setSelectedStashFile] = useState<CommitFile | null>(null);
  const [stashDiff, setStashDiff] = useState("");

  const leaveStash = useCallback((): void => {
    setSelected(null);
    setSelectedStashFile(null);
  }, []);

  const selectStashOf = useCallback((branch: string, hash?: string): void => {
    setSelected({ branch, hash: hash ?? null });
  }, []);

  const selectedBranchStashes = useMemo(
    () => (selected ? (stashesByBranch(stashes).get(selected.branch) ?? []) : []),
    [stashes, selected],
  );

  // The picked stash, else (none picked, or it was popped or discarded)
  // the branch's oldest.
  const selectedStash = useMemo(
    () =>
      selectedBranchStashes.find((stash) => stash.hash === selected?.hash) ?? selectedBranchStashes[0] ?? null,
    [selectedBranchStashes, selected?.hash],
  );

  // Keep the stash file picked while the stash still has it, and the stash
  // selected while its branch has one.
  useEffect(() => {
    if (!selectedStash) setSelected(null);
    setSelectedStashFile((current) =>
      current && selectedStash?.files.find((file) => file.path === current.path) ? current : null,
    );
  }, [selectedStash]);

  // Diff of the picked stash file, against the commit the stash was made on.
  useEffect(
    () =>
      loadOrReset(
        selectedStash &&
          selectedStashFile &&
          gitizen.stashDiff(selectedStash.hash, selectedStashFile.path, hideWhitespace),
        setStashDiff,
        "",
        reportError,
      ),
    [selectedStash, selectedStashFile, hideWhitespace, reportError],
  );

  return {
    selectedStash,
    selectedBranchStashes,
    selectStashOf,
    leaveStash,
    selectedStashFile,
    setSelectedStashFile,
    stashDiff,
  };
}
