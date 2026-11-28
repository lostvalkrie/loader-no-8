import React, { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  Check,
  ChevronDown,
  ClipboardPaste,
  Clock,
  Download,
  ExternalLink,
  Film,
  FolderOpen,
  Globe,
  Image as ImageIcon,
  Layers,
  Loader2,
  Music,
  Search,
  Sparkles,
  Square,
  Trash2,
  User,
  X,
} from "lucide-react";
import {
  cancelDownload,
  fetchUrlMetadata,
  formatBytes,
  formatViewCount,
  isValidMediaUrl,
  openFolder,
  startDownload,
} from "../api/tauri";
import {
  DEFAULT_RESOLUTIONS,
  DOWNLOAD_FORMATS,
  SUPPORTED_SOURCES,
  type DownloadProgressEvent,
  type MediaMetadata,
  type SavedFileRecord,
} from "../types";

interface DownloaderTabProps {
  outputDir: string;
  onDownloadingChange: (active: boolean) => void;
}

export const DownloaderTab: React.FC<DownloaderTabProps> = ({
  outputDir,
  onDownloadingChange,
}) => {
  const [url, setUrl] = useState("");
  const [isFetchingMeta, setIsFetchingMeta] = useState(false);
  const [metaError, setMetaError] = useState<string | null>(null);
  const [metadata, setMetadata] = useState<MediaMetadata | null>(null);

  const [selectedResolution, setSelectedResolution] = useState<string>("best");
  const [selectedFormats, setSelectedFormats] = useState<string[]>(["mp4"]);

  const [sourcesOpen, setSourcesOpen] = useState(false);
  const [resOpen, setResOpen] = useState(false);

  const [isDownloading, setIsDownloading] = useState(false);
  const [progress, setProgress] = useState<DownloadProgressEvent | null>(null);
  const [downloadError, setDownloadError] = useState<string | null>(null);
  const [completedFiles, setCompletedFiles] = useState<SavedFileRecord[]>([]);

  const lastFetchedUrlRef = useRef<string>("");
  const activeJobIdRef = useRef<string | null>(null);
  const sourcesMenuRef = useRef<HTMLDivElement | null>(null);
  const resMenuRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    onDownloadingChange(isDownloading);
  }, [isDownloading, onDownloadingChange]);

  useEffect(() => {
    if (!sourcesOpen && !resOpen) return;

    const handlePointerDown = (event: MouseEvent) => {
      const target = event.target as Node;
      if (
        sourcesOpen &&
        sourcesMenuRef.current &&
        !sourcesMenuRef.current.contains(target)
      ) {
        setSourcesOpen(false);
      }
      if (
        resOpen &&
        resMenuRef.current &&
        !resMenuRef.current.contains(target)
      ) {
        setResOpen(false);
      }
    };

    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        setSourcesOpen(false);
        setResOpen(false);
      }
    };

    document.addEventListener("mousedown", handlePointerDown);
    document.addEventListener("keydown", handleKeyDown);
    return () => {
      document.removeEventListener("mousedown", handlePointerDown);
      document.removeEventListener("keydown", handleKeyDown);
    };
  }, [sourcesOpen, resOpen]);

  // Listen to real-time download-progress events from Rust
  useEffect(() => {
    const unlistenPromise = listen<DownloadProgressEvent>(
      "download-progress",
      (event) => {
        const payload = event.payload;
        if (
          activeJobIdRef.current &&
          payload.jobId !== activeJobIdRef.current
        ) {
          return;
        }
        setProgress(payload);
      },
    );
    return () => {
      unlistenPromise.then((unlisten) => unlisten());
    };
  }, []);

  const triggerMetadataFetch = async (targetUrl: string, force = false) => {
    const trimmed = targetUrl.trim();
    if (!isValidMediaUrl(trimmed)) {
      if (force) {
        setMetaError("Enter a valid http:// or https:// media URL.");
      }
      return;
    }
    if (!force && lastFetchedUrlRef.current === trimmed) {
      return;
    }

    lastFetchedUrlRef.current = trimmed;
    setIsFetchingMeta(true);
    setMetaError(null);

    try {
      const info = await fetchUrlMetadata(trimmed);
      setMetadata(info);
      setResOpen(false);
      if (!info.resolutions.some((r) => r.id === selectedResolution)) {
        setSelectedResolution("best");
      }
    } catch (err) {
      setMetaError(typeof err === "string" ? err : String(err));
    } finally {
      setIsFetchingMeta(false);
    }
  };

  // Auto-fetch metadata when user types/pastes a valid URL
  useEffect(() => {
    const trimmed = url.trim();
    if (!isValidMediaUrl(trimmed) || trimmed === lastFetchedUrlRef.current) {
      return;
    }
    const timer = window.setTimeout(() => {
      triggerMetadataFetch(trimmed, false);
    }, 550);
    return () => window.clearTimeout(timer);
  }, [url]);

  const handlePaste = async () => {
    try {
      const clipText = await navigator.clipboard.readText();
      if (clipText && clipText.trim()) {
        const cleaned = clipText.trim();
        setUrl(cleaned);
        if (isValidMediaUrl(cleaned)) {
          triggerMetadataFetch(cleaned, true);
        }
      }
    } catch {
      setMetaError("Clipboard access denied. Press Ctrl+V inside the URL box.");
    }
  };

  const handleClearUrl = () => {
    setUrl("");
    setMetadata(null);
    setMetaError(null);
    lastFetchedUrlRef.current = "";
  };

  const toggleFormat = (formatId: string) => {
    setSelectedFormats((prev) =>
      prev.includes(formatId)
        ? prev.filter((id) => id !== formatId)
        : [...prev, formatId],
    );
  };

  const handleStartDownload = async () => {
    const trimmed = url.trim();
    if (!isValidMediaUrl(trimmed)) {
      setDownloadError("Please paste a valid media URL before downloading.");
      return;
    }

    const imagePinMode = metadata?.durationFormatted === "IMAGE";
    if (!imagePinMode && selectedFormats.length === 0) {
      setDownloadError("Toggle ON at least one target format pill.");
      return;
    }

    const orderedFormats = DOWNLOAD_FORMATS.filter((f) =>
      selectedFormats.includes(f.id),
    ).map((f) => f.id);
    const dispatchFormats =
      orderedFormats.length > 0 ? orderedFormats : ["original"];
    const firstFormatId = imagePinMode ? "image" : dispatchFormats[0];
    const firstFormatLabel = imagePinMode
      ? "IMAGE"
      : dispatchFormats[0].toUpperCase();

    const jobId = crypto.randomUUID();
    activeJobIdRef.current = jobId;
    setDownloadError(null);
    setIsDownloading(true);
    setProgress({
      jobId,
      formatId: firstFormatId,
      formatLabel: firstFormatLabel,
      formatIndex: 1,
      totalFormats: dispatchFormats.length,
      percent: 0,
      overallPercent: 0,
      speed: "--",
      eta: "--:--",
      downloadedBytes: null,
      totalBytes: null,
      status: "starting",
      message: imagePinMode
        ? "Fetching Pinterest image..."
        : "Dispatching yt-dlp extraction...",
      outputPath: null,
    });

    try {
      const res = await startDownload({
        jobId,
        url: trimmed,
        title: metadata?.title ?? null,
        resolution: selectedResolution,
        formats: dispatchFormats,
        outputDir,
      });

      if (res.savedFiles.length > 0) {
        setCompletedFiles((prev) => [...res.savedFiles, ...prev]);
      }
      if (res.errors.length > 0) {
        setDownloadError(res.errors.join(" | "));
      }
    } catch (err) {
      setDownloadError(typeof err === "string" ? err : String(err));
    } finally {
      setIsDownloading(false);
      activeJobIdRef.current = null;
    }
  };

  const handleCancelDownload = async () => {
    try {
      await cancelDownload();
    } catch {
      // ignore
    }
  };

  const resolutionList = metadata?.resolutions ?? DEFAULT_RESOLUTIONS;
  const selectedResolutionOption =
    DEFAULT_RESOLUTIONS.find((r) => r.id === selectedResolution) ??
    DEFAULT_RESOLUTIONS[0];
  const isImagePin = metadata?.durationFormatted === "IMAGE";
  const videoFormats = DOWNLOAD_FORMATS.filter((f) => f.category === "video");
  const audioFormats = DOWNLOAD_FORMATS.filter((f) => f.category === "audio");
  const hasVideoFormatSelected = selectedFormats.some((id) =>
    videoFormats.some((vf) => vf.id === id),
  );

  return (
    <div className="space-y-4">
      {/* 1. URL Input Card */}
      <section className="rounded-xl border border-[#2A303C] bg-[#1A1E24] p-4 transition-colors hover:border-[#2A303C]">
        <div className="mb-2.5 flex items-center justify-between gap-2">
          <label
            htmlFor="media-url-input"
            className="text-xs font-semibold uppercase tracking-wider text-[#94A3B8]"
          >
            Target Stream URL
          </label>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <div className="relative min-w-0 flex-1 basis-64">
            <Globe className="pointer-events-none absolute top-1/2 left-3.5 h-4 w-4 -translate-y-1/2 text-[#94A3B8]" />
            <input
              id="media-url-input"
              type="url"
              value={url}
              onChange={(e) => setUrl(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  triggerMetadataFetch(url, true);
                }
              }}
              placeholder="https://www.youtube.com/watch?v=... or Pinterest / TikTok / IG link"
              className="w-full rounded-lg border border-[#2A303C] bg-[#222730] py-2.5 pr-9 pl-10 text-sm text-[#F1F5F9] placeholder-[#94A3B8]/60 outline-none transition focus:border-[#00F0B5] focus:ring-2 focus:ring-[#00F0B5]/20"
            />
            {url && (
              <button
                type="button"
                onClick={handleClearUrl}
                title="Clear URL"
                className="absolute top-1/2 right-2.5 -translate-y-1/2 cursor-pointer rounded p-1 text-[#94A3B8] transition hover:bg-[#2A303C] hover:text-[#F1F5F9]"
              >
                <X className="h-3.5 w-3.5" />
              </button>
            )}
          </div>

          <button
            type="button"
            onClick={handlePaste}
            className="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[#2A303C] bg-[#222730] px-3.5 py-2.5 text-xs font-semibold text-[#F1F5F9] transition hover:border-[#00F0B5] hover:text-[#00F0B5]"
          >
            <ClipboardPaste className="h-4 w-4 text-[#00F0B5]" />
            <span>Paste</span>
          </button>

          <button
            type="button"
            onClick={() => triggerMetadataFetch(url, true)}
            disabled={isFetchingMeta || !url.trim()}
            className="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[#2A303C] bg-[#222730] px-3.5 py-2.5 text-xs font-semibold text-[#F1F5F9] transition hover:border-[#00F0B5] hover:text-[#00F0B5] disabled:cursor-not-allowed disabled:opacity-50"
          >
            {isFetchingMeta ? (
              <Loader2 className="h-4 w-4 animate-spin text-[#00F0B5]" />
            ) : (
              <Search className="h-4 w-4 text-[#00F0B5]" />
            )}
            <span>{isFetchingMeta ? "Inspecting..." : "Fetch Info"}</span>
          </button>

          <div ref={sourcesMenuRef} className="relative">
            <button
              type="button"
              onClick={() => {
                setSourcesOpen((prev) => !prev);
                setResOpen(false);
              }}
              aria-expanded={sourcesOpen}
              aria-haspopup="true"
              className={`inline-flex cursor-pointer items-center gap-1.5 rounded-lg border px-3 py-2.5 text-xs font-semibold transition ${
                sourcesOpen
                  ? "border-[#00F0B5] bg-[#222730] text-[#00F0B5] shadow-[0_0_16px_rgba(0,240,181,0.12)]"
                  : "border-[#2A303C] bg-[#222730] text-[#F1F5F9] hover:border-[#00F0B5] hover:text-[#00F0B5]"
              }`}
            >
              <Layers className="h-4 w-4 text-[#00F0B5]" />
              <span>Sources</span>
              <ChevronDown
                className={`h-3.5 w-3.5 text-[#94A3B8] transition-transform duration-150 ${
                  sourcesOpen ? "rotate-180 text-[#00F0B5]" : ""
                }`}
              />
            </button>

            {sourcesOpen && (
              <div className="absolute top-full right-0 z-30 mt-2 w-72 rounded-xl border border-[#2A303C] bg-[#1A1E24] p-3 shadow-[0_14px_34px_rgba(0,0,0,0.6)]">
                <div className="mb-2.5 flex items-center justify-between border-b border-[#2A303C] pb-2">
                  <span className="text-[11px] font-semibold uppercase tracking-wider text-[#F1F5F9]">
                    Supported Sources
                  </span>
                  <span className="rounded border border-[#00F0B5]/35 bg-[#00F0B5]/10 px-1.5 py-0.5 font-mono text-[10px] font-semibold text-[#00F0B5]">
                    1,000+ sites
                  </span>
                </div>

                <div className="grid grid-cols-2 gap-1.5">
                  {SUPPORTED_SOURCES.map((source) => (
                    <div
                      key={source.name}
                      className="rounded-lg border border-[#2A303C]/80 bg-[#222730]/75 px-2.5 py-1.5"
                    >
                      <div className="flex items-center gap-1.5">
                        <span className="h-1.5 w-1.5 shrink-0 rounded-full bg-[#00F0B5]" />
                        <span className="truncate text-xs font-semibold text-[#F1F5F9]">
                          {source.name}
                        </span>
                      </div>
                      <div className="mt-0.5 pl-3 text-[10px] text-[#94A3B8]">
                        {source.kind}
                      </div>
                    </div>
                  ))}
                </div>

                <p className="mt-2.5 border-t border-[#2A303C] pt-2 text-[11px] leading-relaxed text-[#94A3B8]">
                  Supports Pinterest video,{" "}
                  <span className="font-mono text-[#F1F5F9]">pin.it</span> short
                  links &amp; original images, plus 1,000+ extractors via
                  yt-dlp.
                </p>
              </div>
            )}
          </div>
        </div>

        {metaError && (
          <div className="mt-3 rounded-lg border border-rose-500/40 bg-rose-500/10 px-3 py-2 text-xs text-rose-300">
            {metaError}
          </div>
        )}
      </section>

      {/* 2. Metadata Preview & Resolution Selector */}
      {(metadata || isFetchingMeta) && (
        <section className="rounded-xl border border-[#2A303C] bg-[#1A1E24] p-4">
          {isFetchingMeta && !metadata ? (
            <div className="flex items-center gap-4 py-3">
              <div className="h-24 w-44 animate-pulse rounded-lg bg-[#222730]" />
              <div className="flex-1 space-y-2.5">
                <div className="h-4 w-3/4 animate-pulse rounded bg-[#222730]" />
                <div className="h-3 w-1/3 animate-pulse rounded bg-[#222730]" />
                <div className="h-7 w-48 animate-pulse rounded bg-[#222730]" />
              </div>
            </div>
          ) : metadata ? (
            <div className="flex flex-col gap-4 sm:flex-row sm:items-center">
              {/* Thumbnail */}
              <div className="relative aspect-video w-full shrink-0 overflow-hidden rounded-lg border border-[#2A303C] bg-[#121417] sm:w-52">
                {metadata.thumbnail ? (
                  <img
                    src={metadata.thumbnail}
                    alt={metadata.title}
                    className="h-full w-full object-cover"
                    referrerPolicy="no-referrer"
                  />
                ) : (
                  <div className="flex h-full w-full items-center justify-center text-[#94A3B8]">
                    <Film className="h-8 w-8 opacity-50" />
                  </div>
                )}
                <span className="absolute right-2 bottom-2 inline-flex items-center gap-1 rounded bg-[#121417]/90 px-1.5 py-0.5 font-mono text-[11px] font-semibold text-[#00F0B5] backdrop-blur">
                  {isImagePin ? (
                    <ImageIcon className="h-3 w-3" />
                  ) : (
                    <Clock className="h-3 w-3" />
                  )}
                  {metadata.durationFormatted}
                </span>
                {metadata.extractor && (
                  <span className="absolute top-2 left-2 rounded border border-[#00F0B5]/40 bg-[#121417]/85 px-1.5 py-0.5 font-mono text-[10px] font-bold uppercase tracking-wider text-[#00F0B5]">
                    {metadata.extractor}
                  </span>
                )}
              </div>

              {/* Info & Resolution */}
              <div className="min-w-0 flex-1 space-y-2.5">
                <h2 className="line-clamp-2 text-base font-bold leading-snug text-[#F1F5F9]">
                  {metadata.title}
                </h2>
                <div className="flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-[#94A3B8]">
                  {metadata.uploader && (
                    <span className="inline-flex items-center gap-1.5 font-medium text-[#F1F5F9]/90">
                      <User className="h-3.5 w-3.5 text-[#00F0B5]" />
                      {metadata.uploader}
                    </span>
                  )}
                  {formatViewCount(metadata.viewCount) && (
                    <span className="font-mono">
                      {formatViewCount(metadata.viewCount)}
                    </span>
                  )}
                  <a
                    href={metadata.url}
                    target="_blank"
                    rel="noreferrer"
                    className="inline-flex items-center gap-1 text-[#00F0B5] hover:underline"
                  >
                    <span>Source</span>
                    <ExternalLink className="h-3 w-3" />
                  </a>
                </div>

                {/* Video Resolution Pills */}
                <div className="pt-1">
                  <div className="mb-1.5 flex flex-wrap items-center gap-2">
                    <span className="text-[11px] font-semibold uppercase tracking-wider text-[#94A3B8]">
                      {isImagePin ? "Image Quality" : "Max Video Resolution"}
                    </span>
                    {isImagePin ? (
                      <span className="font-mono text-[10px] text-[#00F0B5]">
                        (Image pin — saves original high-res image)
                      </span>
                    ) : !hasVideoFormatSelected ? (
                      <span className="font-mono text-[10px] text-[#94A3B8]">
                        (Audio-only selected — uses best audio stream)
                      </span>
                    ) : null}
                  </div>
                  <div className="flex flex-wrap gap-1.5">
                    {resolutionList.map((res) => {
                      const active = selectedResolution === res.id;
                      return (
                        <button
                          key={res.id}
                          type="button"
                          onClick={() => setSelectedResolution(res.id)}
                          className={`cursor-pointer rounded-md border px-2.5 py-1 font-mono text-xs font-medium transition ${
                            active
                              ? "kaiju-pill-active text-[#F1F5F9]"
                              : "border-[#2A303C] bg-[#222730] text-[#94A3B8] hover:border-[#00F0B5]/60 hover:text-[#F1F5F9]"
                          }`}
                        >
                          {res.label}
                          {res.fps && res.fps > 30 ? (
                            <span className="ml-1 text-[10px] text-[#00F0B5]">
                              {Math.round(res.fps)}fps
                            </span>
                          ) : null}
                        </button>
                      );
                    })}
                  </div>
                </div>
              </div>
            </div>
          ) : null}
        </section>
      )}

      {/* 3. Multi-Format Selection Matrix */}
      <section className="rounded-xl border border-[#2A303C] bg-[#1A1E24] p-4">
        <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <Sparkles className="h-4 w-4 text-[#00F0B5]" />
            <h3 className="text-xs font-semibold uppercase tracking-wider text-[#F1F5F9]">
              Multi-Format Output Selection
            </h3>
            <span className="rounded-full border border-[#00F0B5]/40 bg-[#00F0B5]/12 px-2 py-0.5 font-mono text-[11px] font-semibold text-[#00F0B5]">
              {selectedFormats.length} active
            </span>
          </div>

          <div className="flex flex-wrap items-center gap-2 text-xs">
            {!metadata && (
              <div
                ref={resMenuRef}
                className="relative mr-1 flex items-center gap-1.5"
              >
                <span className="text-[11px] font-medium text-[#94A3B8]">
                  Res:
                </span>
                <button
                  type="button"
                  onClick={() => {
                    setResOpen((prev) => !prev);
                    setSourcesOpen(false);
                  }}
                  aria-expanded={resOpen}
                  aria-haspopup="listbox"
                  className={`inline-flex cursor-pointer items-center gap-2 rounded-lg border bg-[#222730] px-2.5 py-1 font-mono text-xs font-medium transition ${
                    resOpen
                      ? "border-[#00F0B5] text-[#00F0B5] shadow-[0_0_12px_rgba(0,240,181,0.12)]"
                      : "border-[#2A303C] text-[#F1F5F9] hover:border-[#00F0B5]/70"
                  }`}
                >
                  <span>{selectedResolutionOption.label}</span>
                  <ChevronDown
                    className={`h-3.5 w-3.5 text-[#94A3B8] transition-transform duration-150 ${
                      resOpen ? "rotate-180 text-[#00F0B5]" : ""
                    }`}
                  />
                </button>

                {resOpen && (
                  <div
                    role="listbox"
                    aria-label="Default download resolution"
                    className="absolute top-full right-0 z-30 mt-1.5 min-w-44 overflow-hidden rounded-xl border border-[#2A303C] bg-[#1A1E24] p-1 shadow-[0_14px_34px_rgba(0,0,0,0.6)]"
                  >
                    {DEFAULT_RESOLUTIONS.map((r) => {
                      const active = r.id === selectedResolution;
                      return (
                        <button
                          key={r.id}
                          type="button"
                          role="option"
                          aria-selected={active}
                          onClick={() => {
                            setSelectedResolution(r.id);
                            setResOpen(false);
                          }}
                          className={`flex w-full cursor-pointer items-center justify-between gap-3 rounded-lg px-2.5 py-1.5 text-left font-mono text-xs transition ${
                            active
                              ? "bg-[#00F0B5]/12 font-semibold text-[#00F0B5]"
                              : "text-[#F1F5F9]/90 hover:bg-[#222730] hover:text-[#00F0B5]"
                          }`}
                        >
                          <span>{r.label}</span>
                          {active && (
                            <Check className="h-3.5 w-3.5 shrink-0 text-[#00F0B5]" />
                          )}
                        </button>
                      );
                    })}
                  </div>
                )}
              </div>
            )}
            <button
              type="button"
              onClick={() => setSelectedFormats(["mp4", "mp3"])}
              className="cursor-pointer rounded-md border border-[#2A303C] bg-[#222730] px-2.5 py-1 text-[11px] font-medium text-[#94A3B8] transition hover:border-[#00F0B5] hover:text-[#00F0B5]"
            >
              MP4 + MP3 Combo
            </button>
            {selectedFormats.length > 1 && (
              <button
                type="button"
                onClick={() => setSelectedFormats([selectedFormats[0]])}
                className="cursor-pointer rounded-md border border-[#2A303C] bg-[#222730] px-2.5 py-1 text-[11px] font-medium text-[#94A3B8] transition hover:border-[#00F0B5] hover:text-[#F1F5F9]"
              >
                Reset to 1
              </button>
            )}
          </div>
        </div>

        {/* Video Format Chips */}
        <div className="mb-3">
          <div className="mb-1.5 flex items-center gap-1.5 text-[11px] font-medium text-[#94A3B8]">
            <Film className="h-3.5 w-3.5 text-[#00F0B5]" />
            <span>Video Containers</span>
          </div>
          <div className="grid grid-cols-[repeat(auto-fit,minmax(190px,1fr))] gap-2">
            {videoFormats.map((fmt) => {
              const selected = selectedFormats.includes(fmt.id);
              return (
                <button
                  key={fmt.id}
                  type="button"
                  onClick={() => toggleFormat(fmt.id)}
                  className={`group flex cursor-pointer items-center justify-between rounded-lg border px-3 py-2.5 text-left transition-all duration-150 ${
                    selected
                      ? "kaiju-pill-active text-[#F1F5F9]"
                      : "border-[#2A303C] bg-[#222730] text-[#94A3B8] hover:border-[#00F0B5]/70 hover:text-[#F1F5F9]"
                  }`}
                >
                  <div className="min-w-0 pr-2">
                    <div
                      className={`font-mono text-xs font-bold ${
                        selected ? "text-[#00F0B5]" : "text-[#F1F5F9]"
                      }`}
                    >
                      {fmt.label}
                    </div>
                    <div className="truncate text-[11px] text-[#94A3B8]">
                      {fmt.sublabel}
                    </div>
                  </div>
                  <span
                    className={`flex h-4 w-4 shrink-0 items-center justify-center rounded border transition ${
                      selected
                        ? "border-[#00F0B5] bg-[#00F0B5] text-[#121417]"
                        : "border-[#2A303C] bg-[#1A1E24] group-hover:border-[#00F0B5]/60"
                    }`}
                  >
                    {selected && <Check className="h-3 w-3 stroke-3" />}
                  </span>
                </button>
              );
            })}
          </div>
        </div>

        {/* Audio Extraction Chips */}
        <div>
          <div className="mb-1.5 flex items-center gap-1.5 text-[11px] font-medium text-[#94A3B8]">
            <Music className="h-3.5 w-3.5 text-[#00F0B5]" />
            <span>Audio Extractions</span>
          </div>
          <div className="grid grid-cols-[repeat(auto-fit,minmax(180px,1fr))] gap-2">
            {audioFormats.map((fmt) => {
              const selected = selectedFormats.includes(fmt.id);
              return (
                <button
                  key={fmt.id}
                  type="button"
                  onClick={() => toggleFormat(fmt.id)}
                  className={`group flex cursor-pointer items-center justify-between rounded-lg border px-3 py-2.5 text-left transition-all duration-150 ${
                    selected
                      ? "kaiju-pill-active text-[#F1F5F9]"
                      : "border-[#2A303C] bg-[#222730] text-[#94A3B8] hover:border-[#00F0B5]/70 hover:text-[#F1F5F9]"
                  }`}
                >
                  <div className="min-w-0 pr-2">
                    <div
                      className={`font-mono text-xs font-bold ${
                        selected ? "text-[#00F0B5]" : "text-[#F1F5F9]"
                      }`}
                    >
                      {fmt.label}
                    </div>
                    <div className="truncate text-[11px] text-[#94A3B8]">
                      {fmt.sublabel}
                    </div>
                  </div>
                  <span
                    className={`flex h-4 w-4 shrink-0 items-center justify-center rounded border transition ${
                      selected
                        ? "border-[#00F0B5] bg-[#00F0B5] text-[#121417]"
                        : "border-[#2A303C] bg-[#1A1E24] group-hover:border-[#00F0B5]/60"
                    }`}
                  >
                    {selected && <Check className="h-3 w-3 stroke-3" />}
                  </span>
                </button>
              );
            })}
          </div>
        </div>

        {/* Action & Live Telemetry Bar */}
        <div className="mt-4 flex flex-wrap items-center justify-between gap-3 border-t border-[#2A303C] pt-4">
          <div className="text-xs text-[#94A3B8]">
            {isImagePin ? (
              <span>
                Target:{" "}
                <span className="font-mono font-semibold text-[#00F0B5]">
                  Original Pinterest Image
                </span>
              </span>
            ) : selectedFormats.length === 0 ? (
              <span className="text-amber-300">
                Select at least one output format above.
              </span>
            ) : (
              <span>
                Queued formats:{" "}
                <span className="font-mono font-semibold text-[#00F0B5]">
                  {DOWNLOAD_FORMATS.filter((f) =>
                    selectedFormats.includes(f.id),
                  )
                    .map((f) => f.label)
                    .join(" + ")}
                </span>
              </span>
            )}
          </div>

          <div className="flex items-center gap-2">
            {isDownloading ? (
              <button
                type="button"
                onClick={handleCancelDownload}
                className="inline-flex cursor-pointer items-center gap-2 rounded-lg border border-rose-500/60 bg-rose-500/15 px-4 py-2.5 text-xs font-bold text-rose-300 transition hover:bg-rose-500/25"
              >
                <Square className="h-3.5 w-3.5 fill-current" />
                <span>Cancel Active Job</span>
              </button>
            ) : (
              <button
                type="button"
                onClick={handleStartDownload}
                disabled={
                  !url.trim() || (!isImagePin && selectedFormats.length === 0)
                }
                className="inline-flex cursor-pointer items-center gap-2 rounded-lg bg-[#00F0B5] px-5 py-2.5 text-xs font-extrabold uppercase tracking-wider text-[#121417] shadow-[0_0_20px_rgba(0,240,181,0.3)] transition hover:bg-[#06BF9A] disabled:cursor-not-allowed disabled:opacity-40 disabled:shadow-none"
              >
                <Download className="h-4 w-4 stroke-[2.5]" />
                <span>
                  {isImagePin
                    ? "Download Image"
                    : `Download ${
                        selectedFormats.length > 1
                          ? `${selectedFormats.length} Formats`
                          : selectedFormats.length === 1
                            ? DOWNLOAD_FORMATS.find(
                                (f) => f.id === selectedFormats[0],
                              )?.label
                            : ""
                      }`}
                </span>
              </button>
            )}
          </div>
        </div>

        {downloadError && (
          <div className="mt-3 rounded-lg border border-rose-500/40 bg-rose-500/10 px-3 py-2 text-xs text-rose-300">
            {downloadError}
          </div>
        )}
      </section>

      {/* 4. Live Progress Telemetry Panel */}
      {(isDownloading ||
        (progress &&
          (progress.status === "completed" ||
            progress.status === "cancelled"))) &&
        progress && (
          <section className="rounded-xl border border-[#00F0B5]/40 bg-[#1A1E24] p-4 shadow-[0_0_24px_rgba(0,240,181,0.07)]">
            <div className="mb-2 flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                {isDownloading ? (
                  <Loader2 className="h-4 w-4 animate-spin text-[#00F0B5]" />
                ) : (
                  <Check className="h-4 w-4 text-[#00F0B5]" />
                )}
                <span className="text-xs font-bold text-[#F1F5F9]">
                  {progress.message}
                </span>
                {isDownloading && (
                  <span className="rounded border border-[#00F0B5]/40 bg-[#00F0B5]/12 px-2 py-0.5 font-mono text-[11px] font-semibold text-[#00F0B5]">
                    {progress.formatIndex}/{progress.totalFormats} ·{" "}
                    {progress.formatLabel}
                  </span>
                )}
              </div>

              <div className="flex flex-wrap items-center gap-x-4 gap-y-1 font-mono text-xs">
                {progress.downloadedBytes !== null && (
                  <span className="text-[#94A3B8]">
                    {formatBytes(progress.downloadedBytes)}
                    {progress.totalBytes
                      ? ` / ${formatBytes(progress.totalBytes)}`
                      : ""}
                  </span>
                )}
                <span className="text-[#94A3B8]">
                  SPD:{" "}
                  <strong className="text-[#F1F5F9]">{progress.speed}</strong>
                </span>
                <span className="text-[#94A3B8]">
                  ETA:{" "}
                  <strong className="text-[#F1F5F9]">{progress.eta}</strong>
                </span>
                <span className="text-sm font-bold text-[#00F0B5]">
                  {progress.overallPercent.toFixed(1)}%
                </span>
              </div>
            </div>

            <div className="h-2.5 w-full overflow-hidden rounded-full border border-[#2A303C] bg-[#121417]">
              <div
                className="kaiju-progress-glow h-full rounded-full bg-linear-to-r from-[#06BF9A] to-[#00F0B5] transition-all duration-200"
                style={{
                  width: `${Math.min(100, Math.max(0, progress.overallPercent))}%`,
                }}
              />
            </div>
          </section>
        )}

      {/* 5. Completed Downloads Queue */}
      {completedFiles.length > 0 && (
        <section className="rounded-xl border border-[#2A303C] bg-[#1A1E24] p-4">
          <div className="mb-3 flex items-center justify-between">
            <h3 className="text-xs font-semibold uppercase tracking-wider text-[#94A3B8]">
              Session Output Log ({completedFiles.length})
            </h3>
            <div className="flex items-center gap-2">
              <button
                type="button"
                onClick={() => openFolder(outputDir)}
                className="inline-flex cursor-pointer items-center gap-1.5 rounded-md border border-[#2A303C] bg-[#222730] px-2.5 py-1 text-xs font-medium text-[#00F0B5] transition hover:border-[#00F0B5]"
              >
                <FolderOpen className="h-3.5 w-3.5" />
                <span>Open Folder</span>
              </button>
              <button
                type="button"
                onClick={() => setCompletedFiles([])}
                className="inline-flex cursor-pointer items-center gap-1 rounded-md border border-[#2A303C] bg-[#222730] px-2.5 py-1 text-xs text-[#94A3B8] transition hover:border-rose-500/50 hover:text-rose-300"
              >
                <Trash2 className="h-3.5 w-3.5" />
                <span>Clear</span>
              </button>
            </div>
          </div>

          <div className="divide-y divide-[#2A303C] rounded-lg border border-[#2A303C] bg-[#121417]">
            {completedFiles.map((file, idx) => (
              <div
                key={`${file.itemId}-${idx}`}
                className="flex items-center justify-between gap-3 px-3.5 py-2.5"
              >
                <div className="flex min-w-0 items-center gap-3">
                  <span className="shrink-0 rounded border border-[#00F0B5]/40 bg-[#00F0B5]/12 px-2 py-0.5 font-mono text-[11px] font-bold text-[#00F0B5]">
                    {file.formatLabel}
                  </span>
                  <span
                    title={file.filePath}
                    className="truncate text-xs font-medium text-[#F1F5F9]"
                  >
                    {file.fileName}
                  </span>
                </div>
                <div className="flex shrink-0 items-center gap-3">
                  <span className="font-mono text-xs text-[#94A3B8]">
                    {formatBytes(file.sizeBytes)}
                  </span>
                  <button
                    type="button"
                    onClick={() => openFolder(file.filePath)}
                    title="Open containing folder"
                    className="cursor-pointer rounded border border-[#2A303C] bg-[#222730] p-1.5 text-[#94A3B8] transition hover:border-[#00F0B5] hover:text-[#00F0B5]"
                  >
                    <FolderOpen className="h-3.5 w-3.5" />
                  </button>
                </div>
              </div>
            ))}
          </div>
        </section>
      )}
    </div>
  );
};
