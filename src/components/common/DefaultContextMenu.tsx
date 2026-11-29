import { useCallback, useEffect, useState } from "react";
import ContextMenu, { type MenuEntry } from "./ContextMenu";
import { useGitOperationsContext } from "../../context/GitOperationsContext";
import { currentTheme, toggleTheme } from "../../utils/theme";

/** Input types that take typed text, where the system's cut, copy and paste menu stays. */
const TEXT_INPUTS = new Set(["text", "search", "url", "email", "password", "number", "tel"]);

/** True for a text field or editable area, which keeps the system menu. */
function isTextField(target: EventTarget | null): boolean {
  if (!(target instanceof Element)) return false;
  const field = target.closest("input, textarea, [contenteditable]:not([contenteditable='false'])");
  if (field instanceof HTMLInputElement) return TEXT_INPUTS.has(field.type);
  return field !== null;
}

interface OpenDefaultMenu {
  x: number;
  y: number;
  /** Text selected when the menu opened, offered for copying. */
  selection: string;
}

/**
 * Replaces the webview's own right-click menu (back, reload, print,
 * inspect...) with Gitizen's: **Refresh** and a light/dark theme switch,
 * plus **Copy** when text is selected. Right-clicks that a component
 * already handled (commits, files, branches) keep their own menus, and text
 * fields keep the system menu for cut, copy and paste. Mount it once.
 */
export default function DefaultContextMenu(): React.JSX.Element | null {
  const { repo, refresh } = useGitOperationsContext();
  const [menu, setMenu] = useState<OpenDefaultMenu | null>(null);
  const closeMenu = useCallback((): void => setMenu(null), []);

  useEffect(() => {
    // React handles its onContextMenu props first (they listen on the root
    // element, below the document), so a handled right-click arrives here
    // with its default already prevented.
    const onContextMenu = (event: MouseEvent): void => {
      if (event.defaultPrevented || isTextField(event.target)) return;
      event.preventDefault();
      setMenu({
        x: event.clientX,
        y: event.clientY,
        selection: window.getSelection()?.toString() ?? "",
      });
    };
    document.addEventListener("contextmenu", onContextMenu);
    return () => document.removeEventListener("contextmenu", onContextMenu);
  }, []);

  if (!menu) return null;

  const entries: MenuEntry[] = [];
  if (menu.selection) {
    entries.push(
      { label: "Copy", onSelect: () => void navigator.clipboard.writeText(menu.selection).catch(console.error) },
      "separator",
    );
  }
  entries.push(
    {
      label: "Refresh",
      title: repo ? "Reload the repository's status, history and branches" : "Reload the window",
      // With no repository open there is only the start screen to reload.
      onSelect: () => (repo ? void refresh() : window.location.reload()),
    },
    {
      label: currentTheme() === "dark" ? "Switch to light theme" : "Switch to dark theme",
      onSelect: toggleTheme,
    },
  );

  return <ContextMenu x={menu.x} y={menu.y} entries={entries} onClose={closeMenu} />;
}
