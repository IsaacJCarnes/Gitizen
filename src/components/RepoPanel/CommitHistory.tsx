import "./CommitHistory.css";
import { useMemo } from "react";
import { useGitOperationsContext } from "../../context/GitOperationsContext";
import type { BranchStash, GitCommit } from "../../../shared/gitTypes";
import { buildCommitGraph, laneColor, type GraphNode } from "../../utils/commitGraph";
import { useBranchColors } from "../../hooks/useBranchColors";
import { useContextMenu } from "../../hooks/useContextMenu";
import { branchKey } from "../../utils/branchColors";
import { pluralize, renamePaths, shortHash } from "../../utils/format";
import { stashCountLabel, stashesByBranch } from "../../utils/stashes";
import ContextMenu, { type MenuEntry } from "../common/ContextMenu";
import { useDiscardConfirmation } from "../common/DiscardConfirm";
import { discardStashRequest, OPERATION_IN_PROGRESS, popLabel, stashItem } from "../Stash/stashMenu";
import CommitContextMenu from "./CommitContextMenu";
import CommitGraphCell, { LANE_WIDTH } from "./CommitGraphCell";
import RefBadge from "./RefBadge";

/** A branch's stashes' row in the history, drawn as a node of its own. */
interface StashRow {
  branch: string;
  /** The branch's stashes, oldest (first made) first. */
  stashes: BranchStash[];
}

/** Graph key for a branch's stash row. */
const stashKey = (branch: string): string => `stash:${branch}`;

/** Graph key for the "Uncommitted changes" row, which has no real hash. */
const PENDING = "pending";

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

/**
 * The commit history as a graph across all branches. When the working tree
 * has changes, an "Uncommitted changes" row sits on top, attached to HEAD.
 * Clicking a row selects it; the sidebar then shows that row's files.
 * Ctrl+click adds or removes commits and Shift+click selects a range;
 * several commits show their changes together.
 * Right-clicking a commit opens its menu (undo, amend and so on);
 * right-clicking "Uncommitted changes" offers to stash or discard them all,
 * and right-clicking the stash offers to pop or discard it.
 *
 * Every branch's stashes are a node of their own ("Stash", or "4 Stashes"
 * when it has several), attached to the commit its newest was made on (or
 * its branch's tip, once that commit was undone or amended), in a lane of
 * its own. Clicking one shows the branch's oldest stash, or the one picked
 * in the sidebar; right-clicking pops or discards that one.
 *
 * Double-clicking a local branch's badge checks that branch out. Branch
 * badges keep their colour once the branch is merged (see `branchColors`).
 */
