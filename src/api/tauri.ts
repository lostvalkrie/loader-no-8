import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import type {
  AppSettings,
  ConvertBatchRequest,
  ConvertBatchResult,
  DependencyStatus,
  DownloadBatchResult,
  DownloadRequest,
  LocalMediaFile,
  MediaMetadata,
  YoutubePickItem,
  YoutubePicksRequest,
  YtDlpUpdateResult,
} from "../types";

export async function checkDependencies(): Promise<DependencyStatus> {
  return invoke<DependencyStatus>("check_dependencies");
}

export async function updateYtDlp(force = false): Promise<YtDlpUpdateResult> {
  return invoke<YtDlpUpdateResult>("update_yt_dlp", { force });
}

export async function getSettings(): Promise<AppSettings> {
  return invoke<AppSettings>("get_settings");
}

export async function setOutputDir(outputDir: string): Promise<AppSettings> {
  return invoke<AppSettings>("set_output_dir", { outputDir });
}

export async function openFolder(path: string): Promise<void> {
  return invoke<void>("open_folder", { path });
}

export async function pickOutputFolder(
  currentDir?: string,
): Promise<string | null> {
  const selected = await open({
    directory: true,
    multiple: false,
    defaultPath: currentDir || undefined,
    title: "Select Loader №8 Output Folder",
  });
  if (typeof selected === "string") {
    return selected;
  }
  return null;
}

export async function pickLocalMediaFiles(): Promise<string[]> {
  const selected = await open({
    directory: false,
    multiple: true,
    title: "Select Media Files to Convert",
    filters: [
      {
        name: "Media Files",
        extensions: [
          "mp4",
          "mkv",
          "webm",
          "mov",
          "avi",
          "flv",
          "wmv",
          "m4v",
          "ts",
          "mpeg",
          "mpg",
          "3gp",
          "vob",
          "ogv",
          "gif",
          "mp3",
          "wav",
          "flac",
          "ogg",
          "opus",
          "m4a",
          "aac",
          "wma",
          "aiff",
          "alac",
          "ac3",
          "png",
          "jpg",
          "jpeg",
          "webp",
          "bmp",
          "tiff",
          "tif",
          "avif",
          "ico",
        ],
      },
      {
        name: "All Files",
        extensions: ["*"],
      },
    ],
  });
  if (!selected) return [];
  return Array.isArray(selected) ? selected : [selected];
}

export async function pickCookiesFile(): Promise<string | null> {
  const selected = await open({
    directory: false,
    multiple: false,
    title: "Select YouTube cookies.txt",
    filters: [
      {
        name: "Cookies File",
        extensions: ["txt"],
      },
      {
        name: "All Files",
        extensions: ["*"],
      },
    ],
  });
  return typeof selected === "string" ? selected : null;
}

export async function detectCookieBrowsers(): Promise<string[]> {
  return invoke<string[]>("detect_cookie_browsers");
}

export async function fetchUrlMetadata(
  url: string,
  cookieBrowser?: string | null,
  cookieFile?: string | null,
): Promise<MediaMetadata> {
  return invoke<MediaMetadata>("fetch_url_metadata", {
    url,
    cookieBrowser: cookieBrowser || null,
    cookieFile: cookieFile || null,
  });
}

export async function fetchYoutubePicks(
  request: YoutubePicksRequest,
): Promise<YoutubePickItem[]> {
  return invoke<YoutubePickItem[]>("fetch_youtube_picks", { request });
}

export async function startDownload(
  request: DownloadRequest,
): Promise<DownloadBatchResult> {
  return invoke<DownloadBatchResult>("start_download", { request });
}

export async function cancelDownload(): Promise<void> {
  return invoke<void>("cancel_download");
}

export async function probeLocalFiles(
  paths: string[],
): Promise<LocalMediaFile[]> {
  return invoke<LocalMediaFile[]>("probe_local_files", { paths });
}

export async function startConversion(
  request: ConvertBatchRequest,
): Promise<ConvertBatchResult> {
  return invoke<ConvertBatchResult>("start_conversion", { request });
}

export async function cancelConversion(): Promise<void> {
  return invoke<void>("cancel_conversion");
}

export function formatBytes(bytes: number | null | undefined): string {
  if (
    bytes === null ||
    bytes === undefined ||
    !Number.isFinite(bytes) ||
    bytes < 0
  ) {
    return "--";
  }
  if (bytes === 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  const idx = Math.min(
    Math.floor(Math.log(bytes) / Math.log(1024)),
    units.length - 1,
  );
  const value = bytes / Math.pow(1024, idx);
  return `${value >= 100 || idx === 0 ? value.toFixed(0) : value.toFixed(1)} ${units[idx]}`;
}

export function formatViewCount(
  views: number | null | undefined,
): string | null {
  if (views === null || views === undefined) return null;
  if (views >= 1_000_000) return `${(views / 1_000_000).toFixed(1)}M views`;
  if (views >= 1_000) return `${(views / 1_000).toFixed(1)}K views`;
  return `${views} views`;
}

export function isValidMediaUrl(raw: string): boolean {
  const trimmed = raw.trim();
  if (!trimmed) return false;
  try {
    const parsed = new URL(trimmed);
    return (
      (parsed.protocol === "http:" || parsed.protocol === "https:") &&
      parsed.hostname.includes(".")
    );
  } catch {
    return false;
  }
}
