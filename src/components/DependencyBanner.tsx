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
      <div className="rounded-xl border border-amber-700/45 bg-[#BCB7AB] p-4 shadow-lg">
        <div className="flex flex-wrap items-start justify-between gap-4">
          <div className="flex min-w-0 flex-1 items-start gap-3">
            <div className="mt-0.5 shrink-0 rounded-lg border border-amber-700/45 bg-amber-500/20 p-2 text-amber-900">
              <AlertTriangle className="h-5 w-5" />
            </div>
            <div className="min-w-0 flex-1">
              <h3 className="text-sm font-semibold text-[#1F1D1A]">
                System Dependency Required:{" "}
                <span className="font-mono text-amber-900">
                  {missing.join(" & ")}
                </span>{" "}
                not detected in PATH
              </h3>
              <p className="mt-1 text-xs text-[#524D46]">
                Loader №9 uses system-installed binaries for maximum speed and
                up-to-date extractor support. Install via terminal, then click{" "}
                <strong className="text-[#1F1D1A]">Re-check</strong> (restart
                the app if PATH was updated):
              </p>
              <div className="mt-2.5 flex flex-wrap items-center gap-2">
                <div className="flex min-w-0 max-w-full items-center gap-2 overflow-x-auto rounded-lg border border-[#8F8A7E] bg-[#AEA99D] px-3 py-1.5 font-mono text-xs text-[#6E4641]">
                  <Terminal className="h-3.5 w-3.5 shrink-0 text-[#524D46]" />
                  <span className="break-all">{installCmd}</span>
                </div>
                <button
                  type="button"
                  onClick={handleCopy}
                  className="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[#8F8A7E] bg-[#C9C4B8] px-2.5 py-1.5 text-xs font-medium text-[#1F1D1A] transition hover:border-[#926761] hover:text-[#6E4641]"
                >
                  {copied ? (
                    <>
                      <Check className="h-3.5 w-3.5 text-[#6E4641]" />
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
                  className="inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-[#926761] px-3 py-1.5 text-xs font-bold text-[#F7F4EE] transition hover:bg-[#7D5651] disabled:opacity-50"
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
              className="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[#926761]/50 bg-[#926761]/15 px-3 py-1.5 text-xs font-semibold text-[#6E4641] transition hover:bg-[#926761]/25 disabled:opacity-50"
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
