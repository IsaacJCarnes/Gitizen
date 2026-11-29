import "./FileDiff.css";
import { useEffect, useState } from "react";
import { useAppContext } from "../../context/AppContext";
import { useGitOperationsContext } from "../../context/GitOperationsContext";
import { useContextMenu } from "../../hooks/useContextMenu";
import { useDiffSettings } from "../../hooks/useDiffSettings";
import { gitizen } from "../../api/gitizen";
import { pluralize, shortHash } from "../../utils/format";
import { loadOrReset } from "../../utils/load";
import ContextMenu, { type MenuEntry } from "../common/ContextMenu";
import DiffView, { type LineStaging } from "../common/DiffView";
import { useDiscardConfirmation } from "../common/DiscardConfirm";
import FileEditor from "./FileEditor";
import ImageDiff from "./ImageDiff";
import { isImagePath } from "../../utils/images";

const IMAGE_MODES = [
  { mode: "side", label: "Side by side", title: "The old and new image next to each other" },
  { mode: "swipe", label: "Swipe", title: "Stacked, with a slider splitting old (left) from new (right)" },
  { mode: "fade", label: "Fade", title: "Stacked, with a slider fading from old to new" },
] as const;

/**
 * Diff of the file picked in the sidebar, with a header naming the file and
 * where the change lives (a commit's short hash, or Uncommitted), the diff
 * settings, and a button back to the history.
 *
 * Working-tree diffs show every uncommitted change with a checkbox on each
 * changed line, ticked when that line is staged: tick to stage, untick to
 * unstage. The diff itself stays the same either way. Right-clicking a
 * changed line offers to discard it, or its whole group of changes.
 *
 * A text file that is in the working directory can be edited in place:
 * "Edit" for the working tree's or the last commit's file, "Edit in working
 * directory" for an older commit's, since it is the current file that changes.
 */
