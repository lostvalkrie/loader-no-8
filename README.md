# Loader №8 (`loader-no-8`)

> **Disclaimer:** This application was created entirely using AI. If something doesn't work as expected or breaks, it will need manual tweaking and further refinement.

A lightweight desktop media downloader and local format converter built with **Tauri v2 (Rust)** + **React**.

---

## Prerequisites

Install `yt-dlp` and `ffmpeg` so they are available in your system `PATH`:

### Windows

```powershell
winget install yt-dlp.yt-dlp Gyan.FFmpeg
```

### Arch Linux

```bash
sudo pacman -S --needed yt-dlp ffmpeg
```

---

## Installation

### Arch Linux (Build from Source)

```bash
git clone [https://github.com/lostvalkrie/loader-no-8.git](https://github.com/lostvalkrie/loader-no-8.git)
cd loader-no-8
makepkg -si
```

### Windows (Build Standalone `.exe`)

1. Install **Node.js**, **Rust**, and **WebView2**.
2. Clone the repository and build the binary:

```bash
git clone [https://github.com/lostvalkrie/loader-no-8.git](https://github.com/lostvalkrie/loader-no-8.git)
cd loader-no-8
npm install
npx tauri build --no-bundle
```

3. Run the compiled executable from `src-tauri/target/release/loader-no-8.exe`.
