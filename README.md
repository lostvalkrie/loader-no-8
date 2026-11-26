<img src="app-icon.png" alt="Loader №8" width="72" align="left" />

# Loader №8 (`loader-no-8`)

Lightweight desktop media downloader and issueslocal are welcomeformat converter built with **Tauri v2 (Rust)** + **React** + **Tailwind CSS v4**.

<br clear="left" />

> **Disclaimer:** This application was created using AI and refined with contributors. If something doesn't work as expected or breaks, PRs and issues are welcome + **Tailwind CSS v4**.

---

## Installation & DownloadInstallation & Download

### Windows (Pre-built `.msi`)

Download the latest standalone `.msi` installer from [Releases](https://github.com/lostvalkrie/loader-no-8/releases).

> **Note:** The pre-built Windows MSI already includes bundled `yt-dlp` and `ffmpeg` binaries — no extra dependencies or PATH setup required.

### Arch Linux (Build from Source)

```bash
git clone https://github.com/lostvalkrie/loader-no-8.git
cd loader-no-8
makepkg -si
```

---

## Development Prerequisites

If you build from source without bundled binaries, install `yt-dlp` and `ffmpeg` in your system `PATH`:

### Windows (Pre-built `.msi`)

Download the latest standalone `.msi` installer from [Releases](https://github.com/lostvalkrie/loader-no-8/releases).

> **Note:** The pre-built Windows MSI already includes bundled `yt-dlp` and `ffmpeg` binaries — no extra dependencies or `PATH` setup required.

### Arch Linux (Build from Source)

```bash
git clone https://github.com/lostvalkrie/loader-no-8.git
cd loader-no-8
makepkg -si
```

---

## Development Prerequisites

If you build from source without bundled binaries, install `yt-dlp` and `ffmpeg` in your system `PATH`:

### Windows

```powershell
winget install yt-dlp.yt-dlp Gyan.FFmpeg
```

### Arch Linux

```bash
sudo pacman -S --needed yt-dlp ffmpeg
```

---

## Manual Build from SourceManual Build from Source

1. Install **Node.js** (v20+), **Rust**, and system build tools (or **WebView2** on Windows).
2. Clone repository and run:
3. Install **Node.js** (v20+), **Rust**, and system build tools (or **WebView2** on Windows).
4. Clone the repository and run:

```bash
git clone https://github.com/lostvalkrie/loader-no-8.git
cd loader-no-8
npm install
npm run build
npx tauri build
```
