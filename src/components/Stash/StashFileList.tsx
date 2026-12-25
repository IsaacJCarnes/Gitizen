import "./Stash.css";
import { useAppContext } from "../../context/AppContext";
import { useGitOperationsContext } from "../../context/GitOperationsContext";
import { useContextMenu } from "../../hooks/useContextMenu";
import type { CommitFile } from "../../../shared/gitTypes";
import { renamePaths } from "../../utils/format";
import ContextMenu from "../common/ContextMenu";
import FileListItem from "../common/FileListItem";
import { OPERATION_IN_PROGRESS } from "./stashMenu";

/**
 * Sidebar content while a stash is selected in the history: its message,
 * its branch and the files it changes. Clicking a file shows what the
 * stash changes in it; right-clicking one offers to apply just that file,
 * keeping the stash. When the branch has several stashes, arrows beside
 * the heading step through them, oldest (first made) first.
 */
export default function StashFileList(): React.JSX.Element | null {
  const {
    selectedStash,
    selectedBranchStashes,
    selectStash,
    selectedStashFile,
    selectStashFile,
    applyStash,
    conflicts,
  } = useGitOperationsContext();
  const { view, setView } = useAppContext();
  const { menu, openMenu, closeMenu } = useContextMenu<CommitFile>();
  if (!selectedStash) return null;

  const count = selectedBranchStashes.length;
  const position = selectedBranchStashes.findIndex((stash) => stash.hash === selectedStash.hash);
  const previous = selectedBranchStashes[position - 1];
  const next = selectedBranchStashes[position + 1];

  return (
    <>
      <div className={`commit-summary${count > 1 ? " stash-heading" : ""}`}>
        {count > 1 && (
          <button
            className="stash-step"
            disabled={!previous}
            onClick={() => previous && selectStash(previous)}
            title="Show the stash made before this one"
            aria-label="Previous stash"
          >
            ‹
          </button>
        )}
        <span className="stash-title">
          <b>{selectedStash.message}</b>
          <small title={`stash@{${selectedStash.index}}`}>
            {count > 1 ? `Stash ${position + 1} of ${count} on ` : "Stash on "}
            {selectedStash.branch}
          </small>
        </span>
        {count > 1 && (
          <button
            className="stash-step"
            disabled={!next}
            onClick={() => next && selectStash(next)}
            title="Show the stash made after this one"
            aria-label="Next stash"
          >
            ›
          </button>
        )}
      </div>
      <h2>Stashed files ({selectedStash.files.length})</h2>
      <ul className="file-change-list">
        {selectedStash.files.map((file) => (
          <FileListItem
            key={file.path}
            path={file.path}
            code={file.code}
            title={file.oldPath ? `${file.oldPath} → ${file.path}` : file.path}
            selected={view === "diff" && selectedStashFile?.path === file.path}
            onSelect={() => {
              selectStashFile(file);
              setView("diff");
            }}
            onContextMenu={(event) => openMenu(event, file)}
          />
        ))}
      </ul>
      {menu && (
        <ContextMenu
          x={menu.x}
          y={menu.y}
          entries={[
            {
              label: "Apply file",
              disabled: conflicts.operation !== null,
              title:
                conflicts.operation !== null
                  ? OPERATION_IN_PROGRESS
                  : "Bring only this file's stashed changes to the working directory and keep the stash",
              onSelect: () => void applyStash(selectedStash.hash, renamePaths(menu.target)),
            },
          ]}
          onClose={closeMenu}
        />
      )}
    </>
  );
}
