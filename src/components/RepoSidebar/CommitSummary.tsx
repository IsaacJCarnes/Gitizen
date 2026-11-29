import "./CommitSummary.css";
import type { GitCommit } from "../../../shared/gitTypes";
import { shortHash } from "../../utils/format";
import ExpandView from "../common/ExpandView";

/**
 * Header for a selected commit: subject, body, short hash, author and date.
 * The arrow beside the subject collapses it to just the subject; that stays
 * as chosen while other commits are picked.
 */
export default function CommitSummary({
  commit,
}: {
  commit: GitCommit;
}): React.JSX.Element {
  return (
    <ExpandView
      name={"commit-summary"}
      title={commit.message}
      after={
        <small>
          {shortHash(commit.hash)} by {commit.author} on{" "}
          {new Date(commit.date).toLocaleString()}
        </small>
      }
    >
      <>{commit.body ? <p>{commit.body}</p> : null}</>
    </ExpandView>
  );
}