export default function FileDiff(): React.JSX.Element {
  const { setView } = useAppContext();
  const {
    selectedCommit,
    selectionBase,
    selectedCommitFile,
    commitDiff,
    selectedFile,
    diff,
    stagedLines,
    stageLines,
    discardLines,
    status,
    reportError,
    selectedStash,
    selectedStashFile,
    stashDiff,
  } = useGitOperationsContext();
  const { settings, updateSettings } = useDiffSettings();
  const [applying, setApplying] = useState(false);
  const { confirmDiscard, discardDialog } = useDiscardConfirmation();
  // A changed line's menu: the line, and its group of changed lines.
  const { menu: lineMenu, openMenu, closeMenu } = useContextMenu<{ line: number; group: number[] }>();

  // A stash file picked in the sidebar is shown read-only, like a commit's.
  const stashFile = !selectedCommit && selectedStash ? selectedStashFile : null;
  const path = selectedCommit ? selectedCommitFile?.path : (stashFile?.path ?? selectedFile?.path);
  const oldPath = selectedCommit ? selectedCommitFile?.oldPath : (stashFile?.oldPath ?? selectedFile?.oldPath);
  const image = isImagePath(path);
  // Whether the image has both an old and a new version to compare; an
  // added or deleted one has nothing to switch between.
  const [comparable, setComparable] = useState(false);
  useEffect(() => setComparable(false), [path, selectedCommit?.hash, stashFile]);
  const shownDiff = selectedCommit ? commitDiff : stashFile ? stashDiff : diff;
  let source = selectedCommit ? shortHash(selectedCommit.hash) : stashFile ? "Stash" : "Uncommitted";
  if (selectedCommit && selectionBase) source = `${shortHash(selectionBase.hash)} … ${source}`;
  // The commit (or stash) whose copy of the file is shown, if not the working tree's.
  const shownHash = selectedCommit?.hash ?? (stashFile ? selectedStash?.hash : undefined);

  // Whether the file can be edited: a text file in the working directory.
  // Checked again after every refresh, since the file may come or go.
  const [editable, setEditable] = useState(false);
  const [editing, setEditing] = useState<{ path: string; text: string } | null>(null);
  useEffect(() => loadOrReset(path ? gitizen.canEditFile(path) : null, setEditable, false), [path, status]);
  // Picking another file (or commit) leaves the editor without saving.
  useEffect(() => setEditing(null), [path, selectedCommit?.hash, stashFile]);
  const editingPath = editing?.path === path ? editing : null;
  // An older commit's file is edited as it is now, in the working directory.
  const atHead = stashFile
    ? false
    : !selectedCommit || selectedCommit.refs.some((ref) => ref.current);

  /** Loads the working-tree file into the editor. */
  const startEditing = (): void => {
    if (!path) return;
    gitizen.workingFile(path).then((text) => setEditing({ path, text }), reportError);
  };

  // Lines are staged by rewriting the index from the diff as shown, so this
  // needs the full diff, not one with whitespace changes hidden.
  let lineStaging: LineStaging | undefined;
  if (!shownHash && selectedFile && !settings.hideWhitespace) {
    lineStaging = {
      staged: new Set(stagedLines),
      // Ticks show at once and the staging queues behind any still running,
      // so the boxes stay usable; only discarding lines blocks them.
      disabled: applying,
      onToggle: (lines, staged) => void stageLines(lines, staged),
    };
  }

  /** Asks, then throws away `lines` of the working-tree file. */
  const discard = (lines: number[]): void => {
    const count = lines.length;
    confirmDiscard({
      title: count === 1 ? "Discard this line?" : `Discard ${count} lines?`,
      what: (
        <>
          {count === 1 ? "The change on this line" : `The changes on ${count} lines`} of{" "}
          <code>{path}</code>
        </>
      ),
      confirmLabel: count === 1 ? "Discard line" : "Discard lines",
      run: () => {
        setApplying(true);
        void discardLines(lines).finally(() => setApplying(false));
      },
    });
  };

  /**
   * Menu entries for changed `line`: discard it, or its whole `group` of
   * changed lines.
   */
  const lineMenuEntries = (line: number, group: number[]): MenuEntry[] => {
    // Discarding maps the lines back onto the file, like staging them.
    const disabled = settings.hideWhitespace || applying;
    const title = settings.hideWhitespace ? "Show whitespace to discard single lines" : undefined;
    const entries: MenuEntry[] = [
      { label: "Discard this line…", disabled, title, onSelect: () => discard([line]) },
    ];
    if (group.length > 1) {
      entries.push({
        label: `Discard these ${pluralize(group.length, "line")}…`,
        disabled,
        title: title ?? "Every changed line of this block",
        onSelect: () => discard(group),
      });
    }
    return entries;
  };

  return (
    <div className="file-diff">
      <header className="diff-header">
        <button onClick={() => setView("history")}>← History</button>
        <span className="path" title={path}>
          {path}
        </span>
        <small>{editingPath ? "Working directory" : source}</small>
        {path && editable && !editingPath && !image && (
          <button
            title={
              atHead
                ? "Edit this file"
                : "Edit this file in the working directory"
            }
            onClick={startEditing}
          >
            {atHead ? "Edit" : "Edit in working directory"}
          </button>
        )}
        {image && comparable && (
          <span className="diff-settings">
            <span className="button-group" role="group" aria-label="Image comparison">
              {IMAGE_MODES.map(({ mode, label, title }) => (
                <button
                  key={mode}
                  className={settings.imageMode === mode ? "active" : ""}
                  aria-pressed={settings.imageMode === mode}
                  title={title}
                  onClick={() => updateSettings({ imageMode: mode })}
                >
                  {label}
                </button>
              ))}
            </span>
          </span>
        )}
        <span className="diff-settings" style={editingPath || image ? { display: "none" } : undefined}>
          <span className="button-group" role="group" aria-label="Diff layout">
            {(["unified", "split"] as const).map((layout) => (
              <button
                key={layout}
                className={settings.layout === layout ? "active" : ""}
                aria-pressed={settings.layout === layout}
                title={layout === "split" ? "Removed lines beside added lines" : "One column"}
                onClick={() => updateSettings({ layout })}
              >
                {layout === "split" ? "Split" : "Unified"}
              </button>
            ))}
          </span>
          <label
            title={
              !selectedCommit && settings.hideWhitespace
                ? "Show whitespace to stage single lines"
                : "Hide changes that only touch whitespace"
            }
          >
            <input
              type="checkbox"
              checked={settings.hideWhitespace}
              onChange={(event) => updateSettings({ hideWhitespace: event.target.checked })}
            />
            Hide whitespace
          </label>
        </span>
      </header>
      {path && editingPath ? (
        <FileEditor
          key={path}
          path={path}
          initialText={editingPath.text}
          onDone={() => setEditing(null)}
        />
      ) : path && image ? (
        <ImageDiff
          path={path}
          oldPath={oldPath}
          hash={shownHash}
          stash={Boolean(stashFile)}
          mode={settings.imageMode}
          reloadKey={shownHash ? undefined : status}
          onComparable={setComparable}
        />
      ) : path ? (
        <DiffView
          diff={shownDiff}
          layout={settings.layout}
          lineStaging={lineStaging}
          loadFile={() => gitizen.fileText(path, shownHash)}
          onLineMenu={
            shownHash
              ? undefined
              : (event, line, group) => openMenu(event, { line, group })
          }
          emptyMessage={
            settings.hideWhitespace ? "No changes besides whitespace." : "No changes to show."
          }
        />
      ) : (
        <p className="placeholder">Select a file in the sidebar.</p>
      )}
      {lineMenu && (
        <ContextMenu
          x={lineMenu.x}
          y={lineMenu.y}
          entries={lineMenuEntries(lineMenu.target.line, lineMenu.target.group)}
          onClose={closeMenu}
        />
      )}
      {discardDialog}
    </div>
  );
}
