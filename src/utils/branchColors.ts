import type { GitCommit, GitRef } from "../../shared/gitTypes";

/** The colour (lane number, for `laneColor`) last given to each branch, by `branchKey`. */
export type BranchColors = Record<string, number>;

/** Where a commit sits in the graph: its lane and its node's colour. */
interface Placement {
  lane: number;
  color: number;
}

/**
 * The name a branch's colour is kept under, or null for refs that aren't
 * branches (tags, a detached HEAD). A remote branch shares its local
 * branch's colour: `origin/feature/x` is kept as `feature/x`.
 */
export function branchKey(ref: GitRef): string | null {
  if (ref.type === "branch") return ref.name;
  if (ref.type === "remote") return ref.name.slice(ref.name.indexOf("/") + 1);
  return null;
}

/**
 * Works out each branch badge's colour, so a branch keeps its colour after
 * it is merged instead of taking that of the lane it was merged into.
 *
 * A branch "owns" its lane while nothing in the loaded history builds on its
 * tip and the tip isn't in the trunk's lane (lane 0) unless it is the trunk
 * itself. An owning branch takes its lane's colour, which is remembered. Any
 * other branch (merged, fast-forwarded into main, or built on by another)
 * keeps the colour remembered from when it owned a lane, and falls back to
 * its commit's colour when it never did.
 *
 * `trunk` is the trunk branch's key (`main`, say), or undefined when there is
 * none and lane 0 belongs to no one in particular. Returns the new colours,
 * keeping only branches still in `commits`.
 */
export function branchColors(
  commits: GitCommit[],
  placementOf: Map<string, Placement>,
  trunk: string | undefined,
  remembered: BranchColors,
): BranchColors {
  // Commits some loaded commit has as a parent, i.e. that something builds on.
  const builtOn = new Set(commits.flatMap((commit) => commit.parents));
  const owned: BranchColors = {};
  const present = new Set<string>();
  for (const commit of commits) {
    const placement = placementOf.get(commit.hash);
    if (!placement) continue;
    for (const ref of commit.refs) {
      const key = branchKey(ref);
      if (key === null) continue;
      present.add(key);
      const owns =
        !builtOn.has(commit.hash) && (trunk === undefined || placement.lane !== 0 || key === trunk);
      if (owns) owned[key] = placement.color;
    }
  }
  const next: BranchColors = {};
  for (const key of present) {
    const color = owned[key] ?? remembered[key];
    if (color !== undefined) next[key] = color;
  }
  return next;
}
