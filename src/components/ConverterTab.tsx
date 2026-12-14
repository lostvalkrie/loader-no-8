import React, { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import {
  Check,
  FileAudio,
  FileImage,
  FileVideo,
  FolderOpen,
  Loader2,
  Plus,
  RefreshCw,
  Sliders,
  Square,
  Trash2,
  UploadCloud,
  X,
} from "lucide-react";
import {
  cancelConversion,
  formatBytes,
  openFolder,
  pickLocalMediaFiles,
  probeLocalFiles,
  startConversion,
} from "../api/tauri";
import { recordSavedFilesStats } from "../stats";
import {
  CONVERTER_TARGETS,
  QUALITY_PRESETS,
  type ConvertProgressEvent,
  type LocalMediaFile,
} from "../types";

interface QueuedConverterItem extends LocalMediaFile {
  status: "queued" | "converting" | "done" | "cancelled" | "error";
  percent: number;
  speed: string;
  eta: string;
  outputPath: string | null;
  outputSizeBytes: number | null;
  errorMessage: string | null;
}

interface ConverterTabProps {
  outputDir: string;
  isActiveTab: boolean;
  onConvertingChange: (active: boolean) => void;
}

export const ConverterTab: React.FC<ConverterTabProps> = ({
  outputDir,
  isActiveTab,
  onConvertingChange,
}) => {
  const [files, setFiles] = useState<QueuedConverterItem[]>([]);
  const [isProbing, setIsProbing] = useState(false);
  const [isDragOver, setIsDragOver] = useState(false);

  const [targetCategory, setTargetCategory] = useState<
    "video" | "audio" | "image"
  >("video");
  const [targetFormat, setTargetFormat] = useState<string>("mp4_h264");
  const [qualityPreset, setQualityPreset] = useState<
    "original" | "high" | "medium" | "compact"
  >("high");

  const [isConverting, setIsConverting] = useState(false);
  const [batchPercent, setBatchPercent] = useState(0);
  const [batchError, setBatchError] = useState<string | null>(null);

  const activeTabRef = useRef(isActiveTab);
  activeTabRef.current = isActiveTab;
  const activeBatchIdRef = useRef<string | null>(null);

  useEffect(() => {
    onConvertingChange(isConverting);
  }, [isConverting, onConvertingChange]);

  const addFilePaths = async (rawPaths: string[]) => {
    if (!rawPaths.length) return;
    setIsProbing(true);
    setBatchError(null);
    try {
      const probed = await probeLocalFiles(rawPaths);
      setFiles((prev) => {
        const existingPaths = new Set(prev.map((f) => f.path));
        const fresh: QueuedConverterItem[] = probed
          .filter((p) => !existingPaths.has(p.path))
          .map((p) => ({
            ...p,
            status: "queued",
            percent: 0,
            speed: "--",
            eta: "--:--",
            outputPath: null,
            outputSizeBytes: null,
            errorMessage: null,
          }));
        return [...prev, ...fresh];
      });
    } catch (err) {
      setBatchError(typeof err === "string" ? err : String(err));
    } finally {
      setIsProbing(false);
    }
  };

  // Native Tauri v2 Drag-and-Drop listener
  useEffect(() => {
    let unlistenFn: (() => void) | null = null;

    getCurrentWebview()
      .onDragDropEvent((event) => {
        if (!activeTabRef.current) return;

        if (event.payload.type === "enter" || event.payload.type === "over") {
          setIsDragOver(true);
        } else if (event.payload.type === "leave") {
          setIsDragOver(false);
        } else if (event.payload.type === "drop") {
          setIsDragOver(false);
          if (event.payload.paths && event.payload.paths.length > 0) {
            addFilePaths(event.payload.paths);
          }
        }
      })
      .then((unlisten) => {
        unlistenFn = unlisten;
      })
      .catch(() => {
        // Fallback when previewed outside Tauri webview
      });

    return () => {
      if (unlistenFn) unlistenFn();
    };
  }, []);

  // Listen to real-time convert-progress events from Rust
  useEffect(() => {
    const unlistenPromise = listen<ConvertProgressEvent>(
      "convert-progress",
      (event) => {
        const p = event.payload;
        if (activeBatchIdRef.current && p.batchId !== activeBatchIdRef.current) {
          return;
        }
        setBatchPercent(p.overallPercent);

        if (p.fileId !== "all") {
          setFiles((prev) =>
            prev.map((item) => {
              if (item.id !== p.fileId) return item;
              if (p.status === "starting" || p.status === "converting") {
                return {
                  ...item,
                  status: "converting",
                  percent: p.percent,
                  speed: p.speed,
                  eta: p.eta,
                  errorMessage: null,
                };
              }
              if (p.status === "file_completed") {
                return {
                  ...item,
                  status: "done",
                  percent: 100,
                  speed: p.speed,
                  eta: "00:00",
                  outputPath: p.outputPath,
                  outputSizeBytes: p.outputSizeBytes,
                };
              }
              if (p.status === "cancelled") {
                return {
                  ...item,
                  status: "cancelled",
                };
              }
              if (p.status === "error") {
                return {
                  ...item,
                  status: "error",
                  errorMessage: p.message,
                };
              }
              return item;
            })
          );
        }
      }
    );

    return () => {
      unlistenPromise.then((unlisten) => unlisten());
    };
  }, []);

  const handleBrowse = async () => {
    const picked = await pickLocalMediaFiles();
    if (picked.length > 0) {
      await addFilePaths(picked);
    }
  };

  const handleSelectCategory = (cat: "video" | "audio" | "image") => {
    setTargetCategory(cat);
    const firstInCat = CONVERTER_TARGETS.find((t) => t.category === cat);
    if (firstInCat) {
      setTargetFormat(firstInCat.id);
    }
  };

  const handleRemoveFile = (id: string) => {
    setFiles((prev) => prev.filter((f) => f.id !== id));
  };

  const handleClearCompleted = () => {
    setFiles((prev) => prev.filter((f) => f.status !== "done"));
  };

  const handleStartBatch = async () => {
    if (files.length === 0 || isConverting) return;

    const batchId = crypto.randomUUID();
    activeBatchIdRef.current = batchId;
    setBatchError(null);
    setIsConverting(true);
    setBatchPercent(0);

    // Reset statuses for conversion run
    setFiles((prev) =>
      prev.map((f) => ({
        ...f,
        status: "queued",
        percent: 0,
        speed: "--",
        eta: "--:--",
        errorMessage: null,
      }))
    );

    try {
      const result = await startConversion({
        batchId,
        files: files.map((f) => ({
          id: f.id,
          path: f.path,
          name: f.name,
          mediaKind: f.mediaKind,
          durationSecs: f.durationSecs,
        })),
        targetFormat,
        qualityPreset,
        outputDir,
      });

      if (result.savedFiles.length > 0) {
        recordSavedFilesStats(result.savedFiles, "convert");
      }
      if (result.errors.length > 0) {
        setBatchError(result.errors.join(" | "));
      }
    } catch (err) {
      setBatchError(typeof err === "string" ? err : String(err));
    } finally {
      setIsConverting(false);
      activeBatchIdRef.current = null;
    }
  };

  const handleCancelBatch = async () => {
    try {
      await cancelConversion();
    } catch {
      // ignore
    }
  };

  const visibleTargets = CONVERTER_TARGETS.filter(
    (t) => t.category === targetCategory
  );
  const selectedTargetObj = CONVERTER_TARGETS.find(
    (t) => t.id === targetFormat
  );
  const completedCount = files.filter((f) => f.status === "done").length;

  const renderMediaIcon = (kind: string) => {
    if (kind === "audio") {
      return <FileAudio className="h-4 w-4 text-[#00F0B5]" />;
    }
    if (kind === "image") {
      return <FileImage className="h-4 w-4 text-[#00F0B5]" />;
    }
    return <FileVideo className="h-4 w-4 text-[#00F0B5]" />;
  };

  return (
    <div className="space-y-4">
      {/* 1. Drag & Drop Zone */}
      <section
        onClick={handleBrowse}
        onDragOver={(e) => {
          e.preventDefault();
          setIsDragOver(true);
        }}
        onDragLeave={() => setIsDragOver(false)}
        onDrop={(e) => {
          e.preventDefault();
          setIsDragOver(false);
        }}
        className={`group relative cursor-pointer rounded-xl border-2 border-dashed p-7 text-center transition-all duration-150 ${
          isDragOver
            ? "kaiju-pill-active border-[#00F0B5]"
            : "border-[#2A303C] bg-[#1A1E24] hover:border-[#00F0B5]/70 hover:bg-[#1A1E24]/90"
        }`}
      >
        <div className="mx-auto flex max-w-md flex-col items-center">
          <div
            className={`mb-3 flex h-12 w-12 items-center justify-center rounded-xl border transition ${
              isDragOver
                ? "border-[#00F0B5] bg-[#00F0B5]/20 text-[#00F0B5]"
                : "border-[#2A303C] bg-[#222730] text-[#00F0B5] group-hover:border-[#00F0B5]"
            }`}
          >
            {isProbing ? (
              <Loader2 className="h-6 w-6 animate-spin" />
            ) : (
              <UploadCloud className="h-6 w-6" />
            )}
          </div>
          <p className="text-sm font-bold text-[#F1F5F9]">
            {isDragOver
              ? "Release to Queue Media Files"
              : "Drop Local Video, Audio, or Image Files Here"}
          </p>
          <p className="mt-1 text-xs text-[#94A3B8]">
            Or click anywhere in this zone to browse files via native dialog
          </p>
          <div className="mt-3 inline-flex items-center gap-1.5 rounded-lg border border-[#2A303C] bg-[#222730] px-3 py-1.5 text-xs font-semibold text-[#F1F5F9] transition group-hover:border-[#00F0B5] group-hover:text-[#00F0B5]">
            <Plus className="h-3.5 w-3.5 text-[#00F0B5]" />
            <span>Add Files to Queue</span>
          </div>
        </div>
      </section>

      {/* 2. Target Format & Quality Presets */}
      <section className="rounded-xl border border-[#2A303C] bg-[#1A1E24] p-4">
        <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <Sliders className="h-4 w-4 text-[#00F0B5]" />
            <h3 className="text-xs font-semibold uppercase tracking-wider text-[#F1F5F9]">
              Target Format &amp; Compression Preset
            </h3>
          </div>

          {/* Category Switcher */}
          <div className="flex flex-wrap items-center rounded-lg border border-[#2A303C] bg-[#121417] p-0.5">
            {(["video", "audio", "image"] as const).map((cat) => (
              <button
                key={cat}
                type="button"
                onClick={() => handleSelectCategory(cat)}
                className={`cursor-pointer rounded-md px-3 py-1 text-xs font-semibold capitalize transition ${
                  targetCategory === cat
                    ? "bg-[#00F0B5]/20 text-[#00F0B5]"
                    : "text-[#94A3B8] hover:text-[#F1F5F9]"
                }`}
              >
                {cat} Targets
              </button>
            ))}
          </div>
        </div>

        {/* Target Format Pills */}
        <div className="grid grid-cols-[repeat(auto-fill,minmax(165px,1fr))] gap-2">
          {visibleTargets.map((preset) => {
            const active = targetFormat === preset.id;
            return (
              <button
                key={preset.id}
                type="button"
                onClick={() => setTargetFormat(preset.id)}
                className={`flex cursor-pointer flex-col justify-between rounded-lg border px-3 py-2.5 text-left transition-all duration-150 ${
                  active
                    ? "kaiju-pill-active text-[#F1F5F9]"
                    : "border-[#2A303C] bg-[#222730] text-[#94A3B8] hover:border-[#00F0B5]/65 hover:text-[#F1F5F9]"
                }`}
              >
                <div className="flex items-center justify-between gap-1">
                  <span
                    className={`font-mono text-xs font-bold ${
                      active ? "text-[#00F0B5]" : "text-[#F1F5F9]"
                    }`}
                  >
                    {preset.label}
                  </span>
                  {active && <Check className="h-3.5 w-3.5 text-[#00F0B5]" />}
                </div>
                <span className="mt-1 truncate text-[11px] text-[#94A3B8]">
                  {preset.detail}
                </span>
              </button>
            );
          })}
        </div>

        {/* Quality / Compression Selector */}
        <div className="mt-4 border-t border-[#2A303C] pt-3.5">
          <div className="mb-2 text-[11px] font-semibold uppercase tracking-wider text-[#94A3B8]">
            Quality / Compression Profile
          </div>
          <div className="grid grid-cols-1 gap-2 sm:grid-cols-2 lg:grid-cols-4">
            {QUALITY_PRESETS.map((q) => {
              const active = qualityPreset === q.id;
              return (
                <button
                  key={q.id}
                  type="button"
                  onClick={() => setQualityPreset(q.id)}
                  className={`cursor-pointer rounded-lg border px-3 py-2 text-left transition ${
                    active
                      ? "kaiju-pill-active text-[#F1F5F9]"
                      : "border-[#2A303C] bg-[#222730] text-[#94A3B8] hover:border-[#00F0B5]/65 hover:text-[#F1F5F9]"
                  }`}
                >
                  <div
                    className={`text-xs font-bold ${
                      active ? "text-[#00F0B5]" : "text-[#F1F5F9]"
                    }`}
                  >
                    {q.label}
                  </div>
                  <div className="font-mono text-[10px] text-[#94A3B8]">
                    {q.hint}
                  </div>
                </button>
              );
            })}
          </div>
        </div>
      </section>

      {/* 3. Queued Files & Batch Action Panel */}
      <section className="rounded-xl border border-[#2A303C] bg-[#1A1E24] p-4">
        <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <h3 className="text-xs font-semibold uppercase tracking-wider text-[#F1F5F9]">
              Conversion Queue
            </h3>
            <span className="rounded-full border border-[#2A303C] bg-[#222730] px-2 py-0.5 font-mono text-[11px] text-[#00F0B5]">
              {files.length} file{files.length === 1 ? "" : "s"}
            </span>
            {completedCount > 0 && (
              <span className="font-mono text-[11px] text-[#94A3B8]">
                ({completedCount} done)
              </span>
            )}
          </div>

          <div className="flex flex-wrap items-center gap-2">
            {completedCount > 0 && !isConverting && (
              <button
                type="button"
                onClick={handleClearCompleted}
                className="cursor-pointer rounded-md border border-[#2A303C] bg-[#222730] px-2.5 py-1.5 text-xs text-[#94A3B8] transition hover:border-[#00F0B5] hover:text-[#F1F5F9]"
              >
                Clear Completed
              </button>
            )}
            {files.length > 0 && !isConverting && (
              <button
                type="button"
                onClick={() => setFiles([])}
                className="inline-flex cursor-pointer items-center gap-1 rounded-md border border-[#2A303C] bg-[#222730] px-2.5 py-1.5 text-xs text-[#94A3B8] transition hover:border-rose-500/50 hover:text-rose-300"
              >
                <Trash2 className="h-3.5 w-3.5" />
                <span>Clear All</span>
              </button>
            )}
            <button
              type="button"
              onClick={() => openFolder(outputDir)}
              className="inline-flex cursor-pointer items-center gap-1.5 rounded-md border border-[#2A303C] bg-[#222730] px-3 py-1.5 text-xs font-medium text-[#00F0B5] transition hover:border-[#00F0B5]"
            >
              <FolderOpen className="h-3.5 w-3.5" />
              <span>Open Folder</span>
            </button>

            {isConverting ? (
              <button
                type="button"
                onClick={handleCancelBatch}
                className="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-rose-500/60 bg-rose-500/15 px-4 py-1.5 text-xs font-bold text-rose-300 transition hover:bg-rose-500/25"
              >
                <Square className="h-3.5 w-3.5 fill-current" />
                <span>Stop Batch</span>
              </button>
            ) : (
              <button
                type="button"
                onClick={handleStartBatch}
                disabled={files.length === 0}
                className="inline-flex cursor-pointer items-center gap-2 rounded-lg bg-[#00F0B5] px-4 py-1.5 text-xs font-extrabold uppercase tracking-wider text-[#121417] shadow-[0_0_18px_rgba(0,240,181,0.28)] transition hover:bg-[#06BF9A] disabled:cursor-not-allowed disabled:opacity-40 disabled:shadow-none"
              >
                <RefreshCw className="h-3.5 w-3.5 stroke-[2.5]" />
                <span>
                  Convert All → {selectedTargetObj?.label ?? "Target"}
                </span>
              </button>
            )}
          </div>
        </div>

        {/* Overall Batch Progress Bar */}
        {isConverting && (
          <div className="mb-3 rounded-lg border border-[#00F0B5]/35 bg-[#121417] p-3">
            <div className="mb-1.5 flex items-center justify-between text-xs">
              <span className="font-medium text-[#F1F5F9]">
                Batch FFmpeg Pipeline Active
              </span>
              <span className="font-mono font-bold text-[#00F0B5]">
                {batchPercent.toFixed(1)}%
              </span>
            </div>
            <div className="h-2 w-full overflow-hidden rounded-full bg-[#222730]">
              <div
                className="kaiju-progress-glow h-full rounded-full bg-linear-to-r from-[#06BF9A] to-[#00F0B5] transition-all duration-200"
                style={{
                  width: `${Math.min(100, Math.max(0, batchPercent))}%`,
                }}
              />
            </div>
          </div>
        )}

        {batchError && (
          <div className="mb-3 rounded-lg border border-rose-500/40 bg-rose-500/10 px-3 py-2 text-xs text-rose-300">
            {batchError}
          </div>
        )}

        {files.length === 0 ? (
          <div className="rounded-lg border border-[#2A303C] bg-[#121417] py-8 text-center text-xs text-[#94A3B8]">
            No local files queued yet. Drag media files into the dropzone above
            or click <strong className="text-[#F1F5F9]">Add Files</strong>.
          </div>
        ) : (
          <div className="divide-y divide-[#2A303C] rounded-lg border border-[#2A303C] bg-[#121417]">
            {files.map((item) => (
              <div key={item.id} className="px-3.5 py-3">
                <div className="flex flex-wrap items-center justify-between gap-3">
                  {/* File Metadata */}
                  <div className="flex min-w-0 flex-1 items-center gap-3">
                    <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border border-[#2A303C] bg-[#1A1E24]">
                      {renderMediaIcon(item.mediaKind)}
                    </div>
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-2">
                        <span
                          title={item.path}
                          className="truncate text-xs font-semibold text-[#F1F5F9]"
                        >
                          {item.name}
                        </span>
                        <span className="shrink-0 rounded border border-[#2A303C] bg-[#222730] px-1.5 py-0.5 font-mono text-[10px] font-bold text-[#94A3B8]">
                          {item.extension}
                        </span>
                      </div>
                      <div className="mt-0.5 flex flex-wrap items-center gap-x-3 gap-y-0.5 font-mono text-[11px] text-[#94A3B8]">
                        <span>{item.durationFormatted}</span>
                        <span>·</span>
                        <span>{formatBytes(item.sizeBytes)}</span>
                        {item.dimensions && (
                          <>
                            <span>·</span>
                            <span>{item.dimensions}</span>
                          </>
                        )}
                        {item.codecSummary && (
                          <>
                            <span>·</span>
                            <span>{item.codecSummary}</span>
                          </>
                        )}
                        {item.outputSizeBytes !== null && (
                          <>
                            <span>→</span>
                            <span className="text-[#00F0B5]">
                              {formatBytes(item.outputSizeBytes)}
                            </span>
                          </>
                        )}
                      </div>
                    </div>
                  </div>

                  {/* Status Badge & Controls */}
                  <div className="flex shrink-0 items-center gap-2">
                    {item.status === "queued" && (
                      <span className="rounded-full border border-[#2A303C] bg-[#222730] px-2.5 py-0.5 font-mono text-[11px] text-[#94A3B8]">
                        Queued
                      </span>
                    )}
                    {item.status === "converting" && (
                      <span className="inline-flex items-center gap-1.5 rounded-full border border-[#00F0B5]/50 bg-[#00F0B5]/15 px-2.5 py-0.5 font-mono text-[11px] font-semibold text-[#00F0B5]">
                        <Loader2 className="h-3 w-3 animate-spin" />
                        {item.percent.toFixed(0)}%{" "}
                        {item.speed !== "--" ? `· ${item.speed}` : ""}
                      </span>
                    )}
                    {item.status === "done" && (
                      <span className="inline-flex items-center gap-1 rounded-full border border-[#00F0B5]/50 bg-[#00F0B5]/15 px-2.5 py-0.5 font-mono text-[11px] font-bold text-[#00F0B5]">
                        <Check className="h-3 w-3 stroke-3" />
                        Done
                      </span>
                    )}
                    {item.status === "cancelled" && (
                      <span className="rounded-full border border-amber-500/40 bg-amber-500/10 px-2.5 py-0.5 font-mono text-[11px] text-amber-300">
                        Cancelled
                      </span>
                    )}
                    {item.status === "error" && (
                      <span
                        title={item.errorMessage ?? "Conversion error"}
                        className="rounded-full border border-rose-500/50 bg-rose-500/15 px-2.5 py-0.5 font-mono text-[11px] font-semibold text-rose-300"
                      >
                        Error
                      </span>
                    )}

                    {item.outputPath && (
                      <button
                        type="button"
                        onClick={() => openFolder(item.outputPath!)}
                        title="Open output folder"
                        className="cursor-pointer rounded border border-[#2A303C] bg-[#222730] p-1.5 text-[#00F0B5] transition hover:border-[#00F0B5]"
                      >
                        <FolderOpen className="h-3.5 w-3.5" />
                      </button>
                    )}

                    {!isConverting && (
                      <button
                        type="button"
                        onClick={() => handleRemoveFile(item.id)}
                        title="Remove from queue"
                        className="cursor-pointer rounded border border-[#2A303C] bg-[#222730] p-1.5 text-[#94A3B8] transition hover:border-rose-500/50 hover:text-rose-300"
                      >
                        <X className="h-3.5 w-3.5" />
                      </button>
                    )}
                  </div>
                </div>

                {/* Per-item Progress Bar */}
                {item.status === "converting" && (
                  <div className="mt-2 h-1.5 w-full overflow-hidden rounded-full bg-[#222730]">
                    <div
                      className="h-full rounded-full bg-[#00F0B5] transition-all duration-200"
                      style={{
                        width: `${Math.min(100, Math.max(2, item.percent))}%`,
                      }}
                    />
                  </div>
                )}

                {item.status === "error" && item.errorMessage && (
                  <p className="mt-1.5 text-[11px] text-rose-300">
                    {item.errorMessage}
                  </p>
                )}
              </div>
            ))}
          </div>
        )}
      </section>
    </div>
  );
};
