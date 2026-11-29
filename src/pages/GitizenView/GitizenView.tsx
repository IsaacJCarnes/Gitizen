import "./GitizenView.css";
import { useGitOperationsContext } from "../../context/GitOperationsContext";
import EmptyRepositoryView from "../../components/EmptyRepositoryView/EmptyRepositoryView";
import RepositoryHeader from "../../components/RepositoryHeader/RepositoryHeader";
import RepoPanel from "../../components/RepoPanel/RepoPanel";
import RepoSidebar from "../../components/RepoSidebar/RepoSidebar";
import ErrorModal from "../../components/ErrorModal/ErrorModal";
import SwitchBranchModal from "../../components/Branches/SwitchBranchModal";
import DefaultContextMenu from "../../components/common/DefaultContextMenu";
import { useResizableWidth } from "../../hooks/useResizableWidth";

/** The sidebar's narrowest (and default) width, in pixels. */
const SIDEBAR_MIN = 320;
/** Width the main panel always keeps when the sidebar is dragged wider. */
const PANEL_MIN = 360;

/**
 * Top-level page. Shows the start screen until a repository is open, then
 * the header and the sidebar + main panel layout, with a handle between them
 * that drags the sidebar wider. The error modal sits on top of either one
 * when an operation fails, and right-clicks that open no other menu get
 * the default one (refresh and theme).
 */
export default function GitizenView(): React.JSX.Element {
  const { repo } = useGitOperationsContext();
  const sidebar = useResizableWidth("gitizen.sidebarWidth", SIDEBAR_MIN, PANEL_MIN);
  // The CSS re-clamps the width too, for when the window gets narrower.
  const layout = {
    "--sidebar-width": `${sidebar.width}px`,
    "--sidebar-min": `${SIDEBAR_MIN}px`,
    "--panel-min": `${PANEL_MIN}px`,
  } as React.CSSProperties;

  return (
    <>
      {repo ? (
        <div className="gitizen-view">
          <RepositoryHeader />
          <main style={layout}>
            <RepoSidebar />
            <div
              {...sidebar.handleProps}
              className={`sidebar-resizer${sidebar.dragging ? " dragging" : ""}`}
              aria-label="Resize sidebar"
              title="Drag to resize the sidebar (double-click to reset)"
            />
            <RepoPanel />
          </main>
          <SwitchBranchModal />
        </div>
      ) : (
        <EmptyRepositoryView />
      )}
      <ErrorModal />
      <DefaultContextMenu />
    </>
  );
}
