/** The rows of the commit history and the graph drawn beside them. */
import type { BranchStash, GitCommit } from "../../shared/gitTypes";
import { branchKey } from "./branchColors";
import { buildCommitGraph, type CommitGraph, type GraphNode, type GraphRow } from "./commitGraph";
import { headCommit } from "./history";
import { stashesByBranch } from "./stashes";

/** A branch's stashes' row in the history, drawn as a node of its own. */
export interface StashRow {
  branch: string;
  /** The branch's stashes, oldest (first made) first. */
  stashes: BranchStash[];
}

/** Graph key for a branch's stash row. */
export const stashKey = (branch: string): string => `stash:${branch}`;

/** Graph key for the "Uncommitted changes" row, which has no real hash. */
export const PENDING = "pending";

/** One row: a commit, a branch's stashes, or null for "Uncommitted changes". */
export type HistoryRow = GitCommit | StashRow | null;

/** Refs treated as the trunk, best first: local main, then master, then origin's. */
const TRUNK_REFS = [
  { type: "branch", name: "main" },
  { type: "branch", name: "master" },
  { type: "remote", name: "origin/main" },
  { type: "remote", name: "origin/master" },
] as const;

/**
 * The main branch: its tip's hash, which the graph keeps in the first lane,
 * and its branch name (`main` also for `origin/main`).
 */
function findTrunk(commits: GitCommit[]): { hash: string; branch: string } | undefined {
  for (const ref of TRUNK_REFS) {
    const match = commits.find((commit) =>
      commit.refs.some(({ type, name }) => type === ref.type && name === ref.name),
    );
    if (match) return { hash: match.hash, branch: branchKey(ref) ?? ref.name };
  }
  return undefined;
}

interface HistoryRows {
  rows: HistoryRow[];
  /** The graph, with a row for each of `rows`. */
  graph: CommitGraph;
  /** Each commit's lane and colour, for working out its branches' colours. */
  placements: Map<string, GraphRow>;
  /** The main branch's name, if one was found. */
  trunkBranch: string | undefined;
}

/**
 * Lays out the history: "Uncommitted changes" on top when `hasPending`,
 * then the commits, with each branch's stashes as one row above the commit
 * they are attached to.
 */
export function buildHistoryRows(commits: GitCommit[], stashes: BranchStash[], hasPending: boolean): HistoryRows {
  // Each branch's stashes sit just above the commit their newest is
  // attached to; one whose commit is beyond the loaded history goes at
  // the top, with no line.
  const loaded = new Set(commits.map((commit) => commit.hash));
  const stashesAt = new Map<string, StashRow[]>();
  for (const [branch, own] of stashesByBranch(stashes)) {
    const { anchor } = own[own.length - 1];
    const at = loaded.has(anchor) ? anchor : "";
    stashesAt.set(at, [...(stashesAt.get(at) ?? []), { branch, stashes: own }]);
  }
  const rows: HistoryRow[] = [
    ...(hasPending ? [null] : []),
    ...(stashesAt.get("") ?? []),
    ...commits.flatMap((commit) => [...(stashesAt.get(commit.hash) ?? []), commit]),
  ];

  const trunkRef = findTrunk(commits);
  let trunk = trunkRef?.hash;
  const head = headCommit(commits);
  const nodes = rows.map((entry): GraphNode => {
    if (entry === null) return { hash: PENDING, parents: head ? [head.hash] : [], dashed: true };
    if ("stashes" in entry) {
      const { anchor } = entry.stashes[entry.stashes.length - 1];
      // Pushed aside by the uncommitted changes, it keeps its commit's colour.
      return { hash: stashKey(entry.branch), parents: loaded.has(anchor) ? [anchor] : [], dashed: true, parentColor: true };
    }
    return { hash: entry.hash, parents: entry.parents };
  });
  // Changes on top of main stay in main's lane, else a stash on main does.
  const trunkStash = trunk === undefined ? undefined : stashesAt.get(trunk)?.[0];
  if (hasPending && head && head.hash === trunk) trunk = PENDING;
  else if (trunkStash) trunk = stashKey(trunkStash.branch);
  const graph = buildCommitGraph(nodes, trunk);
  const placements = new Map(
    rows.flatMap((entry, index) =>
      entry && !("stashes" in entry) ? [[entry.hash, graph.rows[index]] as const] : [],
    ),
  );
  return { rows, graph, placements, trunkBranch: trunkRef?.branch };
}
