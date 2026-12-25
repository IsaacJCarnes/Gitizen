import type { BranchStash } from "../../shared/gitTypes";

/**
 * `stashes` (newest first, as the backend lists them) grouped by the branch
 * they were made on, each branch's oldest (first made) first. Branches keep
 * the order in which they first appear.
 */
export function stashesByBranch(stashes: BranchStash[]): Map<string, BranchStash[]> {
  const byBranch = new Map<string, BranchStash[]>();
  for (const stash of stashes) {
    const own = byBranch.get(stash.branch);
    if (own) own.unshift(stash);
    else byBranch.set(stash.branch, [stash]);
  }
  return byBranch;
}

/** "Stash" for a branch's only stash, "4 Stashes" for several. */
export function stashCountLabel(count: number): string {
  return count > 1 ? `${count} Stashes` : "Stash";
}
