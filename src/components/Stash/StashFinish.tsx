import "./Stash.css";
import { useGitOperationsContext } from "../../context/GitOperationsContext";
import { pluralize } from "../../utils/format";
import AbortOperationButton from "../Conflicts/AbortOperationButton";

/** What finishing each stopped stash operation says and does. */
const FINISH = {
  stash: {
    then: "save the stash",
    resolved: "Save to keep the combined changes in the stash.",
    label: "Save stash",
  },
  stashPop: {
    then: "finish popping the stash",
    resolved: "Finish to drop the stash and keep its changes here.",
    label: "Finish popping stash",
  },
  stashApply: {
    then: "finish applying the stash",
    resolved: "Finish to keep its changes here; the stash stays too.",
    label: "Finish applying stash",
  },
};

/**
 * Takes the commit form's place while adding to the stash, or popping or
 * applying it, stopped on conflicts: once every file is resolved, saves the
 * combined stash or finishes popping or applying (no commit is made either
 * way). Abort beside it puts the stash and your changes back as they were.
 */
export default function StashFinish(): React.JSX.Element {
  const {
    conflicts: { operation, files },
    continueOperation,
  } = useGitOperationsContext();
  const finish = FINISH[operation === "stashPop" || operation === "stashApply" ? operation : "stash"];

  return (
    <div className="commit stash-finish">
      <p>
        {files.length > 0
          ? `Resolve ${pluralize(files.length, "conflicted file")}, then ${finish.then}.`
          : `All conflicts resolved. ${finish.resolved}`}
      </p>
      <div className="commit-amend">
        <button
          className="primary"
          disabled={files.length > 0}
          title={files.length > 0 ? "Resolve every conflicted file first" : undefined}
          onClick={() => void continueOperation()}
        >
          {finish.label}
        </button>
        <AbortOperationButton />
      </div>
    </div>
  );
}
