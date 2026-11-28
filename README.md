<div align="center">
  <img src="app-icon.png" alt="Gitizen logo" width="100" />
  <h1>Gitizen</h1>
  <p><strong>A fast, friendly desktop Git client for developers who want a clear view of their history and full control over every change.</strong></p>

  <p>
    <a href="https://github.com/IsaacJCarnes/Gitizen/releases/latest">
      <img src="https://img.shields.io/github/v/release/IsaacJCarnes/Gitizen" alt="Latest Release" />
    </a>
  </p>

  <p>
    <a href="#-download--installation">Download</a> •
    <a href="#-features">Features</a> •
    <a href="#-usage">Usage</a> •
    <a href="#build-from-source">Build from Source</a>
  </p>
</div>

---

<!-- Add a screenshot or short GIF of Gitizen here, e.g. docs/screenshot.png -->
<!--
<p align="center">
  <img src="docs/screenshot.png" alt="Gitizen in action" width="750" />
</p>
-->

## Features

- **Commit graph:** every branch, remote and tag in one coloured graph, with your uncommitted changes and each branch's stash shown right where they belong.
- **Line-by-line staging:** stage whole files, single hunks or individual lines from a unified or split diff, including image diffs (side by side, swipe or fade).
- **Built-in conflict editor:** pick lines from each side, edit the result by hand, or hand the file to your merge tool or an AI command. Works for merges, rebases, cherry-picks, reverts, pulls and stashes.
- **Safe history editing:** amend, undo, squash, revert, reset, cherry-pick, merge and rebase from a right-click menu, with Gitizen refusing to rewrite commits anyone else can see.
- **GitHub integration:** sign in through Git Credential Manager, clone your repositories, publish new ones, and open commits on GitHub.
- **Always current:** Gitizen watches your files and refreshes on its own, and fetches in the background so ahead/behind counts stay up to date.
- **AI commit messages:** generate a summary and description from your staged changes with any command line AI tool, such as `claude -p`.
- **Light/Dark theme:** matches your system default and can be toggled through the context menu.

The full feature list lives in [docs.md](docs.md).

## Download & Installation

Download the latest installer for your operating system from the [Releases page](https://github.com/IsaacJCarnes/Gitizen/releases/latest):

| Platform | Download | Notes |
| :--- | :--- | :--- |
| **Windows** | `Gitizen_<version>_x64-setup.exe` | Windows 10/11 (64-bit), installs for the current user without admin rights |
| **macOS** | `Gitizen_<version>_<arch>.dmg` | Apple Silicon (`aarch64`) or Intel (`x64`) |
| **Linux** | `Gitizen_<version>_amd64.AppImage` / `.deb` | Ubuntu 22.04+ or equivalent |

Gitizen runs your installed Git, so **[Git](https://git-scm.com/downloads) must be installed and on your PATH**. Git 2.41 or newer is recommended.

### First-Time Setup / Troubleshooting
- **Windows SmartScreen:** releases aren't code-signed yet, so Windows may say it protected your PC. Click **More info**, then **Run anyway**.
- **macOS Gatekeeper:** if macOS says the app can't be opened because it's from an unidentified developer, right-click Gitizen in Applications and choose **Open**, or go to **System Settings → Privacy & Security** and click **Open Anyway**.
- **Signing in to GitHub:** Gitizen uses Git Credential Manager, which comes with Git for Windows. Without it, you can paste a personal access token instead (a classic token needs the `repo` scope).

## Usage

1. Launch **Gitizen**.
2. Click **Open repository** to pick a local folder, or **Clone repository** to clone one from GitHub or any URL.
3. Tick the files (or lines) you want, write a summary, and press `Ctrl + Enter` (`Cmd + Enter` on macOS) to commit. Use **Push ↑** in the header to send it.

Handy shortcuts and tricks:
- Right-click a commit, branch, file or diff line for everything you can do with it.
- Double-click a branch badge in the history to check that branch out.
- `Ctrl`/`Shift` + click several commits to see their combined changes.
- `Ctrl + S` (`Cmd + S`) saves a file in the built-in editor.

<a id="build-from-source"></a>

## Building from Source

### Prerequisites
- [Node.js](https://nodejs.org/) (LTS) and npm
- [Git](https://git-scm.com/downloads) 2.41 or newer
- The [Rust toolchain](https://rustup.rs/) and Tauri's system dependencies (the Microsoft C++ Build Tools and WebView2 on Windows). See [Tauri's prerequisites](https://v2.tauri.app/start/prerequisites/).

### Local Setup
```bash
git clone https://github.com/IsaacJCarnes/Gitizen.git
cd Gitizen
npm run setup        # install packages and generate the shared TypeScript types
npm run app:dev      # run the app in development mode
```

### Testing and Releasing
```bash
npm test             # Rust tests, TypeScript type-check and ESLint
npm run app:build    # build the installers into src-tauri/target/release/bundle/
```

See the Scripts and Project structure sections of [docs.md](docs.md) for every script and how the code is laid out.

## Contributing & Feedback

Found a bug or have a feature request? Open an [Issue](https://github.com/IsaacJCarnes/Gitizen/issues). Before sending a pull request, read the Conventions section in [docs.md](docs.md) and make sure `npm test` passes.
