import { useAppContext } from "../../context/AppContext";
import { useGitOperationsContext } from "../../context/GitOperationsContext";
import type { CommitFile } from "../../../shared/gitTypes";
import FileListItem from "../common/FileListItem";
import CommitSummary from "./CommitSummary";
import SelectionSummary from "./SelectionSummary";
import ExpandView from "../common/ExpandView";

/**
 * Sidebar content when a commit is selected in the history: the commit's
 * summary and the files it changed. Picking a file opens its diff. With
 * several commits selected, a summary of them and the files they changed
 * together.
 */
export default function CommitFileList(): React.JSX.Element | null {
  const { setView } = useAppContext();
  const {
    selectedCommit,
    selectionBase,
    commitFiles,
    selectedCommitFile,
    setSelectedCommitFile,
  } = useGitOperationsContext();

  if (!selectedCommit) return null;

  /** Shows `file`'s diff in the main panel. */
  const open = (file: CommitFile): void => {
    setSelectedCommitFile(file);
    setView("diff");
  };

  return (
    <>
      {selectionBase ? (
        <SelectionSummary />
      ) : (
        <CommitSummary commit={selectedCommit} />
      )}
      <ExpandView
        name="file-change"
        title={`Changed files (${commitFiles.length})`}
      >
        <ul className="file-change-list">
          {commitFiles.map((file) => (
            <FileListItem
              key={file.path}
              path={file.path}
              code={file.code}
              title={
                file.oldPath ? `${file.oldPath} → ${file.path}` : file.path
              }
              selected={selectedCommitFile?.path === file.path}
              onSelect={() => open(file)}
            />
          ))}
        </ul>
      </ExpandView>
    </>
  );
}
