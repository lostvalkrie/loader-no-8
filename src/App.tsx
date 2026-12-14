import React, { useCallback, useEffect, useRef, useState } from "react";
import { BarChart3, RefreshCw, Trash2, X } from "lucide-react";
import {
  checkDependencies,
  formatBytes,
  getSettings,
  openFolder,
  pickOutputFolder,
  setOutputDir,
  updateYtDlp,
} from "./api/tauri";
import { ConverterTab } from "./components/ConverterTab";
import { DependencyBanner } from "./components/DependencyBanner";
import { DownloaderTab } from "./components/DownloaderTab";
import { Header } from "./components/Header";
import {
  loadUsageStats,
  resetUsageStats,
  STATS_UPDATED_EVENT,
  type UsageStats,
} from "./stats";
import type { DependencyStatus } from "./types";

export const App: React.FC = () => {
  const [activeTab, setActiveTab] = useState<"downloader" | "converter">(
    "downloader",
  );
  const [deps, setDeps] = useState<DependencyStatus | null>(null);
  const [outputDir, setOutputDirState] = useState<string>("");
  const [isDownloading, setIsDownloading] = useState(false);
  const [isConverting, setIsConverting] = useState(false);
  const [isUpdatingYtDlp, setIsUpdatingYtDlp] = useState(false);
  const [ytDlpUpdateNote, setYtDlpUpdateNote] = useState<string | null>(null);
  const [statsOpen, setStatsOpen] = useState(false);
  const [usageStats, setUsageStats] = useState<UsageStats>(() => loadUsageStats());
  const autoCheckTriggeredRef = useRef(false);

  useEffect(() => {
    const refreshStats = () => setUsageStats(loadUsageStats());
    window.addEventListener(STATS_UPDATED_EVENT, refreshStats);
    return () => window.removeEventListener(STATS_UPDATED_EVENT, refreshStats);
  }, []);

  const refreshDependencies = useCallback(async () => {
    try {
      const status = await checkDependencies();
      setDeps(status);
      return status;
    } catch {
      const ua = navigator.userAgent.toLowerCase();
      const fallbackOs = ua.includes("linux")
        ? "arch"
        : ua.includes("mac")
          ? "macos"
          : "windows";
      const fallback: DependencyStatus = {
        ytDlpInstalled: false,
        ytDlpVersion: null,
        ffmpegInstalled: false,
        ffmpegVersion: null,
        ffprobeInstalled: false,
        os: fallbackOs,
      };
      setDeps(fallback);
      return fallback;
    }
  }, []);

  const handleUpdateYtDlp = useCallback(
    async (force = true) => {
      setIsUpdatingYtDlp(true);
      if (force) {
        setYtDlpUpdateNote("checking...");
      }
      try {
        const res = await updateYtDlp(force);
        if (res.status === "updated") {
          await refreshDependencies();
          setYtDlpUpdateNote(`updated → ${res.currentVersion ?? "latest"}`);
          window.setTimeout(() => setYtDlpUpdateNote(null), 5000);
        } else if (force && res.status === "up_to_date") {
          setYtDlpUpdateNote("up to date");
          window.setTimeout(() => setYtDlpUpdateNote(null), 3500);
        } else if (!force) {
          setYtDlpUpdateNote(null);
        }
      } catch (err) {
        if (force) {
          const msg = typeof err === "string" ? err : String(err);
          setYtDlpUpdateNote(`update failed: ${msg}`);
          window.setTimeout(() => setYtDlpUpdateNote(null), 6000);
        } else {
          setYtDlpUpdateNote(null);
        }
      } finally {
        setIsUpdatingYtDlp(false);
      }
    },
    [refreshDependencies],
  );

  useEffect(() => {
    refreshDependencies().then((status) => {
      if (
        !autoCheckTriggeredRef.current &&
        status.os === "windows" &&
        status.ytDlpInstalled
      ) {
        autoCheckTriggeredRef.current = true;
        handleUpdateYtDlp(false);
      }
    });
    getSettings()
      .then((s) => setOutputDirState(s.outputDir))
      .catch(() => {});
  }, [refreshDependencies, handleUpdateYtDlp]);

  const handlePickOutputDir = async () => {
    try {
      const picked = await pickOutputFolder(outputDir);
      if (picked) {
        const saved = await setOutputDir(picked);
        setOutputDirState(saved.outputDir);
      }
    } catch {
      // ignore cancelled dialog
    }
  };

  const handleOpenOutputDir = async () => {
    if (!outputDir) return;
    try {
      await openFolder(outputDir);
    } catch {
      // ignore
    }
  };

  return (
    <div className="min-h-screen bg-[#AEA99D] text-[#1F1D1A] flex flex-col">
      <Header
        activeTab={activeTab}
        onSelectTab={setActiveTab}
        outputDir={outputDir}
        onPickOutputDir={handlePickOutputDir}
        onOpenOutputDir={handleOpenOutputDir}
        deps={deps}
        isDownloading={isDownloading}
        isConverting={isConverting}
        statsOpen={statsOpen}
        onToggleStats={() => setStatsOpen((prev) => !prev)}
        totalProcessedFiles={
          usageStats.downloadsCount + usageStats.conversionsCount
        }
      />

      <DependencyBanner
        deps={deps}
        onRecheck={async () => {
          await refreshDependencies();
        }}
        onInstallYtDlp={() => handleUpdateYtDlp(true)}
        isUpdatingYtDlp={isUpdatingYtDlp}
      />

      <main className="w-full flex-1 px-4 py-4 sm:px-6 sm:py-5 lg:px-8">
        {statsOpen && (() => {
          const totalFiles =
            usageStats.downloadsCount + usageStats.conversionsCount;
          const formatEntries = Object.entries(usageStats.formatCounts)
            .sort((a, b) => b[1] - a[1])
            .slice(0, 6);
          const topCount = formatEntries[0]?.[1] ?? 1;
          return (
            <section className="mb-4 rounded-xl border border-[#926761]/35 bg-[#BCB7AB] p-4 shadow-[0_0_20px_rgba(146,103,97,0.06)]">
              <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
                <div className="flex items-center gap-2">
                  <BarChart3 className="h-4 w-4 text-[#6E4641]" />
                  <h2 className="text-xs font-semibold uppercase tracking-wider text-[#1F1D1A]">
                    Session &amp; Local Statistics
                  </h2>
                </div>
                <div className="flex items-center gap-2">
                  {totalFiles > 0 && (
                    <button
                      type="button"
                      onClick={resetUsageStats}
                      className="inline-flex cursor-pointer items-center gap-1 rounded-md border border-[#8F8A7E] bg-[#C9C4B8] px-2.5 py-1 text-[11px] text-[#524D46] transition hover:border-rose-500/50 hover:text-rose-900"
                    >
                      <Trash2 className="h-3 w-3" />
                      <span>Reset</span>
                    </button>
                  )}
                  <button
                    type="button"
                    onClick={() => setStatsOpen(false)}
                    className="cursor-pointer rounded-md border border-[#8F8A7E] bg-[#C9C4B8] p-1 text-[#524D46] transition hover:text-[#1F1D1A]"
                  >
                    <X className="h-3.5 w-3.5" />
                  </button>
                </div>
              </div>

              <div className="grid grid-cols-2 gap-2.5 sm:grid-cols-4">
                <div className="rounded-lg border border-[#8F8A7E] bg-[#AEA99D] px-3 py-2">
                  <div className="text-[10px] uppercase tracking-wider text-[#524D46]">
                    Total Files
                  </div>
                  <div className="mt-0.5 font-mono text-base font-bold text-[#6E4641]">
                    {totalFiles}
                  </div>
                </div>
                <div className="rounded-lg border border-[#8F8A7E] bg-[#AEA99D] px-3 py-2">
                  <div className="text-[10px] uppercase tracking-wider text-[#524D46]">
                    Downloaded
                  </div>
                  <div className="mt-0.5 font-mono text-base font-bold text-[#1F1D1A]">
                    {usageStats.downloadsCount}
                  </div>
                </div>
                <div className="rounded-lg border border-[#8F8A7E] bg-[#AEA99D] px-3 py-2">
                  <div className="text-[10px] uppercase tracking-wider text-[#524D46]">
                    Converted
                  </div>
                  <div className="mt-0.5 font-mono text-base font-bold text-[#1F1D1A]">
                    {usageStats.conversionsCount}
                  </div>
                </div>
                <div className="rounded-lg border border-[#8F8A7E] bg-[#AEA99D] px-3 py-2">
                  <div className="text-[10px] uppercase tracking-wider text-[#524D46]">
                    Total Volume
                  </div>
                  <div className="mt-0.5 font-mono text-base font-bold text-[#6E4641]">
                    {formatBytes(usageStats.totalBytes)}
                  </div>
                </div>
              </div>

              {formatEntries.length > 0 ? (
                <div className="mt-3 space-y-1.5 border-t border-[#8F8A7E]/80 pt-3">
                  <div className="text-[10px] font-semibold uppercase tracking-wider text-[#524D46]">
                    Top Formats
                  </div>
                  <div className="grid gap-1.5 sm:grid-cols-2">
                    {formatEntries.map(([label, count]) => (
                      <div
                        key={label}
                        className="flex items-center gap-2 rounded-md border border-[#8F8A7E]/70 bg-[#AEA99D]/70 px-2.5 py-1.5"
                      >
                        <span className="w-28 truncate font-mono text-[11px] font-semibold text-[#1F1D1A]">
                          {label}
                        </span>
                        <div className="h-1.5 flex-1 overflow-hidden rounded-full bg-[#C9C4B8]">
                          <div
                            className="h-full rounded-full bg-[#926761]"
                            style={{
                              width: `${Math.max(8, Math.round((count / topCount) * 100))}%`,
                            }}
                          />
                        </div>
                        <span className="w-7 text-right font-mono text-[11px] font-bold text-[#6E4641]">
                          {count}
                        </span>
                      </div>
                    ))}
                  </div>
                </div>
              ) : (
                <p className="mt-3 text-xs text-[#524D46]">
                  No completed downloads or conversions yet. Processed files
                  will appear here automatically.
                </p>
              )}
            </section>
          );
        })()}
        <div className={activeTab === "downloader" ? "block" : "hidden"}>
          <DownloaderTab
            outputDir={outputDir}
            onDownloadingChange={setIsDownloading}
          />
        </div>
        <div className={activeTab === "converter" ? "block" : "hidden"}>
          <ConverterTab
            outputDir={outputDir}
            isActiveTab={activeTab === "converter"}
            onConvertingChange={setIsConverting}
          />
        </div>
      </main>

      <footer className="border-t border-[#8F8A7E]/60 bg-[#AEA99D] px-4 py-2.5 sm:px-6 lg:px-8">
        <div className="flex w-full flex-wrap items-center justify-between gap-2 font-mono text-[11px] text-[#524D46]">
          <span>LOADER №9</span>
          <div className="flex flex-wrap items-center gap-4">
            <span className="inline-flex items-center gap-1.5">
              <span>
                yt-dlp:{" "}
                <strong
                  className={
                    deps?.ytDlpInstalled ? "text-[#6E4641]" : "text-amber-900"
                  }
                >
                  {deps?.ytDlpVersion ?? "missing"}
                </strong>
              </span>
              {deps?.os === "windows" && (
                <button
                  type="button"
                  onClick={() => handleUpdateYtDlp(true)}
                  disabled={isUpdatingYtDlp || isDownloading}
                  title="Check and update yt-dlp to latest release"
                  className="inline-flex cursor-pointer items-center gap-1 rounded border border-[#8F8A7E] bg-[#BCB7AB] px-1.5 py-0.5 text-[10px] text-[#524D46] transition hover:border-[#926761] hover:text-[#6E4641] disabled:cursor-not-allowed disabled:opacity-50"
                >
                  <RefreshCw
                    className={`h-2.5 w-2.5 ${isUpdatingYtDlp ? "animate-spin text-[#6E4641]" : ""}`}
                  />
                  <span>{isUpdatingYtDlp ? "Updating" : "Update"}</span>
                </button>
              )}
              {ytDlpUpdateNote && (
                <span className="text-[10px] text-[#6E4641]">
                  ({ytDlpUpdateNote})
                </span>
              )}
            </span>
            <span>
              ffmpeg:{" "}
              <strong
                className={
                  deps?.ffmpegInstalled ? "text-[#6E4641]" : "text-amber-900"
                }
              >
                {deps?.ffmpegVersion
                  ? deps.ffmpegVersion.replace(/^ffmpeg version\s+/i, "")
                  : "missing"}
              </strong>
            </span>
          </div>
        </div>
      </footer>
    </div>
  );
};

export default App;
