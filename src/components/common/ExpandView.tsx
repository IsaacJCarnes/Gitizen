import { ReactElement, useState } from "react";
import "./ExpandView.css";

interface ExpandViewProps {
  name: String;
  title: String;
  children?: ReactElement;
  after?:React.JSX.Element;
}

export default function ExpandView({
  name,
  title,
  children,
  after
}: ExpandViewProps): React.JSX.Element {
  const [expanded, setExpanded] = useState(true);
  const classNameBase = name.replace(" ", "-");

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
            disabled={!children}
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
