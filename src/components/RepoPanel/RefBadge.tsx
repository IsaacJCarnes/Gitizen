import type { GitRef } from "../../../shared/gitTypes";

interface RefBadgeProps {
  gitRef: GitRef;
  /** Border colour: a branch's own lane colour (see `branchColors`), else its commit's. */
  color: string;
  /**
   * Set for a local branch that isn't checked out, or a remote branch with
   * no local one yet: double-clicking checks it out.
   */
  onCheckout?: () => void;
  /** The badge's tooltip, saying what `onCheckout` does. */
  title?: string;
}

/** Pill showing a branch, remote branch or tag name next to a commit. */
export default function RefBadge({ gitRef, color, onCheckout, title }: RefBadgeProps): React.JSX.Element {
  return (
    <span
      className={`ref ref-${gitRef.type}${gitRef.current ? " current" : ""}`}
      style={{ borderColor: color }}
      title={title}
      onDoubleClick={
        onCheckout &&
        ((event) => {
          event.stopPropagation();
          onCheckout();
        })
      }
    >
      {gitRef.type === "tag" ? "◆ " : ""}
      {gitRef.name}
    </span>
  );
}
