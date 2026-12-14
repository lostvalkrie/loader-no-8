export interface DependencyStatus {
  ytDlpInstalled: boolean;
  ytDlpVersion: string | null;
  ffmpegInstalled: boolean;
  ffmpegVersion: string | null;
  ffprobeInstalled: boolean;
  os: string;
}

export interface YtDlpUpdateResult {
  status: "updated" | "up_to_date" | "skipped" | "unsupported" | string;
  previousVersion: string | null;
  currentVersion: string | null;
  message: string;
}

export interface AppSettings {
  outputDir: string;
}

export interface ResolutionOption {
  id: string;
  label: string;
  height: number | null;
  fps: number | null;
  approxSizeBytes: number | null;
}

export interface MediaMetadata {
  id: string;
  url: string;
  title: string;
  uploader: string | null;
  durationSecs: number | null;
  durationFormatted: string;
  thumbnail: string | null;
  extractor: string | null;
  viewCount: number | null;
  isLive: boolean;
  audioSummary?: string | null;
  isLosslessAudio?: boolean;
  resolutions: ResolutionOption[];
}

export interface DownloadRequest {
  jobId: string;
  url: string;
  title: string | null;
  resolution: string;
  formats: string[];
  outputDir: string;
  durationSecs?: number | null;
  uploader?: string | null;
  isLosslessAudio?: boolean;
  cookieBrowser?: string | null;
  cookieFile?: string | null;
}

export interface YoutubePicksRequest {
  feed: string;
  cookieBrowser?: string | null;
  cookieFile?: string | null;
  limit?: number;
}

export interface YoutubePickItem {
  id: string;
  title: string;
  url: string;
  channel: string | null;
  durationFormatted: string;
  thumbnail: string | null;
}

export interface DownloadProgressEvent {
  jobId: string;
  formatId: string;
  formatLabel: string;
  formatIndex: number;
  totalFormats: number;
  percent: number;
  overallPercent: number;
  speed: string;
  eta: string;
  downloadedBytes: number | null;
  totalBytes: number | null;
  status:
    | "starting"
    | "downloading"
    | "postprocessing"
    | "format_completed"
    | "completed"
    | "cancelled"
    | "error";
  message: string;
  outputPath: string | null;
}

export interface SavedFileRecord {
  itemId: string;
  formatId: string;
  formatLabel: string;
  fileName: string;
  filePath: string;
  sizeBytes: number;
}

export interface DownloadBatchResult {
  jobId: string;
  savedFiles: SavedFileRecord[];
  cancelled: boolean;
  errors: string[];
}

export interface LocalMediaFile {
  id: string;
  path: string;
  name: string;
  extension: string;
  mediaKind: "video" | "audio" | "image" | string;
  sizeBytes: number;
  durationSecs: number | null;
  durationFormatted: string;
  dimensions: string | null;
  codecSummary: string | null;
}

export interface ConvertFileItem {
  id: string;
  path: string;
  name: string;
  mediaKind: string;
  durationSecs: number | null;
}

export interface ConvertBatchRequest {
  batchId: string;
  files: ConvertFileItem[];
  targetFormat: string;
  qualityPreset: string;
  outputDir: string;
}

export interface ConvertProgressEvent {
  batchId: string;
  fileId: string;
  fileName: string;
  fileIndex: number;
  totalFiles: number;
  percent: number;
  overallPercent: number;
  speed: string;
  eta: string;
  status:
    | "starting"
    | "converting"
    | "file_completed"
    | "completed"
    | "cancelled"
    | "error";
  message: string;
  outputPath: string | null;
  outputSizeBytes: number | null;
}

export interface ConvertBatchResult {
  batchId: string;
  savedFiles: SavedFileRecord[];
  cancelled: boolean;
  errors: string[];
}

export interface SupportedSource {
  name: string;
  kind: string;
}

export const SUPPORTED_SOURCES: SupportedSource[] = [
  { name: "YouTube", kind: "Video · Audio" },
  { name: "TikTok", kind: "Video · Audio" },
  { name: "Instagram", kind: "Reels · Video" },
  { name: "Pinterest", kind: "Video · Images" },
  { name: "X / Twitter", kind: "Video · GIF" },
  { name: "Twitch", kind: "VODs · Clips" },
  { name: "Reddit", kind: "Video · GIF" },
  { name: "Vimeo", kind: "Video" },
  { name: "Dailymotion", kind: "Video" },
  { name: "Bilibili", kind: "Video" },
  { name: "SoundCloud", kind: "Audio" },
  { name: "Bandcamp", kind: "Audio" },
];

