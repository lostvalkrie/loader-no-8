import React, { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  Bookmark,
  Check,
  ChevronDown,
  ClipboardPaste,
  Clock,
  Cookie,
  Download,
  ExternalLink,
  FileText,
  Film,
  FolderOpen,
  Globe,
  Heart,
  Image as ImageIcon,
  Layers,
  ListMusic,
  Loader2,
  Minus,
  Music,
  Plus,
  RefreshCw,
  Search,
  Sparkles,
  Square,
  Trash2,
  Tv,
  User,
  Users,
  X,
} from "lucide-react";
import {
  cancelDownload,
  detectCookieBrowsers,
  fetchUrlMetadata,
  fetchYoutubePicks,
  formatBytes,
  formatViewCount,
  isValidMediaUrl,
  openFolder,
  pickCookiesFile,
  startDownload,
} from "../api/tauri";
import { recordSavedFilesStats } from "../stats";
import {
  DEFAULT_IMAGE_TEMPLATES,
  DEFAULT_MEDIA_TEMPLATES,
  DEFAULT_RESOLUTIONS,
  DOWNLOAD_FORMATS,
  IMAGE_DOWNLOAD_FORMATS,
  SUPPORTED_SOURCES,
  type DownloadFormatChip,
  type DownloadProgressEvent,
  type DownloadTemplate,
  type MediaMetadata,
  type SavedFileRecord,
  type YoutubePickItem,
} from "../types";

const MEDIA_TEMPLATES_STORAGE_KEY = "loader8.templates.media.v1";
const IMAGE_TEMPLATES_STORAGE_KEY = "loader8.templates.image.v1";
const YT_COOKIES_STORAGE_KEY = "loader8.yt_cookies.v2";

type CookieBrowser =
  | "auto"
  | "zen"
  | "firefox"
  | "chrome"
  | "edge"
  | "brave"
  | "opera"
  | "vivaldi"
  | "chromium"
  | "";

type YoutubeFeedId = "rec" | "liked" | "watch_later" | "subs" | "mix";

const COOKIE_BROWSERS: { id: CookieBrowser; label: string }[] = [
  { id: "auto", label: "Auto" },
  { id: "zen", label: "Zen" },
  { id: "firefox", label: "Firefox" },
  { id: "chrome", label: "Chrome" },
  { id: "edge", label: "Edge" },
  { id: "brave", label: "Brave" },
  { id: "opera", label: "Opera" },
  { id: "vivaldi", label: "Vivaldi" },
  { id: "chromium", label: "Chromium" },
  { id: "", label: "No browser" },
];

const YOUTUBE_FEEDS: { id: YoutubeFeedId; label: string }[] = [
  { id: "rec", label: "Recommendations" },
  { id: "liked", label: "Liked" },
  { id: "watch_later", label: "Watch Later" },
  { id: "subs", label: "Subscriptions" },
  { id: "mix", label: "My Mix" },
];

function loadCookiePrefs(): {
  browser: CookieBrowser;
  cookiesFile: string | null;
} {
  try {
    const raw = window.localStorage.getItem(YT_COOKIES_STORAGE_KEY);
    if (!raw) return { browser: "auto", cookiesFile: null };
    const parsed = JSON.parse(raw);
    const browser =
      typeof parsed?.browser === "string" &&
      COOKIE_BROWSERS.some((b) => b.id === parsed.browser)
        ? (parsed.browser as CookieBrowser)
        : "auto";
    const cookiesFile =
      typeof parsed?.cookiesFile === "string" && parsed.cookiesFile.trim()
        ? parsed.cookiesFile
        : null;
    return { browser, cookiesFile };
  } catch {
    return { browser: "auto", cookiesFile: null };
  }
}

