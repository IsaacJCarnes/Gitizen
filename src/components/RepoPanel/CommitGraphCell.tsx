import { laneColor, type GraphLine, type GraphRow } from "../../utils/commitGraph";

/**
 * Height of the graph's middle band, where the node and the curves are
 * drawn; also a history row's minimum height (`min-height` in CommitHistory.css).
 */
export const ROW_HEIGHT = 32;
export const LANE_WIDTH = 16;
const NODE_RADIUS = 5;

/** Horizontal centre of a lane, in SVG units. */
const laneX = (lane: number): number => LANE_WIDTH / 2 + lane * LANE_WIDTH;

/** SVG path for one line segment within a row (see `GraphLine.part`). */
function linePath({ from, to, part }: GraphLine): string {
  const x1 = laneX(from);
  const x2 = laneX(to);
  const mid = ROW_HEIGHT / 2;
  if (part === "through") return `M${x1} 0V${ROW_HEIGHT}`;
  if (part === "top") return `M${x1} 0C${x1} ${mid} ${x2} 0 ${x2} ${mid}`;
  return `M${x1} ${mid}C${x2} ${mid} ${x2} ${mid} ${x2} ${ROW_HEIGHT}`;
}

interface CommitGraphCellProps {
  row: GraphRow;
  /** Width of the whole graph column, so every row lines up. */
  width: number;
  /** Pending changes draw a hollow, dashed node instead of a filled one. */
  pending: boolean;
}

/** A straight vertical line filling an extension band, in lane `lane`. */
function Extension({ lane, line }: { lane: number; line: GraphLine }): React.JSX.Element {
  const x = laneX(lane);
  return (
    <line
      x1={x}
      x2={x}
      y1="0"
      y2="100%"
      style={{ stroke: laneColor(line.color) }}
      strokeDasharray={line.dashed ? "3 3" : undefined}
    />
  );
}

/**
 * The graph slice for one history row: lane lines plus the commit's node.
 * The node and curves sit in a fixed band in the middle. A row taller than
 * that (its ref badges wrapped onto more lines) gets a band above and below
 * that stretches to fill it, continuing each line straight up or down.
 */
export default function CommitGraphCell({
  row,
  width,
  pending,
}: CommitGraphCellProps): React.JSX.Element {
  const color = laneColor(row.color);
  // Lines leave the middle band's top edge at their `from` lane, and its
  // bottom edge at `to` (a "bottom" curve ends in the parent's lane).
  const above = row.lines.filter((line) => line.part !== "bottom");
  const below = row.lines.filter((line) => line.part !== "top");

  return (
    <span className="graph" style={{ width }}>
      <svg className="graph-extension" width={width}>
        {above.map((line, index) => (
          <Extension key={index} lane={line.from} line={line} />
        ))}
      </svg>
      <svg width={width} height={ROW_HEIGHT}>
        {row.lines.map((line, index) => (
          <path
            key={index}
            d={linePath(line)}
            // Lane colours are CSS variables, which only style properties
            // (not SVG presentation attributes) resolve everywhere.
            style={{ stroke: laneColor(line.color) }}
            strokeDasharray={line.dashed ? "3 3" : undefined}
          />
        ))}
        <circle
          className={`node${pending ? " pending" : ""}`}
          cx={laneX(row.lane)}
          cy={ROW_HEIGHT / 2}
          r={NODE_RADIUS}
          // The colour goes in a variable so CSS can still restyle the node
          // (e.g. outline the selected one).
          style={{ "--node-color": color } as React.CSSProperties}
          strokeDasharray={pending ? "2 2" : undefined}
        />
      </svg>
      <svg className="graph-extension" width={width}>
        {below.map((line, index) => (
          <Extension key={index} lane={line.to} line={line} />
        ))}
      </svg>
    </span>
  );
}