export interface DownloadFormatChip {
  id: string;
  label: string;
  sublabel: string;
  category: "video" | "audio" | "image";
}

export const DOWNLOAD_FORMATS: DownloadFormatChip[] = [
  {
    id: "original",
    label: "Original",
    sublabel: "Native stream · No re-encode",
    category: "video",
  },
  {
    id: "mp4",
    label: "MP4",
    sublabel: "H.264 / AAC compatible",
    category: "video",
  },
  {
    id: "mkv",
    label: "MKV",
    sublabel: "Lossless Matroska mux",
    category: "video",
  },
  {
    id: "webm",
    label: "WEBM",
    sublabel: "Native VP9 / AV1 + Opus",
    category: "video",
  },
  {
    id: "mp3",
    label: "MP3",
    sublabel: "320kbps + Thumbnail & Tags",
    category: "audio",
  },
  {
    id: "m4a",
    label: "M4A / AAC",
    sublabel: "High-efficiency audio",
    category: "audio",
  },
  {
    id: "flac",
    label: "FLAC",
    sublabel: "Lossless audio + Tags",
    category: "audio",
  },
  {
    id: "wav",
    label: "WAV",
    sublabel: "Uncompressed 16-bit PCM",
    category: "audio",
  },
  {
    id: "opus",
    label: "OGG / OPUS",
    sublabel: "Pure Opus audio stream",
    category: "audio",
  },
];

export const IMAGE_DOWNLOAD_FORMATS: DownloadFormatChip[] = [
  {
    id: "img_original",
    label: "Original",
    sublabel: "Native pin format",
    category: "image",
  },
  {
    id: "img_png",
    label: "PNG",
    sublabel: "Lossless raster",
    category: "image",
  },
  {
    id: "img_jpg",
    label: "JPG",
    sublabel: "Compact photo",
    category: "image",
  },
  {
    id: "img_webp",
    label: "WEBP",
    sublabel: "Modern web image",
    category: "image",
  },
  {
    id: "img_ico",
    label: "ICO",
    sublabel: "Windows icon (≤256px)",
    category: "image",
  },
];

export interface DownloadTemplate {
  id: string;
  name: string;
  kind: "media" | "image";
  formats: string[];
  resolution?: string;
}

export const DEFAULT_MEDIA_TEMPLATES: DownloadTemplate[] = [
  {
    id: "tpl-mp4-mp3",
    name: "MP4 + MP3",
    kind: "media",
    formats: ["mp4", "mp3"],
    resolution: "best",
  },
  {
    id: "tpl-mp4-1080",
    name: "MP4 1080p",
    kind: "media",
    formats: ["mp4"],
    resolution: "1080",
  },
  {
    id: "tpl-mkv-flac",
    name: "MKV + FLAC",
    kind: "media",
    formats: ["mkv", "flac"],
    resolution: "best",
  },
];

export const DEFAULT_IMAGE_TEMPLATES: DownloadTemplate[] = [
  {
    id: "tpl-ico-jpg",
    name: "ICO + JPG",
    kind: "image",
    formats: ["img_ico", "img_jpg"],
  },
  {
    id: "tpl-png-webp",
    name: "PNG + WEBP",
    kind: "image",
    formats: ["img_png", "img_webp"],
  },
];

export const DEFAULT_RESOLUTIONS: ResolutionOption[] = [
  {
    id: "best",
    label: "Best Available",
    height: null,
    fps: null,
    approxSizeBytes: null,
  },
  {
    id: "2160",
    label: "2160p (4K)",
    height: 2160,
    fps: null,
    approxSizeBytes: null,
  },
  {
    id: "1440",
    label: "1440p (2K QHD)",
    height: 1440,
    fps: null,
    approxSizeBytes: null,
  },
  {
    id: "1080",
    label: "1080p (Full HD)",
    height: 1080,
    fps: null,
    approxSizeBytes: null,
  },
  {
    id: "720",
    label: "720p (HD)",
    height: 720,
    fps: null,
    approxSizeBytes: null,
  },
  {
    id: "480",
    label: "480p (SD)",
    height: 480,
    fps: null,
    approxSizeBytes: null,
  },
];