function loadTemplates(
  storageKey: string,
  fallback: DownloadTemplate[],
): DownloadTemplate[] {
  try {
    const raw = window.localStorage.getItem(storageKey);
    if (!raw) return fallback;
    const parsed = JSON.parse(raw);
    if (!Array.isArray(parsed)) return fallback;
    return parsed.filter(
      (t): t is DownloadTemplate =>
        Boolean(t) &&
        typeof t.id === "string" &&
        typeof t.name === "string" &&
        Array.isArray(t.formats) &&
        t.formats.length > 0,
    );
  } catch {
    return fallback;
  }
}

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
  const [selectedImageFormats, setSelectedImageFormats] = useState<string[]>([
    "img_original",
  ]);
  const [mediaTemplates, setMediaTemplates] = useState<DownloadTemplate[]>(() =>
    loadTemplates(MEDIA_TEMPLATES_STORAGE_KEY, DEFAULT_MEDIA_TEMPLATES),
  );
  const [imageTemplates, setImageTemplates] = useState<DownloadTemplate[]>(() =>
    loadTemplates(IMAGE_TEMPLATES_STORAGE_KEY, DEFAULT_IMAGE_TEMPLATES),
  );
  const [isAddingTemplate, setIsAddingTemplate] = useState(false);
  const [newTemplateName, setNewTemplateName] = useState("");

  const [sourcesOpen, setSourcesOpen] = useState(false);
  const [resOpen, setResOpen] = useState(false);
  const [tplOpen, setTplOpen] = useState(false);
  const [browserOpen, setBrowserOpen] = useState(false);

  const [ytPanelOpen, setYtPanelOpen] = useState(false);
  const [cookieBrowser, setCookieBrowser] = useState<CookieBrowser>(
    () => loadCookiePrefs().browser,
  );
  const [cookieFile, setCookieFile] = useState<string | null>(
    () => loadCookiePrefs().cookiesFile,
  );
  const [ytFeed, setYtFeed] = useState<YoutubeFeedId>("rec");
  const [ytLimit, setYtLimit] = useState<number>(5);
  const [detectedBrowsers, setDetectedBrowsers] = useState<string[]>([]);
  const [ytPicks, setYtPicks] = useState<YoutubePickItem[]>([]);
  const [selectedYtPicks, setSelectedYtPicks] = useState<YoutubePickItem[]>([]);
  const [hasFetchedPicks, setHasFetchedPicks] = useState(false);
  const [isFetchingPicks, setIsFetchingPicks] = useState(false);
  const [picksError, setPicksError] = useState<string | null>(null);

  const [isDownloading, setIsDownloading] = useState(false);
  const [progress, setProgress] = useState<DownloadProgressEvent | null>(null);
  const [downloadError, setDownloadError] = useState<string | null>(null);
  const [completedFiles, setCompletedFiles] = useState<SavedFileRecord[]>([]);

  const lastFetchedUrlRef = useRef<string>("");
  const fetchSeqRef = useRef<number>(0);
  const activeJobIdRef = useRef<string | null>(null);
  const batchInfoRef = useRef<{ index: number; total: number; title: string } | null>(null);
  const cancelRequestedRef = useRef(false);
  const picksSeqRef = useRef<number>(0);
  const limitDebounceRef = useRef<number | null>(null);
  const sourcesMenuRef = useRef<HTMLDivElement | null>(null);
  const resMenuRef = useRef<HTMLDivElement | null>(null);
  const tplMenuRef = useRef<HTMLDivElement | null>(null);
  const browserMenuRef = useRef<HTMLDivElement | null>(null);

  const isBatchMode = selectedYtPicks.length > 0;
  const isImagePin = !isBatchMode && metadata?.durationFormatted === "IMAGE";
  const selectedYtIds = new Set(selectedYtPicks.map((item) => item.id));
  const allCurrentPicksSelected =
    ytPicks.length > 0 && ytPicks.every((item) => selectedYtIds.has(item.id));

  useEffect(() => {
    onDownloadingChange(isDownloading);
  }, [isDownloading, onDownloadingChange]);

  useEffect(() => {
    try {
      window.localStorage.setItem(
        MEDIA_TEMPLATES_STORAGE_KEY,
        JSON.stringify(mediaTemplates),
      );
    } catch {}
  }, [mediaTemplates]);

  useEffect(() => {
    try {
      window.localStorage.setItem(
        IMAGE_TEMPLATES_STORAGE_KEY,
        JSON.stringify(imageTemplates),
      );
    } catch {}
  }, [imageTemplates]);

  useEffect(() => {
    detectCookieBrowsers()
      .then((list) => setDetectedBrowsers(list))
      .catch(() => {});
    return () => {
      if (limitDebounceRef.current !== null) {
        window.clearTimeout(limitDebounceRef.current);
      }
    };
  }, []);

  useEffect(() => {
    try {
      window.localStorage.setItem(
        YT_COOKIES_STORAGE_KEY,
        JSON.stringify({ browser: cookieBrowser, cookiesFile: cookieFile }),
      );
    } catch {}
  }, [cookieBrowser, cookieFile]);

  useEffect(() => {
    setIsAddingTemplate(false);
    setNewTemplateName("");
    setTplOpen(false);
  }, [isImagePin]);

  useEffect(() => {
    if (!sourcesOpen && !resOpen && !tplOpen && !browserOpen) return;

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
      if (
        tplOpen &&
        tplMenuRef.current &&
        !tplMenuRef.current.contains(target)
      ) {
        setTplOpen(false);
        setIsAddingTemplate(false);
      }
      if (
        browserOpen &&
        browserMenuRef.current &&
        !browserMenuRef.current.contains(target)
      ) {
        setBrowserOpen(false);
      }
    };

    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        setSourcesOpen(false);
        setResOpen(false);
        setTplOpen(false);
        setBrowserOpen(false);
        setIsAddingTemplate(false);
      }
    };

    document.addEventListener("mousedown", handlePointerDown);
    document.addEventListener("keydown", handleKeyDown);
    return () => {
      document.removeEventListener("mousedown", handlePointerDown);
      document.removeEventListener("keydown", handleKeyDown);
    };
  }, [sourcesOpen, resOpen, tplOpen, browserOpen]);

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
        const batch = batchInfoRef.current;
        if (batch) {
          setProgress({
            ...payload,
            overallPercent:
              ((batch.index + Math.min(100, Math.max(0, payload.overallPercent)) / 100) /
                batch.total) *
              100,
            message: `[${batch.index + 1}/${batch.total}] ${batch.title} — ${payload.message}`,
          });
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

    const seq = ++fetchSeqRef.current;
    lastFetchedUrlRef.current = trimmed;
    setIsFetchingMeta(true);
    setMetaError(null);

    try {
      const info = await fetchUrlMetadata(
        trimmed,
        cookieBrowser || null,
        cookieFile || null,
      );
      if (fetchSeqRef.current !== seq) return;
      setMetadata(info);
      setResOpen(false);
      if (!info.resolutions.some((r) => r.id === selectedResolution)) {
        setSelectedResolution("best");
      }
    } catch (err) {
      if (fetchSeqRef.current !== seq) return;
      setMetaError(typeof err === "string" ? err : String(err));
    } finally {
      if (fetchSeqRef.current === seq) {
        setIsFetchingMeta(false);
      }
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
    fetchSeqRef.current += 1;
    setUrl("");
    setMetadata(null);
    setMetaError(null);
    setIsFetchingMeta(false);
    lastFetchedUrlRef.current = "";
  };

  const loadYoutubePicks = async (
    feed: YoutubeFeedId,
    limit: number,
    browser: CookieBrowser = cookieBrowser,
    file: string | null = cookieFile,
  ) => {
    if (limitDebounceRef.current !== null) {
      window.clearTimeout(limitDebounceRef.current);
      limitDebounceRef.current = null;
    }
    if (!browser && !file) {
      setPicksError("Select a signed-in browser or load a cookies.txt file.");
      return;
    }
    const seq = ++picksSeqRef.current;
    setIsFetchingPicks(true);
    setPicksError(null);
    setHasFetchedPicks(false);
    try {
      const items = await fetchYoutubePicks({
        feed,
        cookieBrowser: browser || null,
        cookieFile: file || null,
        limit,
      });
      if (picksSeqRef.current !== seq) return;
      setYtPicks(items);
      setHasFetchedPicks(true);
    } catch (err) {
      if (picksSeqRef.current !== seq) return;
      setYtPicks([]);
      setPicksError(typeof err === "string" ? err : String(err));
    } finally {
      if (picksSeqRef.current === seq) {
        setIsFetchingPicks(false);
      }
    }
  };

  const handleLimitChange = (nextLimit: number) => {
    const clamped = Math.min(15, Math.max(1, nextLimit));
    setYtLimit(clamped);
    if (limitDebounceRef.current !== null) {
      window.clearTimeout(limitDebounceRef.current);
    }
    if (!ytPanelOpen || (!cookieBrowser && !cookieFile)) {
      return;
    }
    limitDebounceRef.current = window.setTimeout(() => {
      limitDebounceRef.current = null;
      loadYoutubePicks(ytFeed, clamped);
    }, 350);
  };

  const handlePickCookiesFile = async () => {
    try {
      const picked = await pickCookiesFile();
      if (picked) {
        setCookieFile(picked);
        setPicksError(null);
        if (ytPanelOpen) {
          loadYoutubePicks(ytFeed, ytLimit, cookieBrowser, picked);
        }
      }
    } catch (err) {
      setPicksError(typeof err === "string" ? err : String(err));
    }
  };

  const toggleYtPick = (item: YoutubePickItem) => {
    setSelectedYtPicks((prev) =>
      prev.some((p) => p.id === item.id)
        ? prev.filter((p) => p.id !== item.id)
        : [...prev, item],
    );
  };

  const toggleSelectAllCurrentPicks = () => {
    if (ytPicks.length === 0) return;
    setSelectedYtPicks((prev) => {
      const prevIds = new Set(prev.map((item) => item.id));
      if (ytPicks.every((item) => prevIds.has(item.id))) {
        const currentIds = new Set(ytPicks.map((item) => item.id));
        return prev.filter((item) => !currentIds.has(item.id));
      }
      const next = [...prev];
      for (const item of ytPicks) {
        if (!prevIds.has(item.id)) {
          next.push(item);
        }
      }
      return next;
    });
  };

  const handleSelectYtPick = (item: YoutubePickItem) => {
    setSelectedYtPicks([]);
    setUrl(item.url);
    setYtPanelOpen(false);
    triggerMetadataFetch(item.url, true);
  };

  const setActiveFormats = isImagePin
    ? setSelectedImageFormats
    : setSelectedFormats;
  const setActiveTemplates = isImagePin ? setImageTemplates : setMediaTemplates;

  const toggleActiveFormat = (formatId: string) => {
    setActiveFormats((prev) =>
      prev.includes(formatId)
        ? prev.filter((id) => id !== formatId)
        : [...prev, formatId],
    );
  };

  const resolutionList = metadata?.resolutions ?? DEFAULT_RESOLUTIONS;
  const selectedResolutionOption =
    DEFAULT_RESOLUTIONS.find((r) => r.id === selectedResolution) ??
    DEFAULT_RESOLUTIONS[0];
  const videoFormats = DOWNLOAD_FORMATS.filter((f) => f.category === "video");
  const audioFormats = DOWNLOAD_FORMATS.filter((f) => f.category === "audio");
  const hasVideoFormatSelected = selectedFormats.some((id) =>
    videoFormats.some((vf) => vf.id === id),
  );

  const activeFormats = isImagePin ? selectedImageFormats : selectedFormats;
  const activeFormatDefs = isImagePin
    ? IMAGE_DOWNLOAD_FORMATS
    : DOWNLOAD_FORMATS;
  const orderedActiveFormats = activeFormatDefs
    .filter((f) => activeFormats.includes(f.id))
    .map((f) => f.id);
  const activeTemplates = isImagePin ? imageTemplates : mediaTemplates;

  const getFormatLabel = (id: string | undefined) => {
    if (!id) return "";
    return activeFormatDefs.find((f) => f.id === id)?.label ?? id.toUpperCase();
  };

  const joinFormatLabels = (ids: string[]) =>
    ids.map(getFormatLabel).join(" + ");

  const isTemplateActive = (tpl: DownloadTemplate) =>
    tpl.formats.length === activeFormats.length &&
    tpl.formats.every((id) => activeFormats.includes(id)) &&
    (tpl.kind !== "media" ||
      !tpl.resolution ||
      tpl.resolution === selectedResolution);

  const activeMatchedTemplate =
    activeTemplates.find((tpl) => isTemplateActive(tpl)) ?? null;

  const applyTemplate = (tpl: DownloadTemplate) => {
    if (tpl.kind === "image") {
      setSelectedImageFormats(tpl.formats);
      return;
    }
    setSelectedFormats(tpl.formats);
    if (tpl.resolution) {
      setSelectedResolution(
        resolutionList.some((r) => r.id === tpl.resolution)
          ? tpl.resolution
          : "best",
      );
    }
  };

  const buildSuggestedTemplateName = () => {
    const labels = joinFormatLabels(orderedActiveFormats);
    if (!isImagePin && selectedResolution !== "best") {
      return `${labels} (${selectedResolution}p)`;
    }
    return labels || "Custom Template";
  };

  const handleSaveTemplate = () => {
    if (orderedActiveFormats.length === 0) return;
    const name = newTemplateName.trim() || buildSuggestedTemplateName();
    const created: DownloadTemplate = {
      id: crypto.randomUUID(),
      name,
      kind: isImagePin ? "image" : "media",
      formats: orderedActiveFormats,
      ...(isImagePin ? {} : { resolution: selectedResolution }),
    };

    setActiveTemplates((prev) => [...prev, created]);
    setIsAddingTemplate(false);
    setNewTemplateName("");
    setTplOpen(false);
  };

  const handleDeleteTemplate = (id: string) => {
    setActiveTemplates((prev) => prev.filter((t) => t.id !== id));
  };

  const handleRestoreDefaultTemplates = () => {
    setActiveTemplates(
      isImagePin ? DEFAULT_IMAGE_TEMPLATES : DEFAULT_MEDIA_TEMPLATES,
    );
  };

  const handleDownloadSelectedYtPicks = async () => {
    if (selectedYtPicks.length === 0) return;
    if (orderedActiveFormats.length === 0) {
      setDownloadError("Toggle ON at least one target format pill.");
      return;
    }

    const queue = [...selectedYtPicks];
    const dispatchFormats = orderedActiveFormats;
    const firstFormatId = dispatchFormats[0];
    const firstFormatLabel = getFormatLabel(firstFormatId);
    const errors: string[] = [];
    const succeededIds = new Set<string>();
    let wasCancelled = false;

    cancelRequestedRef.current = false;
    setDownloadError(null);
    setIsDownloading(true);

    try {
      for (let i = 0; i < queue.length; i++) {
        if (cancelRequestedRef.current) {
          wasCancelled = true;
          break;
        }
        const item = queue[i];
        const jobId = crypto.randomUUID();
        activeJobIdRef.current = jobId;
        batchInfoRef.current = { index: i, total: queue.length, title: item.title };
        setProgress({
          jobId,
          formatId: firstFormatId,
          formatLabel: firstFormatLabel,
          formatIndex: 1,
          totalFormats: dispatchFormats.length,
          percent: 0,
          overallPercent: (i / queue.length) * 100,
          speed: "--",
          eta: "--:--",
          downloadedBytes: null,
          totalBytes: null,
          status: "starting",
          message: `[${i + 1}/${queue.length}] ${item.title} — Starting...`,
          outputPath: null,
        });

        try {
          const res = await startDownload({
            jobId,
            url: item.url,
            title: item.title || null,
            resolution: selectedResolution,
            formats: dispatchFormats,
            outputDir,
            durationSecs: null,
            uploader: item.channel ?? null,
            isLosslessAudio: false,
            cookieBrowser: cookieBrowser || null,
            cookieFile: cookieFile || null,
          });

          if (res.savedFiles.length > 0) {
            setCompletedFiles((prev) => [...res.savedFiles, ...prev]);
            recordSavedFilesStats(res.savedFiles, "download");
          }
          if (res.cancelled || cancelRequestedRef.current) {
            wasCancelled = true;
            break;
          }
          if (res.errors.length > 0) {
            errors.push(`${item.title}: ${res.errors.join(" | ")}`);
          } else {
            succeededIds.add(item.id);
          }
        } catch (err) {
          if (cancelRequestedRef.current) {
            wasCancelled = true;
            break;
          }
          errors.push(`${item.title}: ${typeof err === "string" ? err : String(err)}`);
        }
      }

      if (succeededIds.size > 0) {
        setSelectedYtPicks((prev) => prev.filter((item) => !succeededIds.has(item.id)));
      }
      if (errors.length > 0) {
        setDownloadError(errors.join(" | "));
      }
      if (!wasCancelled) {
        setProgress((prev) =>
          prev
            ? {
                ...prev,
                overallPercent: 100,
                status: "completed",
                message:
                  errors.length > 0
                    ? `Finished ${succeededIds.size}/${queue.length} videos (${errors.length} failed)`
                    : `Downloaded ${succeededIds.size}/${queue.length} videos`,
              }
            : prev,
        );
      }
    } finally {
      batchInfoRef.current = null;
      activeJobIdRef.current = null;
      cancelRequestedRef.current = false;
      setIsDownloading(false);
    }
  };

  const handleStartDownload = async () => {
    if (isBatchMode) {
      await handleDownloadSelectedYtPicks();
      return;
    }

    const trimmed = url.trim();
    if (!isValidMediaUrl(trimmed)) {
      setDownloadError("Please paste a valid media URL before downloading.");
      return;
    }

    if (orderedActiveFormats.length === 0) {
      setDownloadError("Toggle ON at least one target format pill.");
      return;
    }

    const dispatchFormats = orderedActiveFormats;
    const firstFormatId = dispatchFormats[0];
    const firstFormatLabel = getFormatLabel(firstFormatId);

    const jobId = crypto.randomUUID();
    activeJobIdRef.current = jobId;
    batchInfoRef.current = null;
    cancelRequestedRef.current = false;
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
      message: isImagePin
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
        durationSecs: metadata?.durationSecs ?? null,
        uploader: metadata?.uploader ?? null,
        isLosslessAudio: metadata?.isLosslessAudio ?? false,
        cookieBrowser: cookieBrowser || null,
        cookieFile: cookieFile || null,
      });

      if (res.savedFiles.length > 0) {
        setCompletedFiles((prev) => [...res.savedFiles, ...prev]);
        recordSavedFilesStats(res.savedFiles, "download");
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
    cancelRequestedRef.current = true;
    try {
      await cancelDownload();
    } catch {
      // ignore
    }
  };

  const cookieFileBaseName = cookieFile
    ? cookieFile.split(/[\\/]/).pop() || cookieFile
    : null;

  const renderFormatGroup = (
    title: string,
    icon: React.ReactNode,
    formats: DownloadFormatChip[],
    gridClassName: string,
    wrapperClassName?: string,
    selectedList: string[] = activeFormats,
    onToggle: (id: string) => void = toggleActiveFormat,
  ) => (
    <div className={wrapperClassName}>
      <div className="mb-1.5 flex items-center gap-1.5 text-[11px] font-medium text-[#524D46]">
        {icon}
        <span>{title}</span>
      </div>
      <div className={gridClassName}>
        {formats.map((fmt) => {
          const selected = selectedList.includes(fmt.id);
          return (
            <button
              key={fmt.id}
              type="button"
              onClick={() => onToggle(fmt.id)}
              className={`group flex cursor-pointer items-center justify-between rounded-lg border px-3 py-2.5 text-left transition-all duration-150 ${
                selected
                  ? "kaiju-pill-active text-[#1F1D1A]"
                  : "border-[#8F8A7E] bg-[#C9C4B8] text-[#524D46] hover:border-[#926761]/70 hover:text-[#1F1D1A]"
              }`}
            >
              <div className="min-w-0 pr-2">
                <div
                  className={`font-mono text-xs font-bold ${
                    selected ? "text-[#6E4641]" : "text-[#1F1D1A]"
                  }`}
                >
                  {fmt.label}
                </div>
                <div className="truncate text-[11px] text-[#524D46]">
                  {fmt.sublabel}
                </div>
              </div>
              <span
                className={`flex h-4 w-4 shrink-0 items-center justify-center rounded border transition ${
                  selected
                    ? "border-[#926761] bg-[#926761] text-[#F7F4EE]"
                    : "border-[#8F8A7E] bg-[#BCB7AB] group-hover:border-[#926761]/60"
                }`}
              >
                {selected && <Check className="h-3 w-3 stroke-3" />}
              </span>
            </button>
          );
        })}
      </div>
    </div>
  );

  return (
    <div className="space-y-4">
      {/* 1. URL Input Card */}
      <section className="rounded-xl border border-[#8F8A7E] bg-[#BCB7AB] p-4 transition-colors hover:border-[#8F8A7E]">
        <div className="mb-2.5 flex items-center justify-between gap-2">
          <label
            htmlFor="media-url-input"
            className="text-xs font-semibold uppercase tracking-wider text-[#524D46]"
          >
            Target Stream URL
          </label>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <div className="relative min-w-0 flex-1 basis-64">
            <Globe className="pointer-events-none absolute top-1/2 left-3.5 h-4 w-4 -translate-y-1/2 text-[#524D46]" />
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
              className="w-full rounded-lg border border-[#8F8A7E] bg-[#C9C4B8] py-2.5 pr-9 pl-10 text-sm text-[#1F1D1A] placeholder-[#524D46]/60 outline-none transition focus:border-[#926761] focus:ring-2 focus:ring-[#926761]/25"
            />
            {url && (
              <button
                type="button"
                onClick={handleClearUrl}
                title="Clear URL"
                className="absolute top-1/2 right-2.5 -translate-y-1/2 cursor-pointer rounded p-1 text-[#524D46] transition hover:bg-[#8F8A7E] hover:text-[#1F1D1A]"
              >
                <X className="h-3.5 w-3.5" />
              </button>
            )}
          </div>

          <button
            type="button"
            onClick={handlePaste}
            className="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[#8F8A7E] bg-[#C9C4B8] px-3.5 py-2.5 text-xs font-semibold text-[#1F1D1A] transition hover:border-[#926761] hover:text-[#6E4641]"
          >
            <ClipboardPaste className="h-4 w-4 text-[#6E4641]" />
            <span>Paste</span>
          </button>

          <button
            type="button"
            onClick={() => triggerMetadataFetch(url, true)}
            disabled={isFetchingMeta || !url.trim()}
            className="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[#8F8A7E] bg-[#C9C4B8] px-3.5 py-2.5 text-xs font-semibold text-[#1F1D1A] transition hover:border-[#926761] hover:text-[#6E4641] disabled:cursor-not-allowed disabled:opacity-50"
          >
            {isFetchingMeta ? (
              <Loader2 className="h-4 w-4 animate-spin text-[#6E4641]" />
            ) : (
              <Search className="h-4 w-4 text-[#6E4641]" />
            )}
            <span>{isFetchingMeta ? "Inspecting..." : "Fetch Info"}</span>
          </button>

          <button
            type="button"
            onClick={() => {
              const nextOpen = !ytPanelOpen;
              setYtPanelOpen(nextOpen);
              setSourcesOpen(false);
              setResOpen(false);
              setTplOpen(false);
              if (
                nextOpen &&
                !hasFetchedPicks &&
                ytPicks.length === 0 &&
                !isFetchingPicks &&
                (cookieBrowser || cookieFile)
              ) {
                loadYoutubePicks(ytFeed, ytLimit);
              }
            }}
            aria-expanded={ytPanelOpen}
            className={`inline-flex cursor-pointer items-center gap-1.5 rounded-lg border px-3 py-2.5 text-xs font-semibold transition ${
              ytPanelOpen || ytPicks.length > 0
                ? "border-[#926761] bg-[#C9C4B8] text-[#6E4641] shadow-[0_0_16px_rgba(146,103,97,0.12)]"
                : "border-[#8F8A7E] bg-[#C9C4B8] text-[#1F1D1A] hover:border-[#926761] hover:text-[#6E4641]"
            }`}
          >
            <Tv className="h-4 w-4 text-[#6E4641]" />
            <span>YT Account</span>
            {selectedYtPicks.length > 0 && (
              <span className="rounded-full bg-[#926761] px-1.5 py-0.5 font-mono text-[10px] font-bold leading-none text-[#F7F4EE]">
                {selectedYtPicks.length}
              </span>
            )}
            <ChevronDown
              className={`h-3.5 w-3.5 text-[#524D46] transition-transform duration-150 ${
                ytPanelOpen ? "rotate-180 text-[#6E4641]" : ""
              }`}
            />
          </button>

          <div ref={sourcesMenuRef} className="relative">
            <button
              type="button"
              onClick={() => {
                setSourcesOpen((prev) => !prev);
                setResOpen(false);
                setTplOpen(false);
                setIsAddingTemplate(false);
              }}
              aria-expanded={sourcesOpen}
              aria-haspopup="true"
              className={`inline-flex cursor-pointer items-center gap-1.5 rounded-lg border px-3 py-2.5 text-xs font-semibold transition ${
                sourcesOpen
                  ? "border-[#926761] bg-[#C9C4B8] text-[#6E4641] shadow-[0_0_16px_rgba(146,103,97,0.12)]"
                  : "border-[#8F8A7E] bg-[#C9C4B8] text-[#1F1D1A] hover:border-[#926761] hover:text-[#6E4641]"
              }`}
            >
              <Layers className="h-4 w-4 text-[#6E4641]" />
              <span>Sources</span>
              <ChevronDown
                className={`h-3.5 w-3.5 text-[#524D46] transition-transform duration-150 ${
                  sourcesOpen ? "rotate-180 text-[#6E4641]" : ""
                }`}
              />
            </button>

            {sourcesOpen && (
              <div className="absolute top-full right-0 z-30 mt-2 w-72 rounded-xl border border-[#8F8A7E] bg-[#BCB7AB] p-3 shadow-[0_14px_34px_rgba(0,0,0,0.6)]">
                <div className="mb-2.5 flex items-center justify-between border-b border-[#8F8A7E] pb-2">
                  <span className="text-[11px] font-semibold uppercase tracking-wider text-[#1F1D1A]">
                    Supported Sources
                  </span>
                  <span className="rounded border border-[#926761]/35 bg-[#926761]/10 px-1.5 py-0.5 font-mono text-[10px] font-semibold text-[#6E4641]">
                    1,000+ sites
                  </span>
                </div>

                <div className="grid grid-cols-2 gap-1.5">
                  {SUPPORTED_SOURCES.map((source) => (
                    <div
                      key={source.name}
                      className="rounded-lg border border-[#8F8A7E]/80 bg-[#C9C4B8]/75 px-2.5 py-1.5"
                    >
                      <div className="flex items-center gap-1.5">
                        <span className="h-1.5 w-1.5 shrink-0 rounded-full bg-[#926761]" />
                        <span className="truncate text-xs font-semibold text-[#1F1D1A]">
                          {source.name}
                        </span>
                      </div>
                      <div className="mt-0.5 pl-3 text-[10px] text-[#524D46]">
                        {source.kind}
                      </div>
                    </div>
                  ))}
                </div>

                <p className="mt-2.5 border-t border-[#8F8A7E] pt-2 text-[11px] leading-relaxed text-[#524D46]">
                  Supports Pinterest video,{" "}
                  <span className="font-mono text-[#1F1D1A]">pin.it</span> short
                  links &amp; original images, plus 1,000+ extractors via
                  yt-dlp.
                </p>
              </div>
            )}
          </div>
        </div>

        {ytPanelOpen && (
          <div className="mt-3 space-y-3 rounded-lg border border-[#8F8A7E] bg-[#AEA99D]/80 p-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex flex-wrap items-center gap-1 rounded-lg border border-[#8F8A7E] bg-[#BCB7AB] p-1">
                {YOUTUBE_FEEDS.map((feed) => {
                  const active = ytFeed === feed.id;
                  const FeedIcon =
                    feed.id === "rec"
                      ? Sparkles
                      : feed.id === "liked"
                        ? Heart
                        : feed.id === "watch_later"
                          ? Clock
                          : feed.id === "subs"
                            ? Users
                            : ListMusic;
                  return (
                    <button
                      key={feed.id}
                      type="button"
                      onClick={() => {
                        setYtFeed(feed.id);
                        loadYoutubePicks(feed.id, ytLimit);
                      }}
                      className={`inline-flex cursor-pointer items-center gap-1.5 rounded-md border px-2.5 py-1 text-xs font-semibold transition ${
                        active
                          ? "kaiju-pill-active text-[#1F1D1A]"
                          : "border-transparent text-[#524D46] hover:text-[#1F1D1A]"
                      }`}
                    >
                      <FeedIcon
                        className={`h-3.5 w-3.5 ${active ? "text-[#6E4641]" : ""}`}
                      />
                      <span>{feed.label}</span>
                    </button>
                  );
                })}
              </div>

              <div className="flex flex-wrap items-center gap-2">
                <div
                  title="Number of videos to load (1–15)"
                  className="inline-flex items-center gap-1.5 rounded-lg border border-[#8F8A7E] bg-[#C9C4B8] px-2 py-1"
                >
                  <button
                    type="button"
                    onClick={() => handleLimitChange(ytLimit - 1)}
                    disabled={ytLimit <= 1}
                    className="cursor-pointer rounded p-0.5 text-[#524D46] transition hover:text-[#1F1D1A] disabled:cursor-not-allowed disabled:opacity-40"
                  >
                    <Minus className="h-3 w-3" />
                  </button>
                  <input
                    type="range"
                    min={1}
                    max={15}
                    step={1}
                    value={ytLimit}
                    onChange={(e) => handleLimitChange(Number(e.target.value))}
                    className="h-1.5 w-20 cursor-pointer"
                  />
                  <button
                    type="button"
                    onClick={() => handleLimitChange(ytLimit + 1)}
                    disabled={ytLimit >= 15}
                    className="cursor-pointer rounded p-0.5 text-[#524D46] transition hover:text-[#1F1D1A] disabled:cursor-not-allowed disabled:opacity-40"
                  >
                    <Plus className="h-3 w-3" />
                  </button>
                  <span className="min-w-6 rounded bg-[#926761] px-1.5 py-0.5 text-center font-mono text-[11px] font-bold text-[#F7F4EE]">
                    {ytLimit}
                  </span>
                </div>

                <button
                  type="button"
                  onClick={() => loadYoutubePicks(ytFeed, ytLimit)}
                  disabled={isFetchingPicks}
                  title="Reload current feed"
                  className="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[#8F8A7E] bg-[#C9C4B8] px-2.5 py-1.5 text-xs font-semibold text-[#1F1D1A] transition hover:border-[#926761] hover:text-[#6E4641] disabled:cursor-not-allowed disabled:opacity-50"
                >
                  <RefreshCw
                    className={`h-3.5 w-3.5 text-[#6E4641] ${isFetchingPicks ? "animate-spin" : ""}`}
                  />
                  <span>{isFetchingPicks ? "Loading..." : "Refresh"}</span>
                </button>
              </div>
            </div>

            <div className="flex flex-wrap items-center gap-2 border-t border-[#8F8A7E] pt-2.5 text-xs">
              <div className="inline-flex items-center gap-1.5 text-[#524D46]">
                <Cookie className="h-3.5 w-3.5 text-[#6E4641]" />
                <span>Browser cookies:</span>
              </div>
              <div ref={browserMenuRef} className="relative">
                <button
                  type="button"
                  onClick={() => {
                    setBrowserOpen((prev) => !prev);
                    setSourcesOpen(false);
                    setResOpen(false);
                    setTplOpen(false);
                  }}
                  aria-expanded={browserOpen}
                  aria-haspopup="listbox"
                  className={`inline-flex cursor-pointer items-center gap-2 rounded-md border bg-[#C9C4B8] px-2.5 py-1 font-mono text-xs font-medium transition ${
                    browserOpen
                      ? "border-[#926761] text-[#6E4641] shadow-[0_0_12px_rgba(146,103,97,0.18)]"
                      : "border-[#8F8A7E] text-[#1F1D1A] hover:border-[#926761]/80"
                  }`}
                >
                  <span>
                    {(() => {
                      const current = COOKIE_BROWSERS.find(
                        (b) => b.id === cookieBrowser,
                      );
                      if (cookieBrowser === "auto") {
                        const names = detectedBrowsers
                          .map(
                            (id) =>
                              COOKIE_BROWSERS.find((item) => item.id === id)
                                ?.label ?? id,
                          )
                          .join(", ");
                        return `Auto (${names || "none"})`;
                      }
                      return current?.label ?? "No browser";
                    })()}
                  </span>
                  <ChevronDown
                    className={`h-3.5 w-3.5 text-[#524D46] transition-transform duration-150 ${
                      browserOpen ? "rotate-180 text-[#6E4641]" : ""
                    }`}
                  />
                </button>

                {browserOpen && (
                  <div
                    role="listbox"
                    aria-label="Browser cookies source"
                    className="absolute top-full left-0 z-30 mt-1.5 min-w-48 overflow-hidden rounded-xl border border-[#8F8A7E] bg-[#BCB7AB] p-1 shadow-[0_14px_34px_rgba(0,0,0,0.28)]"
                  >
                    {COOKIE_BROWSERS.map((b) => {
                      const active = b.id === cookieBrowser;
                      const found = Boolean(
                        b.id && detectedBrowsers.includes(b.id),
                      );
                      const detectedNames = detectedBrowsers
                        .map(
                          (id) =>
                            COOKIE_BROWSERS.find((item) => item.id === id)
                              ?.label ?? id,
                        )
                        .join(", ");
                      const label =
                        b.id === "auto"
                          ? `Auto (${detectedNames || "none"})`
                          : b.label;
                      return (
                        <button
                          key={b.id || "none"}
                          type="button"
                          role="option"
                          aria-selected={active}
                          onClick={() => {
                            setCookieBrowser(b.id);
                            setBrowserOpen(false);
                            if (ytPanelOpen && (b.id || cookieFile)) {
                              loadYoutubePicks(ytFeed, ytLimit, b.id, cookieFile);
                            }
                          }}
                          className={`flex w-full cursor-pointer items-center justify-between gap-3 rounded-lg px-2.5 py-1.5 text-left font-mono text-xs transition ${
                            active
                              ? "bg-[#926761]/20 font-semibold text-[#6E4641]"
                              : "text-[#1F1D1A] hover:bg-[#C9C4B8] hover:text-[#6E4641]"
                          }`}
                        >
                          <span className="truncate">{label}</span>
                          <span className="flex shrink-0 items-center gap-1.5">
                            {found && (
                              <span className="rounded border border-[#926761]/40 bg-[#926761]/12 px-1 py-0.5 text-[9px] font-semibold uppercase text-[#6E4641]">
                                found
                              </span>
                            )}
                            {active && (
                              <Check className="h-3.5 w-3.5 text-[#6E4641]" />
                            )}
                          </span>
                        </button>
                      );
                    })}
                  </div>
                )}
              </div>

              <button
                type="button"
                onClick={handlePickCookiesFile}
                className="inline-flex cursor-pointer items-center gap-1.5 rounded-md border border-[#8F8A7E] bg-[#C9C4B8] px-2.5 py-1 text-xs font-medium text-[#1F1D1A] transition hover:border-[#926761] hover:text-[#6E4641]"
              >
                <FileText className="h-3.5 w-3.5 text-[#6E4641]" />
                <span>{cookieFileBaseName ?? "cookies.txt"}</span>
              </button>

              {cookieFile && (
                <button
                  type="button"
                  onClick={() => { setCookieFile(null); if (ytPanelOpen && cookieBrowser) loadYoutubePicks(ytFeed, ytLimit, cookieBrowser, null); }}
                  title="Clear cookies.txt"
                  className="cursor-pointer rounded p-1 text-[#524D46] transition hover:bg-[#C9C4B8] hover:text-rose-900"
                >
                  <X className="h-3.5 w-3.5" />
                </button>
              )}

              <span className="text-[11px] text-[#524D46]">
                Reads local browser session (no Google login prompt). If
                Chrome/Edge is locked on Windows, use Firefox or cookies.txt.
              </span>
            </div>

            {picksError && (
              <div className="rounded-lg border border-rose-700/40 bg-rose-500/15 px-3 py-2 text-xs text-rose-900">
                {picksError}
              </div>
            )}

            {!isFetchingPicks &&
              !picksError &&
              hasFetchedPicks &&
              ytPicks.length === 0 && (
                <div className="rounded-lg border border-[#8F8A7E] bg-[#BCB7AB] px-3 py-3 text-center text-xs text-[#524D46]">
                  Nothing found in{" "}
                  <strong className="text-[#1F1D1A]">
                    {YOUTUBE_FEEDS.find((f) => f.id === ytFeed)?.label}
                  </strong>{" "}
                  yet, or your list is currently empty.
                </div>
              )}

            {(ytPicks.length > 0 || selectedYtPicks.length > 0) && (
              <div className="flex flex-wrap items-center justify-between gap-2 border-t border-[#8F8A7E] pt-2.5 text-xs">
                <div className="flex flex-wrap items-center gap-2">
                  {ytPicks.length > 0 && (
                    <button
                      type="button"
                      onClick={toggleSelectAllCurrentPicks}
                      className="cursor-pointer rounded-md border border-[#8F8A7E] bg-[#C9C4B8] px-2.5 py-1 text-[11px] font-semibold text-[#1F1D1A] transition hover:border-[#926761] hover:text-[#6E4641]"
                    >
                      {allCurrentPicksSelected ? "Deselect all" : "Select all"}
                    </button>
                  )}
                  {selectedYtPicks.length > 0 && (
                    <>
                      <span className="rounded-full border border-[#926761]/40 bg-[#926761]/12 px-2 py-0.5 font-mono text-[11px] font-semibold text-[#6E4641]">
                        {selectedYtPicks.length} selected
                      </span>
                      <button
                        type="button"
                        onClick={() => setSelectedYtPicks([])}
                        className="cursor-pointer rounded-md border border-[#8F8A7E] bg-[#C9C4B8] px-2 py-1 text-[11px] font-medium text-[#524D46] transition hover:border-rose-500/50 hover:text-rose-900"
                      >
                        Clear
                      </button>
                    </>
                  )}
                </div>

                {selectedYtPicks.length > 0 &&
                  (isDownloading ? (
                    <button
                      type="button"
                      onClick={handleCancelDownload}
                      className="inline-flex cursor-pointer items-center gap-1.5 rounded-md border border-rose-700/50 bg-rose-500/20 px-3 py-1 text-[11px] font-bold text-rose-900 transition hover:bg-rose-500/25"
                    >
                      <Square className="h-3 w-3 fill-current" />
                      <span>Cancel</span>
                    </button>
                  ) : (
                    <button
                      type="button"
                      onClick={handleDownloadSelectedYtPicks}
                      disabled={orderedActiveFormats.length === 0}
                      className="inline-flex cursor-pointer items-center gap-1.5 rounded-md bg-[#926761] px-3 py-1 text-[11px] font-bold text-[#F7F4EE] transition hover:bg-[#7D5651] disabled:cursor-not-allowed disabled:opacity-40"
                    >
                      <Download className="h-3.5 w-3.5" />
                      <span>
                        Download {selectedYtPicks.length}
                      </span>
                    </button>
                  ))}
              </div>
            )}

            {ytPicks.length > 0 && (
              <div className={`grid grid-cols-1 gap-2 transition-opacity sm:grid-cols-2 ${isFetchingPicks ? "pointer-events-none opacity-50" : ""}`}>
                {ytPicks.map((item) => {
                  const selected = selectedYtIds.has(item.id);
                  return (
                    <div
                      key={item.id}
                      role="checkbox"
                      aria-checked={selected}
                      tabIndex={0}
                      onClick={() => toggleYtPick(item)}
                      onKeyDown={(e) => {
                        if (e.key === " " || e.key === "Enter") {
                          e.preventDefault();
                          toggleYtPick(item);
                        }
                      }}
                      className={`group flex cursor-pointer items-center gap-2.5 rounded-lg border p-2 text-left transition ${
                        selected
                          ? "kaiju-pill-active"
                          : "border-[#8F8A7E] bg-[#BCB7AB] hover:border-[#926761] hover:bg-[#C9C4B8]"
                      }`}
                    >
                      <span
                        className={`flex h-4 w-4 shrink-0 items-center justify-center rounded border transition ${
                          selected
                            ? "border-[#926761] bg-[#926761] text-[#F7F4EE]"
                            : "border-[#8F8A7E] bg-[#C9C4B8] group-hover:border-[#926761]/60"
                        }`}
                      >
                        {selected && <Check className="h-3 w-3 stroke-3" />}
                      </span>
                      <div className="relative aspect-video w-24 shrink-0 overflow-hidden rounded border border-[#8F8A7E] bg-[#AEA99D]">
                        {item.thumbnail ? (
                          <img
                            src={item.thumbnail}
                            alt={item.title}
                            className="h-full w-full object-cover"
                            referrerPolicy="no-referrer"
                          />
                        ) : (
                          <div className="flex h-full w-full items-center justify-center text-[#524D46]">
                            <Film className="h-4 w-4 opacity-50" />
                          </div>
                        )}
                        {item.durationFormatted && (
                          <span className="absolute right-1 bottom-1 rounded bg-[#1F1D1A]/85 px-1 py-0.5 font-mono text-[10px] font-semibold text-[#F7F4EE]">
                            {item.durationFormatted}
                          </span>
                        )}
                      </div>
                      <div className="min-w-0 flex-1">
                        <div className="line-clamp-2 text-xs font-semibold leading-snug text-[#1F1D1A]">
                          {item.title}
                        </div>
                        {item.channel && (
                          <div className="mt-1 truncate text-[11px] text-[#524D46]">
                            {item.channel}
                          </div>
                        )}
                      </div>
                      <button
                        type="button"
                        onClick={(e) => {
                          e.stopPropagation();
                          handleSelectYtPick(item);
                        }}
                        title="Load single video in URL box"
                        className="shrink-0 cursor-pointer rounded p-1.5 text-[#524D46] transition hover:bg-[#AEA99D]/80 hover:text-[#6E4641]"
                      >
                        <Search className="h-3.5 w-3.5" />
                      </button>
                    </div>
                  );
                })}
              </div>
            )}
          </div>
        )}

        {metaError && (
          <div className="mt-3 rounded-lg border border-rose-700/40 bg-rose-500/15 px-3 py-2 text-xs text-rose-900">
            {metaError}
          </div>
        )}
      </section>

      {/* 2. Metadata Preview & Resolution Selector */}
      {(metadata || isFetchingMeta) && (
        <section className="rounded-xl border border-[#8F8A7E] bg-[#BCB7AB] p-4">
          {isFetchingMeta && !metadata ? (
            <div className="flex items-center gap-4 py-3">
              <div className="h-24 w-44 animate-pulse rounded-lg bg-[#C9C4B8]" />
              <div className="flex-1 space-y-2.5">
                <div className="h-4 w-3/4 animate-pulse rounded bg-[#C9C4B8]" />
                <div className="h-3 w-1/3 animate-pulse rounded bg-[#C9C4B8]" />
                <div className="h-7 w-48 animate-pulse rounded bg-[#C9C4B8]" />
              </div>
            </div>
          ) : metadata ? (
            <div className="flex flex-col gap-4 sm:flex-row sm:items-center">
              {/* Thumbnail */}
              <div className="relative aspect-video w-full shrink-0 overflow-hidden rounded-lg border border-[#8F8A7E] bg-[#AEA99D] sm:w-52">
                {metadata.thumbnail ? (
                  <img
                    src={metadata.thumbnail}
                    alt={metadata.title}
                    className="h-full w-full object-cover"
                    referrerPolicy="no-referrer"
                  />
                ) : (
                  <div className="flex h-full w-full items-center justify-center text-[#524D46]">
                    <Film className="h-8 w-8 opacity-50" />
                  </div>
                )}
                <span className="absolute right-2 bottom-2 inline-flex items-center gap-1 rounded bg-[#1F1D1A]/85 px-1.5 py-0.5 font-mono text-[11px] font-semibold text-[#F7F4EE] backdrop-blur">
                  {isImagePin ? (
                    <ImageIcon className="h-3 w-3" />
                  ) : (
                    <Clock className="h-3 w-3" />
                  )}
                  {metadata.durationFormatted}
                </span>
                {metadata.extractor && (
                  <span className="absolute top-2 left-2 rounded border border-[#926761]/40 bg-[#1F1D1A]/85 px-1.5 py-0.5 font-mono text-[10px] font-bold uppercase tracking-wider text-[#F7F4EE]">
                    {metadata.extractor}
                  </span>
                )}
              </div>

              {/* Info & Resolution */}
              <div className="min-w-0 flex-1 space-y-2.5">
                <h2 className="line-clamp-2 text-base font-bold leading-snug text-[#1F1D1A]">
                  {metadata.title}
                </h2>
                <div className="flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-[#524D46]">
                  {metadata.uploader && (
                    <span className="inline-flex items-center gap-1.5 font-medium text-[#1F1D1A]/90">
                      <User className="h-3.5 w-3.5 text-[#6E4641]" />
                      {metadata.uploader}
                    </span>
                  )}
                  {formatViewCount(metadata.viewCount) && (
                    <span className="font-mono">
                      {formatViewCount(metadata.viewCount)}
                    </span>
                  )}
                  {metadata.audioSummary && (
                    <span
                      className={`inline-flex items-center gap-1 rounded border px-1.5 py-0.5 font-mono text-[10px] font-semibold ${
                        metadata.isLosslessAudio
                          ? "border-[#926761]/40 bg-[#926761]/12 text-[#6E4641]"
                          : "border-[#8F8A7E] bg-[#C9C4B8] text-[#524D46]"
                      }`}
                    >
                      <Music className="h-3 w-3" />
                      {metadata.audioSummary}
                    </span>
                  )}
                  <a
                    href={metadata.url}
                    target="_blank"
                    rel="noreferrer"
                    className="inline-flex items-center gap-1 text-[#6E4641] hover:underline"
                  >
                    <span>Source</span>
                    <ExternalLink className="h-3 w-3" />
                  </a>
                </div>

                {/* Video Resolution Pills */}
                <div className="pt-1">
                  <div className="mb-1.5 flex flex-wrap items-center gap-2">
                    <span className="text-[11px] font-semibold uppercase tracking-wider text-[#524D46]">
                      {isImagePin ? "Image Quality" : "Max Video Resolution"}
                    </span>
                    {isImagePin ? (
                      <span className="font-mono text-[10px] text-[#6E4641]">
                        (Image pin — pick output formats below)
                      </span>
                    ) : !hasVideoFormatSelected ? (
                      <span className="font-mono text-[10px] text-[#524D46]">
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
                              ? "kaiju-pill-active text-[#1F1D1A]"
                              : "border-[#8F8A7E] bg-[#C9C4B8] text-[#524D46] hover:border-[#926761]/60 hover:text-[#1F1D1A]"
                          }`}
                        >
                          {res.label}
                          {res.fps && res.fps > 30 ? (
                            <span className="ml-1 text-[10px] text-[#6E4641]">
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
      <section className="rounded-xl border border-[#8F8A7E] bg-[#BCB7AB] p-4">
        <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <Sparkles className="h-4 w-4 text-[#6E4641]" />
            <h3 className="text-xs font-semibold uppercase tracking-wider text-[#1F1D1A]">
              {isImagePin
                ? "Image Output Selection"
                : "Multi-Format Output Selection"}
            </h3>
            <span className="rounded-full border border-[#926761]/40 bg-[#926761]/12 px-2 py-0.5 font-mono text-[11px] font-semibold text-[#6E4641]">
              {orderedActiveFormats.length} active
            </span>
          </div>

          <div className="flex flex-wrap items-center gap-2 text-xs">
            {/* Templates Dropdown + Save Current */}
            <div
              ref={tplMenuRef}
              className="relative mr-1 flex items-center gap-1.5"
            >
              <span className="text-[11px] font-medium text-[#524D46]">
                Templates:
              </span>
              <div
                className={`inline-flex items-stretch rounded-lg border bg-[#C9C4B8] transition ${
                  tplOpen
                    ? "border-[#926761] shadow-[0_0_12px_rgba(146,103,97,0.12)]"
                    : "border-[#8F8A7E] hover:border-[#926761]/70"
                }`}
              >
                <button
                  type="button"
                  onClick={() => {
                    setTplOpen((prev) => {
                      const next = !prev;
                      if (!next) setIsAddingTemplate(false);
                      return next;
                    });
                    setResOpen(false);
                    setSourcesOpen(false);
                  }}
                  aria-expanded={tplOpen}
                  aria-haspopup="listbox"
                  className={`inline-flex cursor-pointer items-center gap-1.5 rounded-l-lg px-2.5 py-1 font-mono text-xs font-medium transition ${
                    tplOpen || activeMatchedTemplate
                      ? "text-[#6E4641]"
                      : "text-[#1F1D1A] hover:text-[#6E4641]"
                  }`}
                >
                  <Bookmark className="h-3.5 w-3.5 shrink-0 text-[#6E4641]" />
                  <span className="max-w-36 truncate">
                    {activeMatchedTemplate
                      ? activeMatchedTemplate.name
                      : `Presets (${activeTemplates.length})`}
                  </span>
                  <ChevronDown
                    className={`h-3.5 w-3.5 text-[#524D46] transition-transform duration-150 ${
                      tplOpen ? "rotate-180 text-[#6E4641]" : ""
                    }`}
                  />
                </button>

                <span className="my-1 w-px bg-[#8F8A7E]" />

                <button
                  type="button"
                  onClick={() => {
                    setNewTemplateName("");
                    setIsAddingTemplate(true);
                    setTplOpen(true);
                    setResOpen(false);
                    setSourcesOpen(false);
                  }}
                  disabled={orderedActiveFormats.length === 0}
                  title="Save current format selection as a template"
                  className="inline-flex cursor-pointer items-center gap-1 rounded-r-lg px-2.5 py-1 text-[11px] font-medium text-[#1F1D1A] transition hover:text-[#6E4641] disabled:cursor-not-allowed disabled:opacity-40"
                >
                  <Plus className="h-3 w-3 text-[#6E4641]" />
                  <span>Save current</span>
                </button>
              </div>

              {tplOpen && (
                <div
                  role="listbox"
                  aria-label={
                    isImagePin ? "Image templates" : "Download templates"
                  }
                  className="absolute top-full right-0 z-30 mt-1.5 w-72 overflow-hidden rounded-xl border border-[#8F8A7E] bg-[#BCB7AB] p-1.5 shadow-[0_14px_34px_rgba(0,0,0,0.6)]"
                >
                  <div className="mb-1 flex items-center justify-between px-2 py-1">
                    <span className="text-[10px] font-semibold uppercase tracking-wider text-[#524D46]">
                      {isImagePin ? "Image Templates" : "Download Templates"}
                    </span>
                    <button
                      type="button"
                      onClick={handleRestoreDefaultTemplates}
                      className="cursor-pointer text-[10px] font-medium text-[#524D46] transition hover:text-[#6E4641]"
                    >
                      Restore defaults
                    </button>
                  </div>

                  {activeTemplates.length === 0 ? (
                    <div className="px-2 py-2.5 text-[11px] text-[#524D46]">
                      No saved templates yet — click{" "}
                      <span className="text-[#1F1D1A]">+ Save current</span> to
                      add one.
                    </div>
                  ) : (
                    <div className="max-h-56 space-y-0.5 overflow-y-auto">
                      {activeTemplates.map((tpl) => {
                        const active = isTemplateActive(tpl);
                        return (
                          <div
                            key={tpl.id}
                            className={`flex items-center justify-between gap-1 rounded-lg px-2 py-1.5 transition ${
                              active
                                ? "bg-[#926761]/12 text-[#6E4641]"
                                : "text-[#1F1D1A]/90 hover:bg-[#C9C4B8]"
                            }`}
                          >
                            <button
                              type="button"
                              role="option"
                              aria-selected={active}
                              onClick={() => {
                                applyTemplate(tpl);
                                setTplOpen(false);
                                setIsAddingTemplate(false);
                              }}
                              title={joinFormatLabels(tpl.formats)}
                              className="flex min-w-0 flex-1 cursor-pointer items-center justify-between gap-2 text-left"
                            >
                              <div className="min-w-0">
                                <div className="flex items-center gap-1.5 font-mono text-xs font-semibold">
                                  <span className="truncate">{tpl.name}</span>
                                  {tpl.kind === "media" &&
                                    tpl.resolution &&
                                    tpl.resolution !== "best" && (
                                      <span className="shrink-0 rounded bg-[#AEA99D]/90 px-1 py-0.5 text-[10px] leading-none text-[#524D46]">
                                        {tpl.resolution}p
                                      </span>
                                    )}
                                </div>
                                <div className="truncate text-[10px] text-[#524D46]">
                                  {joinFormatLabels(tpl.formats)}
                                </div>
                              </div>
                              {active && (
                                <Check className="h-3.5 w-3.5 shrink-0 text-[#6E4641]" />
                              )}
                            </button>
                            <button
                              type="button"
                              onClick={(e) => {
                                e.stopPropagation();
                                handleDeleteTemplate(tpl.id);
                              }}
                              title="Remove template"
                              className="cursor-pointer rounded p-1 text-[#524D46] transition hover:bg-[#AEA99D]/70 hover:text-rose-900"
                            >
                              <X className="h-3 w-3" />
                            </button>
                          </div>
                        );
                      })}
                    </div>
                  )}

                  {isAddingTemplate ? (
                    <div className="mt-1.5 space-y-1.5 border-t border-[#8F8A7E] p-1.5 pt-2">
                      <input
                        type="text"
                        value={newTemplateName}
                        onChange={(e) => setNewTemplateName(e.target.value)}
                        onKeyDown={(e) => {
                          if (e.key === "Enter") {
                            handleSaveTemplate();
                          } else if (e.key === "Escape") {
                            e.stopPropagation();
                            setIsAddingTemplate(false);
                          }
                        }}
                        placeholder={buildSuggestedTemplateName()}
                        autoFocus
                        maxLength={36}
                        className="w-full rounded-md border border-[#8F8A7E] bg-[#C9C4B8] px-2.5 py-1 text-xs text-[#1F1D1A] placeholder-[#524D46]/60 outline-none focus:border-[#926761]"
                      />
                      <div className="flex items-center justify-end gap-1.5">
                        <button
                          type="button"
                          onClick={() => setIsAddingTemplate(false)}
                          className="cursor-pointer rounded-md border border-[#8F8A7E] bg-[#C9C4B8] px-2.5 py-1 text-[11px] text-[#524D46] transition hover:text-[#1F1D1A]"
                        >
                          Cancel
                        </button>
                        <button
                          type="button"
                          onClick={handleSaveTemplate}
                          disabled={orderedActiveFormats.length === 0}
                          className="cursor-pointer rounded-md bg-[#926761] px-2.5 py-1 text-[11px] font-bold text-[#F7F4EE] transition hover:bg-[#7D5651] disabled:cursor-not-allowed disabled:opacity-40"
                        >
                          Save
                        </button>
                      </div>
                    </div>
                  ) : (
                    orderedActiveFormats.length > 0 && (
                      <div className="mt-1 border-t border-[#8F8A7E] pt-1">
                        <button
                          type="button"
                          onClick={() => {
                            setNewTemplateName("");
                            setIsAddingTemplate(true);
                          }}
                          className="flex w-full cursor-pointer items-center gap-1.5 rounded-lg px-2 py-1.5 text-[11px] font-medium text-[#6E4641] transition hover:bg-[#C9C4B8]"
                        >
                          <Plus className="h-3.5 w-3.5" />
                          <span>
                            Save current (
                            {joinFormatLabels(orderedActiveFormats)})
                          </span>
                        </button>
                      </div>
                    )
                  )}
                </div>
              )}
            </div>

            {(!metadata || isBatchMode) && (
              <div
                ref={resMenuRef}
                className="relative mr-1 flex items-center gap-1.5"
              >
                <span className="text-[11px] font-medium text-[#524D46]">
                  Res:
                </span>
                <button
                  type="button"
                  onClick={() => {
                    setResOpen((prev) => !prev);
                    setSourcesOpen(false);
                    setTplOpen(false);
                    setIsAddingTemplate(false);
                  }}
                  aria-expanded={resOpen}
                  aria-haspopup="listbox"
                  className={`inline-flex cursor-pointer items-center gap-2 rounded-lg border bg-[#C9C4B8] px-2.5 py-1 font-mono text-xs font-medium transition ${
                    resOpen
                      ? "border-[#926761] text-[#6E4641] shadow-[0_0_12px_rgba(146,103,97,0.12)]"
                      : "border-[#8F8A7E] text-[#1F1D1A] hover:border-[#926761]/70"
                  }`}
                >
                  <span>{selectedResolutionOption.label}</span>
                  <ChevronDown
                    className={`h-3.5 w-3.5 text-[#524D46] transition-transform duration-150 ${
                      resOpen ? "rotate-180 text-[#6E4641]" : ""
                    }`}
                  />
                </button>

                {resOpen && (
                  <div
                    role="listbox"
                    aria-label="Default download resolution"
                    className="absolute top-full right-0 z-30 mt-1.5 min-w-44 overflow-hidden rounded-xl border border-[#8F8A7E] bg-[#BCB7AB] p-1 shadow-[0_14px_34px_rgba(0,0,0,0.6)]"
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
                              ? "bg-[#926761]/12 font-semibold text-[#6E4641]"
                              : "text-[#1F1D1A]/90 hover:bg-[#C9C4B8] hover:text-[#6E4641]"
                          }`}
                        >
                          <span>{r.label}</span>
                          {active && (
                            <Check className="h-3.5 w-3.5 shrink-0 text-[#6E4641]" />
                          )}
                        </button>
                      );
                    })}
                  </div>
                )}
              </div>
            )}
            {orderedActiveFormats.length > 1 && (
              <button
                type="button"
                onClick={() => setActiveFormats([orderedActiveFormats[0]])}
                className="cursor-pointer rounded-md border border-[#8F8A7E] bg-[#C9C4B8] px-2.5 py-1 text-[11px] font-medium text-[#524D46] transition hover:border-[#926761] hover:text-[#1F1D1A]"
              >
                Reset to 1
              </button>
            )}
          </div>
        </div>

        {isImagePin ? (
          renderFormatGroup(
            "Image Formats",
            <ImageIcon className="h-3.5 w-3.5 text-[#6E4641]" />,
            IMAGE_DOWNLOAD_FORMATS,
            "grid grid-cols-[repeat(auto-fit,minmax(160px,1fr))] gap-2",
            undefined,
            selectedImageFormats,
            toggleActiveFormat,
          )
        ) : (
          <>
            {/* Video Format Chips */}
            {renderFormatGroup(
              "Video Containers",
              <Film className="h-3.5 w-3.5 text-[#6E4641]" />,
              videoFormats,
              "grid grid-cols-[repeat(auto-fit,minmax(190px,1fr))] gap-2",
              "mb-3",
              selectedFormats,
              toggleActiveFormat,
            )}

            {/* Audio Extraction Chips */}
            {renderFormatGroup(
              "Audio Extractions",
              <Music className="h-3.5 w-3.5 text-[#6E4641]" />,
              audioFormats,
              "grid grid-cols-[repeat(auto-fit,minmax(180px,1fr))] gap-2",
              undefined,
              selectedFormats,
              toggleActiveFormat,
            )}
          </>
        )}

        {/* Action & Live Telemetry Bar */}
        <div className="mt-4 flex flex-wrap items-center justify-between gap-3 border-t border-[#8F8A7E] pt-4">
          <div className="min-w-0 flex-1 text-xs text-[#524D46]">
            {orderedActiveFormats.length === 0 ? (
              <span className="text-amber-900">
                Select at least one output format above.
              </span>
            ) : (
              <div className="space-y-1">
                <span>
                  {isBatchMode ? (
                    <>
                      Queued:{" "}
                      <span className="font-mono font-semibold text-[#6E4641]">
                        {selectedYtPicks.length} YT{" "}
                        {selectedYtPicks.length === 1 ? "video" : "videos"}
                      </span>{" "}
                      ·{" "}
                      <span className="font-mono font-semibold text-[#6E4641]">
                        {joinFormatLabels(orderedActiveFormats)}
                      </span>
                    </>
                  ) : (
                    <>
                      Queued formats:{" "}
                      <span className="font-mono font-semibold text-[#6E4641]">
                        {joinFormatLabels(orderedActiveFormats)}
                      </span>
                    </>
                  )}
                </span>
                {!isImagePin &&
                  selectedFormats.includes("flac") &&
                  metadata && (
                    <p className="font-mono text-[11px] text-[#524D46]">
                      {metadata.isLosslessAudio
                        ? `Native lossless audio (${metadata.audioSummary})`
                        : `FLAC: checks open lossless archives first, falls back to ${metadata.audioSummary ?? "source stream"}`}
                    </p>
                  )}
              </div>
            )}
          </div>

          <div className="flex items-center gap-2">
            {isDownloading ? (
              <button
                type="button"
                onClick={handleCancelDownload}
                className="inline-flex cursor-pointer items-center gap-2 rounded-lg border border-rose-700/50 bg-rose-500/20 px-4 py-2.5 text-xs font-bold text-rose-900 transition hover:bg-rose-500/25"
              >
                <Square className="h-3.5 w-3.5 fill-current" />
                <span>Cancel Active Job</span>
              </button>
            ) : (
              <button
                type="button"
                onClick={handleStartDownload}
                disabled={(!isBatchMode && !url.trim()) || orderedActiveFormats.length === 0}
                className="inline-flex cursor-pointer items-center gap-2 rounded-lg bg-[#926761] px-5 py-2.5 text-xs font-extrabold uppercase tracking-wider text-[#F7F4EE] shadow-[0_0_20px_rgba(146,103,97,0.3)] transition hover:bg-[#7D5651] disabled:cursor-not-allowed disabled:opacity-40 disabled:shadow-none"
              >
                <Download className="h-4 w-4 stroke-[2.5]" />
                <span>
                  {isBatchMode
                    ? `Download ${selectedYtPicks.length} ${selectedYtPicks.length === 1 ? "Video" : "Videos"}`
                    : orderedActiveFormats.length > 1
                      ? `Download ${orderedActiveFormats.length} Formats`
                      : orderedActiveFormats.length === 1
                        ? `Download ${getFormatLabel(orderedActiveFormats[0])}`
                        : "Download"}
                </span>
              </button>
            )}
          </div>
        </div>

        {downloadError && (
          <div className="mt-3 rounded-lg border border-rose-700/40 bg-rose-500/15 px-3 py-2 text-xs text-rose-900">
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
          <section className="rounded-xl border border-[#926761]/40 bg-[#BCB7AB] p-4 shadow-[0_0_24px_rgba(146,103,97,0.07)]">
            <div className="mb-2 flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                {isDownloading ? (
                  <Loader2 className="h-4 w-4 animate-spin text-[#6E4641]" />
                ) : (
                  <Check className="h-4 w-4 text-[#6E4641]" />
                )}
                <span className="text-xs font-bold text-[#1F1D1A]">
                  {progress.message}
                </span>
                {isDownloading && (
                  <span className="rounded border border-[#926761]/40 bg-[#926761]/12 px-2 py-0.5 font-mono text-[11px] font-semibold text-[#6E4641]">
                    {progress.formatIndex}/{progress.totalFormats} ·{" "}
                    {progress.formatLabel}
                  </span>
                )}
              </div>

              <div className="flex flex-wrap items-center gap-x-4 gap-y-1 font-mono text-xs">
                {progress.downloadedBytes !== null && (
                  <span className="text-[#524D46]">
                    {formatBytes(progress.downloadedBytes)}
                    {progress.totalBytes
                      ? ` / ${formatBytes(progress.totalBytes)}`
                      : ""}
                  </span>
                )}
                <span className="text-[#524D46]">
                  SPD:{" "}
                  <strong className="text-[#1F1D1A]">{progress.speed}</strong>
                </span>
                <span className="text-[#524D46]">
                  ETA:{" "}
                  <strong className="text-[#1F1D1A]">{progress.eta}</strong>
                </span>
                <span className="text-sm font-bold text-[#6E4641]">
                  {progress.overallPercent.toFixed(1)}%
                </span>
              </div>
            </div>

            <div className="h-2.5 w-full overflow-hidden rounded-full border border-[#8F8A7E] bg-[#AEA99D]">
              <div
                className="kaiju-progress-glow h-full rounded-full bg-linear-to-r from-[#7D5651] to-[#926761] transition-all duration-200"
                style={{
                  width: `${Math.min(100, Math.max(0, progress.overallPercent))}%`,
                }}
              />
            </div>
          </section>
        )}

      {/* 5. Completed Downloads Queue */}
      {completedFiles.length > 0 && (
        <section className="rounded-xl border border-[#8F8A7E] bg-[#BCB7AB] p-4">
          <div className="mb-3 flex items-center justify-between">
            <h3 className="text-xs font-semibold uppercase tracking-wider text-[#524D46]">
              Session Output Log ({completedFiles.length})
            </h3>
            <div className="flex items-center gap-2">
              <button
                type="button"
                onClick={() => openFolder(outputDir)}
                className="inline-flex cursor-pointer items-center gap-1.5 rounded-md border border-[#8F8A7E] bg-[#C9C4B8] px-2.5 py-1 text-xs font-medium text-[#6E4641] transition hover:border-[#926761]"
              >
                <FolderOpen className="h-3.5 w-3.5" />
                <span>Open Folder</span>
              </button>
              <button
                type="button"
                onClick={() => setCompletedFiles([])}
                className="inline-flex cursor-pointer items-center gap-1 rounded-md border border-[#8F8A7E] bg-[#C9C4B8] px-2.5 py-1 text-xs text-[#524D46] transition hover:border-rose-500/50 hover:text-rose-900"
              >
                <Trash2 className="h-3.5 w-3.5" />
                <span>Clear</span>
              </button>
            </div>
          </div>

          <div className="divide-y divide-[#8F8A7E] rounded-lg border border-[#8F8A7E] bg-[#AEA99D]">
            {completedFiles.map((file, idx) => (
              <div
                key={`${file.itemId}-${idx}`}
                className="flex items-center justify-between gap-3 px-3.5 py-2.5"
              >
                <div className="flex min-w-0 items-center gap-3">
                  <span className="shrink-0 rounded border border-[#926761]/40 bg-[#926761]/12 px-2 py-0.5 font-mono text-[11px] font-bold text-[#6E4641]">
                    {file.formatLabel}
                  </span>
                  <span
                    title={file.filePath}
                    className="truncate text-xs font-medium text-[#1F1D1A]"
                  >
                    {file.fileName}
                  </span>
                </div>
                <div className="flex shrink-0 items-center gap-3">
                  <span className="font-mono text-xs text-[#524D46]">
                    {formatBytes(file.sizeBytes)}
                  </span>
                  <button
                    type="button"
                    onClick={() => openFolder(file.filePath)}
                    title="Open containing folder"
                    className="cursor-pointer rounded border border-[#8F8A7E] bg-[#C9C4B8] p-1.5 text-[#524D46] transition hover:border-[#926761] hover:text-[#6E4641]"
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
