import React from "react";
import {
  BarChart3,
  Download,
  FolderOpen,
  FolderCog,
  RefreshCw,
  ShieldCheck,
  AlertTriangle,
} from "lucide-react";
import type { DependencyStatus } from "../types";

interface HeaderProps {
  activeTab: "downloader" | "converter";
  onSelectTab: (tab: "downloader" | "converter") => void;
  outputDir: string;
  onPickOutputDir: () => void;
  onOpenOutputDir: () => void;
  deps: DependencyStatus | null;
  isDownloading: boolean;
  isConverting: boolean;
  statsOpen: boolean;
  onToggleStats: () => void;
  totalProcessedFiles: number;
}

export const Header: React.FC<HeaderProps> = ({
  activeTab,
  onSelectTab,
  outputDir,
  onPickOutputDir,
  onOpenOutputDir,
  deps,
  isDownloading,
  isConverting,
  statsOpen,
  onToggleStats,
  totalProcessedFiles,
}) => {
  const coreReady = Boolean(deps?.ytDlpInstalled && deps?.ffmpegInstalled);

  return (
    <header className="sticky top-0 z-20 border-b border-[#8F8A7E] bg-[#AEA99D]/95 backdrop-blur-md">
      <div className="flex w-full flex-wrap items-center justify-between gap-3 px-4 py-3 sm:px-6 lg:px-8">
        {/* Brand Identity + Unit Status */}
        <div className="flex items-center gap-3">
          <img
            src="/app-icon.png"
            alt="Loader №9"
            className="h-9 w-9 shrink-0 object-contain drop-shadow-[0_0_10px_rgba(146,103,97,0.2)]"
          />
          <div>
            <div className="flex items-center gap-1.5 leading-none">
              <span className="text-base font-extrabold tracking-tight text-[#1F1D1A]">
                LOADER
              </span>
              <span className="kaiju-text-glow font-mono text-base font-extrabold tracking-tight text-[#926761]">
                №9
              </span>
              <span
                className={`ml-1.5 inline-flex items-center gap-1 rounded-full border px-2 py-0.5 font-mono text-[10px] font-semibold uppercase tracking-wider ${
                  deps === null
                    ? "border-[#8F8A7E] bg-[#BCB7AB] text-[#524D46]"
                    : coreReady
                      ? "border-[#926761]/35 bg-[#926761]/10 text-[#6E4641]"
                      : "border-amber-700/40 bg-amber-500/15 text-amber-900"
                }`}
              >
                {coreReady ? (
                  <>
                    <ShieldCheck className="h-3 w-3" />
                    Core Ready
                  </>
                ) : deps === null ? (
                  "Scanning..."
                ) : (
                  <>
                    <AlertTriangle className="h-3 w-3" />
                    Missing Bin
                  </>
                )}
              </span>
            </div>
            <p className="mt-0.5 text-[11px] text-[#524D46]">
              Tactical Media Downloader &amp; Local Transcoder
            </p>
          </div>
        </div>

        {/* Navigation Tabs */}
        <nav className="flex flex-wrap items-center rounded-xl border border-[#8F8A7E] bg-[#BCB7AB] p-1">
          <button
            type="button"
            onClick={() => onSelectTab("downloader")}
            className={`relative flex cursor-pointer items-center gap-2 rounded-lg px-4 py-1.5 text-xs font-semibold transition-all duration-150 ${
              activeTab === "downloader"
                ? "kaiju-pill-active border text-[#1F1D1A]"
                : "border border-transparent text-[#524D46] hover:text-[#1F1D1A]"
            }`}
          >
            <Download
              className={`h-3.5 w-3.5 ${
                activeTab === "downloader" ? "text-[#6E4641]" : ""
              }`}
            />
            <span>URL Downloader</span>
            {isDownloading && (
              <span className="h-2 w-2 animate-pulse rounded-full bg-[#926761] shadow-[0_0_8px_#926761]" />
            )}
          </button>

          <button
            type="button"
            onClick={() => onSelectTab("converter")}
            className={`relative flex cursor-pointer items-center gap-2 rounded-lg px-4 py-1.5 text-xs font-semibold transition-all duration-150 ${
              activeTab === "converter"
                ? "kaiju-pill-active border text-[#1F1D1A]"
                : "border border-transparent text-[#524D46] hover:text-[#1F1D1A]"
            }`}
          >
            <RefreshCw
              className={`h-3.5 w-3.5 ${
                activeTab === "converter" ? "text-[#6E4641]" : ""
              } ${isConverting ? "animate-spin" : ""}`}
            />
            <span>Format Converter</span>
            {isConverting && (
              <span className="h-2 w-2 animate-pulse rounded-full bg-[#926761] shadow-[0_0_8px_#926761]" />
            )}
          </button>

          <button
            type="button"
            onClick={onToggleStats}
            aria-expanded={statsOpen}
            className={`relative flex cursor-pointer items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-semibold transition-all duration-150 ${
              statsOpen
                ? "kaiju-pill-active border text-[#6E4641]"
                : "border border-transparent text-[#524D46] hover:text-[#1F1D1A]"
            }`}
          >
            <BarChart3
              className={`h-3.5 w-3.5 ${statsOpen ? "text-[#6E4641]" : ""}`}
            />
            <span>Stats</span>
            {totalProcessedFiles > 0 && (
              <span className="rounded-full bg-[#926761]/15 px-1.5 py-0.5 font-mono text-[10px] font-bold text-[#6E4641]">
                {totalProcessedFiles}
              </span>
            )}
          </button>
        </nav>

        {/* Output Folder Tactical Bar */}
        <div className="flex min-w-0 max-w-full flex-wrap items-center gap-1.5 rounded-xl border border-[#8F8A7E] bg-[#BCB7AB] px-2.5 py-1.5">
          <span className="text-[11px] font-medium text-[#524D46]">Out:</span>
          <span
            title={outputDir}
            className="max-w-47.5 sm:max-w-65 lg:max-w-85 truncate font-mono text-xs text-[#1F1D1A]"
          >
            {outputDir || "Downloads"}
          </span>
          <button
            type="button"
            onClick={onPickOutputDir}
            title="Change default output folder"
            className="ml-1 inline-flex cursor-pointer items-center gap-1 rounded-md border border-[#8F8A7E] bg-[#C9C4B8] px-2 py-1 text-[11px] font-medium text-[#1F1D1A] transition hover:border-[#926761] hover:text-[#6E4641]"
          >
            <FolderCog className="h-3.5 w-3.5" />
            <span>Change</span>
          </button>
          <button
            type="button"
            onClick={onOpenOutputDir}
            title="Open output folder"
            className="inline-flex cursor-pointer items-center gap-1 rounded-md border border-[#8F8A7E] bg-[#C9C4B8] px-2 py-1 text-[11px] font-medium text-[#6E4641] transition hover:border-[#926761] hover:bg-[#926761]/15"
          >
            <FolderOpen className="h-3.5 w-3.5" />
            <span>Open Folder</span>
          </button>
        </div>
      </div>
    </header>
  );
};
