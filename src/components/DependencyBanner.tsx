import React, { useState } from "react";
import {
  AlertTriangle,
  Check,
  Copy,
  Download,
  RefreshCw,
  Terminal,
} from "lucide-react";
import type { DependencyStatus } from "../types";

interface DependencyBannerProps {
  deps: DependencyStatus | null;
  onRecheck: () => Promise<void>;
  onInstallYtDlp?: () => Promise<void>;
  isUpdatingYtDlp?: boolean;
}

export const DependencyBanner: React.FC<DependencyBannerProps> = ({
  deps,
  onRecheck,
  onInstallYtDlp,
  isUpdatingYtDlp = false,
}) => {
  const [copied, setCopied] = useState(false);
  const [checking, setChecking] = useState(false);

  if (!deps || (deps.ytDlpInstalled && deps.ffmpegInstalled)) {
    return null;
  }

  const missing: string[] = [];
  if (!deps.ytDlpInstalled) missing.push("yt-dlp");
  if (!deps.ffmpegInstalled) missing.push("ffmpeg");

  const installCmd =
    deps.os === "windows"
      ? `winget install ${!deps.ytDlpInstalled ? "yt-dlp.yt-dlp " : ""}${
          !deps.ffmpegInstalled ? "Gyan.FFmpeg" : ""
        }`.trim()
      : deps.os === "macos"
        ? `brew install ${missing.join(" ")}`
        : deps.os === "arch"
          ? `sudo pacman -S --needed ${missing.join(" ")}`
          : `sudo pacman -S --needed ${missing.join(" ")}  # or apt/dnf install ${missing.join(" ")}`;

  const handleCopy = async () => {
    try {
      await navigator.clipboard.writeText(installCmd);
      setCopied(true);
      setTimeout(() => setCopied(false), 2000);
    } catch {
      // ignore clipboard restrictions
    }
  };

  const handleRecheck = async () => {
    setChecking(true);
    try {
      await onRecheck();
    } finally {
      setChecking(false);
    }
  };

  return (
    <div className="mt-4 w-full px-4 sm:px-6 lg:px-8">
      <div className="rounded-xl border border-amber-500/45 bg-[#1A1E24] p-4 shadow-lg">
        <div className="flex flex-wrap items-start justify-between gap-4">
          <div className="flex min-w-0 flex-1 items-start gap-3">
            <div className="mt-0.5 shrink-0 rounded-lg border border-amber-500/40 bg-amber-500/15 p-2 text-amber-300">
              <AlertTriangle className="h-5 w-5" />
            </div>
            <div className="min-w-0 flex-1">
              <h3 className="text-sm font-semibold text-[#F1F5F9]">
                System Dependency Required:{" "}
                <span className="font-mono text-amber-300">
                  {missing.join(" & ")}
                </span>{" "}
                not detected in PATH
              </h3>
              <p className="mt-1 text-xs text-[#94A3B8]">
                Loader №8 uses system-installed binaries for maximum speed and
                up-to-date extractor support. Install via terminal, then click{" "}
                <strong className="text-[#F1F5F9]">Re-check</strong> (restart
                the app if PATH was updated):
              </p>
              <div className="mt-2.5 flex flex-wrap items-center gap-2">
                <div className="flex min-w-0 max-w-full items-center gap-2 overflow-x-auto rounded-lg border border-[#2A303C] bg-[#121417] px-3 py-1.5 font-mono text-xs text-[#00F0B5]">
                  <Terminal className="h-3.5 w-3.5 shrink-0 text-[#94A3B8]" />
                  <span className="break-all">{installCmd}</span>
                </div>
                <button
                  type="button"
                  onClick={handleCopy}
                  className="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[#2A303C] bg-[#222730] px-2.5 py-1.5 text-xs font-medium text-[#F1F5F9] transition hover:border-[#00F0B5] hover:text-[#00F0B5]"
                >
                  {copied ? (
                    <>
                      <Check className="h-3.5 w-3.5 text-[#00F0B5]" />
                      <span>Copied</span>
                    </>
                  ) : (
                    <>
                      <Copy className="h-3.5 w-3.5" />
                      <span>Copy</span>
                    </>
                  )}
                </button>
              </div>
            </div>
          </div>

          <div className="flex shrink-0 flex-wrap items-center gap-2">
            {deps.os === "windows" &&
              !deps.ytDlpInstalled &&
              onInstallYtDlp && (
                <button
                  type="button"
                  onClick={onInstallYtDlp}
                  disabled={isUpdatingYtDlp}
                  className="inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-[#00F0B5] px-3 py-1.5 text-xs font-bold text-[#121417] transition hover:bg-[#06BF9A] disabled:opacity-50"
                >
                  <Download
                    className={`h-3.5 w-3.5 ${isUpdatingYtDlp ? "animate-pulse" : ""}`}
                  />
                  <span>
                    {isUpdatingYtDlp
                      ? "Downloading yt-dlp..."
                      : "Download yt-dlp"}
                  </span>
                </button>
              )}

            <button
              type="button"
              onClick={handleRecheck}
              disabled={checking}
              className="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[#00F0B5]/50 bg-[#00F0B5]/15 px-3 py-1.5 text-xs font-semibold text-[#00F0B5] transition hover:bg-[#00F0B5]/25 disabled:opacity-50"
            >
              <RefreshCw
                className={`h-3.5 w-3.5 ${checking ? "animate-spin" : ""}`}
              />
              <span>Re-check PATH</span>
            </button>
          </div>
        </div>
      </div>
    </div>
  );
};
