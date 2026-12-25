import type { BranchStash } from "../../../shared/gitTypes";
import type { GitOperations } from "../../hooks/useGitOperations";
import { pluralize } from "../../utils/format";
import type { MenuItem } from "../common/ContextMenu";
import type { DiscardRequest } from "../common/DiscardConfirm";

/** Why the stash can't be used while a merge (or similar) is stopped. */
export const OPERATION_IN_PROGRESS = "Finish or abort the operation in progress first";

/** What Pop stash does, for its button and menu item. */
export const POP_TITLE =
  "Bring the stashed changes back to the working directory and remove the stash";

/** What Apply stash does, for its button and menu item. */
export function applyTitle(stash: BranchStash, currentBranch: string | null | undefined): string {
  return stash.branch === currentBranch
    ? "Bring the stashed changes back to the working directory and keep the stash"
    : `Bring the changes stashed on ${stash.branch} to ${currentBranch ?? "the working directory"} and keep the stash`;
}

/** What `confirmDiscard` needs to drop one of a branch's stashes. */
export function discardStashRequest(
  { dropStash }: Pick<GitOperations, "dropStash">,
  stash: BranchStash,
): DiscardRequest {
  return {
    title: "Discard the stash?",
    what: (
      <>
        The stash <q>{stash.message}</q> on <code>{stash.branch}</code> (
        {pluralize(stash.files.length, "file")})
      </>
    ),
    confirmLabel: "Discard stash",
    run: () => void dropStash(stash.branch, stash.hash),
  };
}

/** Pop's label and tooltip for `stash`: another branch's is popped after switching to it. */
export function popLabel(stash: BranchStash, currentBranch: string | null | undefined): {
  label: string;
  title: string;
} {
  return stash.branch === currentBranch
    ? { label: "Pop stash", title: POP_TITLE }
    : {
        label: `Switch to ${stash.branch} and pop`,
        title: `Check out ${stash.branch}, then bring its stashed changes back and remove the stash`,
      };
}

/** How much of a stash's message its menu item shows. */
const MAX_MESSAGE = 40;

/**
 * A menu item that stashes `paths` (every change when empty) on the
 * current branch, e.g. "Stash file". When the checked-out commit already
 * has stashes of the branch, it opens a submenu to make a new stash or add
 * to any one of them.
 */
export function stashItem(
  {
    headStashes,
    status,
    conflicts,
    stashChanges,
  }: Pick<GitOperations, "headStashes" | "status" | "conflicts" | "stashChanges">,
  paths: string[],
  what: string,
): MenuItem {
  let blocked: string | undefined;
  if (conflicts.operation !== null) blocked = OPERATION_IN_PROGRESS;
  else if (status?.branch === null) blocked = "Check out a branch to stash changes on it";
  const label = `Stash ${what}`;
  const asNew = {
    title: blocked ?? `Set aside in a stash of its own on ${status?.branch}, to bring back later`,
    disabled: Boolean(blocked),
    onSelect: () => void stashChanges("", paths, { kind: "new" }),
  };
  if (headStashes.length === 0) return { label, ...asNew };
  return {
    label,
    disabled: Boolean(blocked),
    title: blocked,
    submenu: [
      { label: "New stash", ...asNew },
      "separator",
      ...headStashes.map(({ hash, index, message, files }): MenuItem => {
        const short = message.length > MAX_MESSAGE ? `${message.slice(0, MAX_MESSAGE - 1)}…` : message;
        return {
          label: `Add to stash@{${index}}: ${short}`,
          title: `${message}\n${files.map((file) => file.path).join("\n")}`,
          onSelect: () => void stashChanges("", paths, { kind: "existing", hash }),
        };
      }),
    ],
  };
}
