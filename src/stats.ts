import type { SavedFileRecord } from "./types";

export interface UsageStats {
  downloadsCount: number;
  conversionsCount: number;
  totalBytes: number;
  formatCounts: Record<string, number>;
}

const STATS_STORAGE_KEY = "loader8.stats.v1";
export const STATS_UPDATED_EVENT = "loader8-stats-updated";

const EMPTY_STATS: UsageStats = {
  downloadsCount: 0,
  conversionsCount: 0,
  totalBytes: 0,
  formatCounts: {},
};

export function loadUsageStats(): UsageStats {
  try {
    const raw = window.localStorage.getItem(STATS_STORAGE_KEY);
    if (!raw) return { ...EMPTY_STATS, formatCounts: {} };
    const parsed = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object") {
      return { ...EMPTY_STATS, formatCounts: {} };
    }
    return {
      downloadsCount: Number(parsed.downloadsCount) || 0,
      conversionsCount: Number(parsed.conversionsCount) || 0,
      totalBytes: Number(parsed.totalBytes) || 0,
      formatCounts:
        parsed.formatCounts && typeof parsed.formatCounts === "object"
          ? parsed.formatCounts
          : {},
    };
  } catch {
    return { ...EMPTY_STATS, formatCounts: {} };
  }
}

export function recordSavedFilesStats(
  files: SavedFileRecord[],
  kind: "download" | "convert",
): void {
  if (!files.length) return;
  const current = loadUsageStats();
  if (kind === "download") {
    current.downloadsCount += files.length;
  } else {
    current.conversionsCount += files.length;
  }
  for (const file of files) {
    current.totalBytes += Number(file.sizeBytes) || 0;
    const key = file.formatLabel || file.formatId.toUpperCase();
    current.formatCounts[key] = (current.formatCounts[key] || 0) + 1;
  }
  try {
    window.localStorage.setItem(STATS_STORAGE_KEY, JSON.stringify(current));
    window.dispatchEvent(new Event(STATS_UPDATED_EVENT));
  } catch {
  }
}

export function resetUsageStats(): void {
  try {
    window.localStorage.removeItem(STATS_STORAGE_KEY);
    window.dispatchEvent(new Event(STATS_UPDATED_EVENT));
  } catch {
  }
}
