import "./Stash.css";
import { useState } from "react";
import { useGitOperationsContext } from "../../context/GitOperationsContext";
import { useDiscardConfirmation } from "../common/DiscardConfirm";
import { applyTitle, discardStashRequest, OPERATION_IN_PROGRESS, popLabel } from "./stashMenu";

/**
 * Takes the commit form's place while a stash is selected: Pop brings
 * its changes back to the working directory and removes it (switching to
 * its branch first when it is another branch's), Apply brings them to the
 * current branch and keeps the stash, Discard deletes it for good (after
 * the usual warning).
 */
export default function StashActions(): React.JSX.Element | null {
  const git = useGitOperationsContext();
  const { confirmDiscard, discardDialog } = useDiscardConfirmation();
  const [working, setWorking] = useState<"pop" | "apply" | null>(null);
  const stash = git.selectedStash;
  if (!stash) return discardDialog;
  const blocked = git.conflicts.operation !== null ? OPERATION_IN_PROGRESS : undefined;
  const busy = working !== null || Boolean(blocked);
  const pop = popLabel(stash, git.status?.branch);

  /** Pops the stash onto its branch, or applies it here, showing the button busy meanwhile. */
  const run = (action: "pop" | "apply"): void => {
    setWorking(action);
    const done = action === "pop" ? git.popStash(stash.branch, stash.hash) : git.applyStash(stash.hash);
    void done.finally(() => setWorking(null));
  };

  return (
    <div className="commit stash-actions">
      <button className="primary" disabled={busy} title={blocked ?? pop.title} onClick={() => run("pop")}>
        {working === "pop" ? "Popping…" : pop.label}
      </button>
      <button
        disabled={busy}
        title={blocked ?? applyTitle(stash, git.status?.branch)}
        onClick={() => run("apply")}
      >
        {working === "apply" ? "Applying…" : "Apply stash"}
      </button>
      <button
        disabled={busy}
        title={blocked ?? "Delete the stash for good"}
        onClick={() => confirmDiscard(discardStashRequest(git, stash))}
      >
        Discard stash
      </button>
      {discardDialog}
    </div>
  );
}
