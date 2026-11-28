import type { ReactNode } from "react";
import { useState } from "react";
import "./ExpandView.css";

interface ExpandViewProps {
  /** Names the section: its class-name prefix (spaces become "-") and its toggle's label. */
  name: string;
  /** The heading, beside the collapse arrow. */
  title: string;
  /** What collapsing hides. Without it there is no heading or arrow either. */
  children?: ReactNode;
  /** Shown below, collapsed or not. */
  after?: ReactNode;
}

/**
 * A sidebar section whose heading collapses and expands its content. It
 * starts expanded and keeps its state for as long as it stays mounted.
 */
export default function ExpandView({ name, title, children, after }: ExpandViewProps): React.JSX.Element {
  const [expanded, setExpanded] = useState(true);
  const classNameBase = name.replace(/\s+/g, "-");

  return (
    <div className={`${classNameBase} expand-view`}>
      <div className={`${classNameBase}-title expand-title`}>
        {children && (
          <button
            className={`${classNameBase}-toggle expand-toggle`}
            aria-expanded={expanded}
            aria-label={expanded ? `Collapse ${name}` : `Expand ${name}`}
            title={expanded ? "Collapse" : "Expand"}
            onClick={() => setExpanded((open) => !open)}
          >
            <span aria-hidden="true">{expanded ? "▾" : "▸"}</span>
            <h2>{title}</h2>
          </button>
        )}
      </div>
      {expanded && children}
      {after}
    </div>
  );
}
