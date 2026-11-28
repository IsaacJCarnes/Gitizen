import { useEffect, useMemo } from "react";
import type { GitCommit } from "../../shared/gitTypes";
import { branchColors, type BranchColors } from "../utils/branchColors";
import { readStorage, writeStorage } from "../utils/storage";

/** localStorage key of a repository's remembered branch colours. */
const storageKey = (repo: string): string => `gitizen.branchColors:${repo}`;

/** The repository's remembered branch colours; empty when none are saved or they can't be read. */
function load(repo: string): BranchColors {
  try {
    const saved: unknown = JSON.parse(readStorage(storageKey(repo)) ?? "{}");
    return saved !== null && typeof saved === "object" ? (saved as BranchColors) : {};
  } catch {
    return {};
  }
}

/**
 * Branch badge colours for the history (see `branchColors`), remembered per
 * repository in localStorage so merged branches keep theirs between runs.
 */
export function useBranchColors(
  repo: string | null,
  commits: GitCommit[],
  placementOf: Map<string, { lane: number; color: number }>,
  trunk: string | undefined,
): BranchColors {
  const colors = useMemo(
    () => (repo ? branchColors(commits, placementOf, trunk, load(repo)) : {}),
    [repo, commits, placementOf, trunk],
  );
  useEffect(() => {
    // No commits yet (still loading) would wipe every remembered colour.
    if (repo && commits.length > 0) writeStorage(storageKey(repo), JSON.stringify(colors));
  }, [repo, commits.length, colors]);
  return colors;
}
