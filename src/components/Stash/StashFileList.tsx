import "./Stash.css";
import { useAppContext } from "../../context/AppContext";
import { useGitOperationsContext } from "../../context/GitOperationsContext";
import FileListItem from "../common/FileListItem";

/**
 * Sidebar content while a stash is selected in the history: its message,
 * its branch and the files it changes. Clicking a file shows what the
 * stash changes in it. When the branch has several stashes, arrows beside
 * the heading step through them, oldest (first made) first.
 */
export default function StashFileList(): React.JSX.Element | null {
  const { selectedStash, selectedBranchStashes, selectStash, selectedStashFile, selectStashFile } =
    useGitOperationsContext();
  const { view, setView } = useAppContext();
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
          />
        ))}
      </ul>
    </>
  );
}