export interface ConverterTargetPreset {
  id: string;
  label: string;
  detail: string;
  category: "video" | "audio" | "image";
}

export const CONVERTER_TARGETS: ConverterTargetPreset[] = [
  // Video
  {
    id: "mp4_h264",
    label: "MP4 (H.264)",
    detail: "Universal AVC + AAC",
    category: "video",
  },
  {
    id: "mp4_hevc",
    label: "MP4 (H.265 / HEVC)",
    detail: "High compression HEVC",
    category: "video",
  },
  {
    id: "mp4_av1",
    label: "MP4 (AV1)",
    detail: "Next-gen SVT-AV1 + AAC",
    category: "video",
  },
  {
    id: "webm_vp9",
    label: "WEBM (VP9)",
    detail: "Web VP9 + Opus",
    category: "video",
  },
  {
    id: "webm_av1",
    label: "WEBM (AV1)",
    detail: "Web SVT-AV1 + Opus",
    category: "video",
  },
  { id: "mkv", label: "MKV", detail: "Matroska container", category: "video" },
  {
    id: "mov",
    label: "MOV",
    detail: "QuickTime compatible",
    category: "video",
  },
  {
    id: "mov_prores",
    label: "MOV (ProRes)",
    detail: "Editing intermediate",
    category: "video",
  },
  { id: "avi", label: "AVI", detail: "Legacy Xvid + MP3", category: "video" },
  {
    id: "ts",
    label: "MPEG-TS",
    detail: "Transport stream H.264",
    category: "video",
  },
  {
    id: "gif",
    label: "GIF",
    detail: "256-color palette optimized",
    category: "video",
  },
  {
    id: "webp_anim",
    label: "Animated WEBP",
    detail: "Smooth looped animation",
    category: "video",
  },
  // Audio
  {
    id: "mp3_320",
    label: "MP3 (320k)",
    detail: "CBR 320 kbps",
    category: "audio",
  },
  {
    id: "mp3_192",
    label: "MP3 (192k)",
    detail: "Balanced 192 kbps",
    category: "audio",
  },
  {
    id: "opus",
    label: "OPUS",
    detail: "High-efficiency Opus",
    category: "audio",
  },
  { id: "aac", label: "AAC", detail: "ADTS AAC stream", category: "audio" },
  { id: "m4a", label: "M4A", detail: "AAC audio container", category: "audio" },
  {
    id: "alac",
    label: "ALAC",
    detail: "Apple Lossless M4A",
    category: "audio",
  },
  { id: "flac", label: "FLAC", detail: "Lossless archival", category: "audio" },
  { id: "wav", label: "WAV", detail: "Uncompressed PCM", category: "audio" },
  {
    id: "aiff",
    label: "AIFF",
    detail: "Studio uncompressed PCM",
    category: "audio",
  },
  { id: "ogg", label: "OGG", detail: "Vorbis audio", category: "audio" },
  { id: "ac3", label: "AC3", detail: "Dolby Digital audio", category: "audio" },
  { id: "wma", label: "WMA", detail: "Windows Media Audio", category: "audio" },
  // Image
  { id: "webp", label: "WEBP", detail: "Modern web image", category: "image" },
  {
    id: "avif",
    label: "AVIF",
    detail: "Next-gen compact image",
    category: "image",
  },
  { id: "png", label: "PNG", detail: "Lossless raster", category: "image" },
  { id: "jpg", label: "JPG", detail: "Compact photo", category: "image" },
  { id: "bmp", label: "BMP", detail: "Uncompressed bitmap", category: "image" },
  {
    id: "tiff",
    label: "TIFF",
    detail: "Archival / print raster",
    category: "image",
  },
  {
    id: "ico",
    label: "ICO",
    detail: "Windows icon (≤256px)",
    category: "image",
  },
];

export interface QualityPresetOption {
  id: "original" | "high" | "medium" | "compact";
  label: string;
  hint: string;
}

export const QUALITY_PRESETS: QualityPresetOption[] = [
  {
    id: "original",
    label: "Original Quality",
    hint: "Lossless / Near-lossless",
  },
  { id: "high", label: "High", hint: "CRF 19 · Crisp detail" },
  { id: "medium", label: "Medium", hint: "CRF 23 · Balanced" },
  {
    id: "compact",
    label: "Discord/Telegram Compact",
    hint: "≤720p · Fast share",
  },
];