export default function CommitHistory(): React.JSX.Element {
  const git = useGitOperationsContext();
  const {
    commits,
    status,
    selectedCommit,
    selectedCommits,
    selectCommit,
    stashes,
    conflicts,
    selectedStash,
    selectStash,
    popStash,
    discardFiles,
    checkoutBranch,
    repo,
  } = git;
  const { confirmDiscard, discardDialog } = useDiscardConfirmation();
  // A commit's menu, or the "Uncommitted changes" row's (null) or a stash's.
  const { menu, openMenu, closeMenu } = useContextMenu<GitCommit | null | StashRow>();
  const changeCount = status?.files.length ?? 0;
  const hasPending = changeCount > 0;

  const { rows, graph, placements, trunkBranch } = useMemo(() => {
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
    // null stands for the "Uncommitted changes" row.
    const entries: (GitCommit | null | StashRow)[] = [
      ...(hasPending ? [null] : []),
      ...(stashesAt.get("") ?? []),
      ...commits.flatMap((commit) => [...(stashesAt.get(commit.hash) ?? []), commit]),
    ];

    const trunkRef = findTrunk(commits);
    let trunk = trunkRef?.hash;
    const head = commits.find((commit) => commit.refs.some((ref) => ref.current));
    const nodes = entries.map((entry): GraphNode => {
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
    // Each commit's lane and colour, for working out its branches' colours.
    const placements = new Map(
      entries.flatMap((entry, index) =>
        entry && !("stashes" in entry) ? [[entry.hash, graph.rows[index]] as const] : [],
      ),
    );
    return { rows: entries, graph, placements, trunkBranch: trunkRef?.branch };
  }, [commits, hasPending, stashes]);
  const branchColors = useBranchColors(repo, commits, placements, trunkBranch);

  const width = graph.laneCount * LANE_WIDTH;

  const selectedHashes = new Set(selectedCommits.map((commit) => commit.hash));

  /** A click: Ctrl (or Cmd) adds or removes a commit, Shift selects a range. */
  const select = (commit: GitCommit | null, event: React.MouseEvent): void => {
    if (commit && (event.ctrlKey || event.metaKey)) return selectCommit(commit, "toggle");
    if (commit && event.shiftKey) return selectCommit(commit, "range");
    const already = commit ? selectedCommits.length === 1 && selectedCommit?.hash === commit.hash : !selectedCommit;
    if (!already || selectedStash) selectCommit(commit);
  };

  /** The stash a branch's row stands for: the one selected, else its oldest. */
  const shownStash = ({ branch, stashes: own }: StashRow): BranchStash =>
    selectedStash?.branch === branch ? selectedStash : own[0];

  // Popping, dropping or discarding needs nothing else in progress.
  const busy = conflicts.operation !== null ? OPERATION_IN_PROGRESS : undefined;
  /** Menu entries for `stash`: pop it (onto its own branch) or discard it. */
  const stashEntries = (stash: BranchStash): MenuEntry[] => {
    const pop = popLabel(stash, status?.branch);
    return [
      {
        label: pop.label,
        disabled: Boolean(busy),
        title: busy ?? pop.title,
        onSelect: () => void popStash(stash.branch, stash.hash),
      },
      {
        label: "Discard stash…",
        disabled: Boolean(busy),
        title: busy ?? "Delete the stash for good",
        onSelect: () => confirmDiscard(discardStashRequest(git, stash)),
      },
    ];
  };
  const pendingEntries: MenuEntry[] = [
    stashItem(git, [], "all changes"),
    "separator",
    {
      label: "Discard all changes…",
      disabled: Boolean(busy),
      title: busy ?? "Put every file back as it was in the last commit",
      onSelect: () =>
        confirmDiscard({
          title: "Discard all changes?",
          what: <>Every uncommitted change ({pluralize(changeCount, "file")}), staged or not,</>,
          confirmLabel: "Discard all changes",
          run: () => void discardFiles((status?.files ?? []).flatMap(renamePaths)),
        }),
    },
  ];

  if (rows.length === 0) {
    return <p className="placeholder">No commits yet.</p>;
  }

  return (
    <>
      <ol className="commit-graph">
        {rows.map((entry, index) => {
          const row = graph.rows[index];
          const color = laneColor(row.color);
          if (entry && "stashes" in entry) {
            const { branch } = entry;
            const stash = shownStash(entry);
            const count = entry.stashes.length;
            const label = stashCountLabel(count);
            return (
              <li
                key={stashKey(branch)}
                className={`pending stash${selectedStash?.branch === branch ? " on" : ""}`}
              >
                <button
                  onClick={() => selectStash(stash)}
                  title={
                    count > 1
                      ? `Show the ${count} stashes on ${branch}, starting with the first made`
                      : `Show the changes stashed on ${branch}`
                  }
                  onContextMenu={(event) => openMenu(event, entry)}
                >
                  <span className="refs" />
                  <CommitGraphCell row={row} width={width} pending />
                  <span className="info">
                    <b>{branch === status?.branch ? label : `${label} on ${branch}`}</b>
                    <small>
                      {stash.message} · {pluralize(stash.files.length, "file")}
                    </small>
                  </span>
                </button>
              </li>
            );
          }
          const commit = entry;
          const selected = commit ? selectedHashes.has(commit.hash) : !selectedCommit && !selectedStash;

          return (
            <li
              key={commit?.hash ?? PENDING}
              className={`${commit ? "" : "pending"}${selected ? " on" : ""}`}
            >
              <button
                onClick={(event) => select(commit, event)}
                onContextMenu={(event) => openMenu(event, commit)}
              >
                <span
                  className="refs"
                  title={commit?.refs.map((ref) => ref.name).join(", ")}
                >
                  {commit?.refs.map((ref) => {
                    const key = branchKey(ref);
                    // A branch's own colour, else (tags, unknown branches) the commit's.
                    const own = key === null ? undefined : branchColors[key];
                    return (
                      <RefBadge
                        key={`${ref.type}:${ref.name}`}
                        gitRef={ref}
                        color={own === undefined ? color : laneColor(own)}
                        onCheckout={
                          ref.type === "branch" && !ref.current
                            ? () => void checkoutBranch(ref.name)
                            : undefined
                        }
                      />
                    );
                  })}
                </span>
                <CommitGraphCell row={row} width={width} pending={!commit} />
                <span className="info">
                  {commit ? (
                    <>
                      <b>{commit.message}</b>
                      <small>
                        {commit.author} · {shortHash(commit.hash)} ·{" "}
                        {new Date(commit.date).toLocaleDateString()}
                      </small>
                    </>
                  ) : (
                    <>
                      <b>Uncommitted changes</b>
                      <small>{pluralize(changeCount, "changed file")}</small>
                    </>
                  )}
                </span>
              </button>
            </li>
          );
        })}
      </ol>
      {menu?.target ? (
        "stashes" in menu.target ? (
          <ContextMenu
            x={menu.x}
            y={menu.y}
            entries={stashEntries(shownStash(menu.target))}
            onClose={closeMenu}
          />
        ) : (
          <CommitContextMenu commit={menu.target} x={menu.x} y={menu.y} onClose={closeMenu} />
        )
      ) : (
        menu && <ContextMenu x={menu.x} y={menu.y} entries={pendingEntries} onClose={closeMenu} />
      )}
      {discardDialog}
    </>
  );
}
