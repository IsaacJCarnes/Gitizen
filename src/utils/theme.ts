import { readStorage, writeStorage } from "./storage";

/** The colour themes in `src/styles/theme.css`. */
export type Theme = "light" | "dark";

const THEME_KEY = "gitizen.theme";

/** The theme the operating system asks for. */
function systemTheme(): Theme {
  return window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
}

/** The theme showing now: the one picked in Gitizen, else the system's. */
export function currentTheme(): Theme {
  const picked = document.documentElement.dataset.theme;
  return picked === "light" || picked === "dark" ? picked : systemTheme();
}

/**
 * Puts back the theme picked last time, if any. Called before the first
 * render so the window never flashes the other theme. With nothing saved,
 * the theme follows the system.
 */
export function applySavedTheme(): void {
  const saved = readStorage(THEME_KEY);
  if (saved === "light" || saved === "dark") document.documentElement.dataset.theme = saved;
}

/** Switches to the other theme and remembers it (it no longer follows the system). */
export function toggleTheme(): void {
  const next: Theme = currentTheme() === "dark" ? "light" : "dark";
  document.documentElement.dataset.theme = next;
  writeStorage(THEME_KEY, next);
}
