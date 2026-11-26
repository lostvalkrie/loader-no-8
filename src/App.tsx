import React, { useCallback, useEffect, useRef, useState } from "react";
import { RefreshCw } from "lucide-react";
import {
  checkDependencies,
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
  const autoCheckTriggeredRef = useRef(false);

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
    <div className="min-h-screen bg-[#121417] text-[#F1F5F9] flex flex-col">
      <Header
        activeTab={activeTab}
        onSelectTab={setActiveTab}
        outputDir={outputDir}
        onPickOutputDir={handlePickOutputDir}
        onOpenOutputDir={handleOpenOutputDir}
        deps={deps}
        isDownloading={isDownloading}
        isConverting={isConverting}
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

      <footer className="border-t border-[#2A303C]/60 bg-[#121417] px-4 py-2.5 sm:px-6 lg:px-8">
        <div className="flex w-full flex-wrap items-center justify-between gap-2 font-mono text-[11px] text-[#94A3B8]">
          <span>LOADER №8</span>
          <div className="flex flex-wrap items-center gap-4">
            <span className="inline-flex items-center gap-1.5">
              <span>
                yt-dlp:{" "}
                <strong
                  className={
                    deps?.ytDlpInstalled ? "text-[#00F0B5]" : "text-amber-300"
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
                  className="inline-flex cursor-pointer items-center gap-1 rounded border border-[#2A303C] bg-[#1A1E24] px-1.5 py-0.5 text-[10px] text-[#94A3B8] transition hover:border-[#00F0B5] hover:text-[#00F0B5] disabled:cursor-not-allowed disabled:opacity-50"
                >
                  <RefreshCw
                    className={`h-2.5 w-2.5 ${isUpdatingYtDlp ? "animate-spin text-[#00F0B5]" : ""}`}
                  />
                  <span>{isUpdatingYtDlp ? "Updating" : "Update"}</span>
                </button>
              )}
              {ytDlpUpdateNote && (
                <span className="text-[10px] text-[#00F0B5]">
                  ({ytDlpUpdateNote})
                </span>
              )}
            </span>
            <span>
              ffmpeg:{" "}
              <strong
                className={
                  deps?.ffmpegInstalled ? "text-[#00F0B5]" : "text-amber-300"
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
