import "./CommitHistory.css";
import { useMemo } from "react";
import { useGitOperationsContext } from "../../context/GitOperationsContext";
import type { BranchStash, GitCommit, GitRef } from "../../../shared/gitTypes";
import { laneColor } from "../../utils/commitGraph";
import { useBranchColors } from "../../hooks/useBranchColors";
import { useContextMenu } from "../../hooks/useContextMenu";
import { branchKey } from "../../utils/branchColors";
import { pluralize, renamePaths, shortHash } from "../../utils/format";
import { buildHistoryRows, PENDING, stashKey, type StashRow } from "../../utils/historyRows";
import { stashCountLabel } from "../../utils/stashes";
import ContextMenu, { type MenuEntry } from "../common/ContextMenu";
import { useDiscardConfirmation } from "../common/DiscardConfirm";
import { applyTitle, discardStashRequest, OPERATION_IN_PROGRESS, popLabel, stashItem } from "../Stash/stashMenu";
import CommitContextMenu from "./CommitContextMenu";
import CommitGraphCell, { LANE_WIDTH } from "./CommitGraphCell";
import RefBadge from "./RefBadge";

/**
 * The commit history as a graph across all branches. When the working tree
 * has changes, an "Uncommitted changes" row sits on top, attached to HEAD.
 * Clicking a row selects it; the sidebar then shows that row's files.
 * Ctrl+click adds or removes commits and Shift+click selects a range;
 * several commits show their changes together.
 * Right-clicking a commit opens its menu (undo, amend and so on);
 * right-clicking "Uncommitted changes" offers to stash or discard them all,
 * and right-clicking the stash offers to pop, apply or discard it.
 *
 * Every branch's stashes are a node of their own ("Stash", or "4 Stashes"
 * when it has several), attached to the commit its newest was made on (or
 * its branch's tip, once that commit was undone or amended), in a lane of
 * its own. Clicking one shows the branch's oldest stash, or the one picked
 * in the sidebar; the left and right arrow keys then step through them, and
 * right-clicking pops, applies or discards the one shown.
 *
 * Double-clicking a local branch's badge checks that branch out, and a
 * remote branch's with no local branch yet makes one that tracks it. Branch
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
    applyStash,
    discardFiles,
    checkoutBranch,
    repo,
    branches,
    remotes,
  } = git;
  const { confirmDiscard, discardDialog } = useDiscardConfirmation();
  // A commit's menu, or the "Uncommitted changes" row's (null) or a stash's.
  const { menu, openMenu, closeMenu } = useContextMenu<GitCommit | null | StashRow>();
  const changeCount = status?.files.length ?? 0;
  const hasPending = changeCount > 0;

  const { rows, graph, placements, trunkBranch } = useMemo(
    () => buildHistoryRows(commits, stashes, hasPending),
    [commits, stashes, hasPending],
  );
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

  /**
   * What double-clicking a ref's badge checks out: a local branch, or the
   * branch to make for a remote one ("x" for "origin/x"). Undefined for the
   * checked-out branch, tags, and remote branches that have a local one.
   */
  const checkoutOf = (ref: GitRef): { title: string; run: () => void } | undefined => {
    if (ref.type === "branch" && !ref.current) {
      return { title: `Double-click to check out ${ref.name}`, run: () => void checkoutBranch(ref.name) };
    }
    const remote = ref.type === "remote" && remotes.find(({ name }) => ref.name.startsWith(`${name}/`));
    if (!remote) return undefined;
    const local = ref.name.slice(remote.name.length + 1);
    if (local === status?.branch || branches.some((branch) => branch.name === local)) return undefined;
    return {
      title: `Double-click to check out ${local}, a new local branch tracking ${ref.name}`,
      run: () => void checkoutBranch(local, ref.name),
    };
  };

  /** The stash a branch's row stands for: the one selected, else its oldest. */
  const shownStash = ({ branch, stashes: own }: StashRow): BranchStash =>
    selectedStash?.branch === branch ? selectedStash : own[0];

  /** Left and Right on a stash row show the stash made before or after the one shown. */
  const stepStash = (event: React.KeyboardEvent, row: StashRow): void => {
    const step = { ArrowLeft: -1, ArrowRight: 1 }[event.key];
    if (step === undefined || event.ctrlKey || event.altKey || event.metaKey || event.shiftKey) return;
    const shown = shownStash(row);
    const target = row.stashes[row.stashes.findIndex(({ hash }) => hash === shown.hash) + step];
    if (!target) return;
    event.preventDefault();
    selectStash(target);
  };

  // Popping, dropping or discarding needs nothing else in progress.
  const busy = conflicts.operation !== null ? OPERATION_IN_PROGRESS : undefined;
  /** Menu entries for `stash`: pop it (onto its own branch), apply it (here, keeping it) or discard it. */
  const stashEntries = (stash: BranchStash): MenuEntry[] => {
    const pop = popLabel(stash, status?.branch);
    return [
      {
        label: pop.label,
        blocked: busy,
        title: pop.title,
        onSelect: () => void popStash(stash.branch, stash.hash),
      },
      {
        label: "Apply stash",
        blocked: busy,
        title: applyTitle(stash, status?.branch),
        onSelect: () => void applyStash(stash.hash),
      },
      {
        label: "Discard stash…",
        blocked: busy,
        title: "Delete the stash for good",
        onSelect: () => confirmDiscard(discardStashRequest(git, stash)),
      },
    ];
  };
  const pendingEntries: MenuEntry[] = [
    stashItem(git, [], "all changes"),
    "separator",
    {
      label: "Discard all changes…",
      blocked: busy,
      title: "Put every file back as it was in the last commit",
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
                  onKeyDown={(event) => stepStash(event, entry)}
                  title={
                    count > 1
                      ? `Show the ${count} stashes on ${branch}, starting with the first made (← → to step through them)`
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
                    const checkout = checkoutOf(ref);
                    return (
                      <RefBadge
                        key={`${ref.type}:${ref.name}`}
                        gitRef={ref}
                        color={own === undefined ? color : laneColor(own)}
                        onCheckout={checkout?.run}
                        title={checkout?.title}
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
