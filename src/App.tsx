import React, { useCallback, useEffect, useState } from "react";
import {
  checkDependencies,
  getSettings,
  openFolder,
  pickOutputFolder,
  setOutputDir,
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

  const refreshDependencies = useCallback(async () => {
    try {
      const status = await checkDependencies();
      setDeps(status);
    } catch {
      const ua = navigator.userAgent.toLowerCase();
      const fallbackOs = ua.includes("linux")
        ? "arch"
        : ua.includes("mac")
          ? "macos"
          : "windows";
      setDeps({
        ytDlpInstalled: false,
        ytDlpVersion: null,
        ffmpegInstalled: false,
        ffmpegVersion: null,
        ffprobeInstalled: false,
        os: fallbackOs,
      });
    }
  }, []);

  useEffect(() => {
    refreshDependencies();
    getSettings()
      .then((s) => setOutputDirState(s.outputDir))
      .catch(() => {});
  }, [refreshDependencies]);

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

      <DependencyBanner deps={deps} onRecheck={refreshDependencies} />

      <main className="mx-auto w-full max-w-6xl flex-1 px-5 py-5">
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

      <footer className="border-t border-[#2A303C]/60 bg-[#121417] px-5 py-2.5">
        <div className="mx-auto flex max-w-6xl flex-wrap items-center justify-between gap-2 font-mono text-[11px] text-[#94A3B8]">
          <span>LOADER №8</span>
          <div className="flex items-center gap-4">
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
