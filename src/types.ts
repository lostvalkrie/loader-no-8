export interface DependencyStatus {
  ytDlpInstalled: boolean;
  ytDlpVersion: string | null;
  ffmpegInstalled: boolean;
  ffmpegVersion: string | null;
  ffprobeInstalled: boolean;
  os: string;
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
  resolutions: ResolutionOption[];
}

export interface DownloadRequest {
  jobId: string;
  url: string;
  title: string | null;
  resolution: string;
  formats: string[];
  outputDir: string;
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

export interface DownloadFormatChip {
  id: string;
  label: string;
  sublabel: string;
  category: "video" | "audio";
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

export const DEFAULT_RESOLUTIONS: ResolutionOption[] = [
  { id: "best", label: "Best Available", height: null, fps: null, approxSizeBytes: null },
  { id: "2160", label: "2160p (4K)", height: 2160, fps: null, approxSizeBytes: null },
  { id: "1440", label: "1440p (2K QHD)", height: 1440, fps: null, approxSizeBytes: null },
  { id: "1080", label: "1080p (Full HD)", height: 1080, fps: null, approxSizeBytes: null },
  { id: "720", label: "720p (HD)", height: 720, fps: null, approxSizeBytes: null },
  { id: "480", label: "480p (SD)", height: 480, fps: null, approxSizeBytes: null },
];

export interface ConverterTargetPreset {
  id: string;
  label: string;
  detail: string;
  category: "video" | "audio" | "image";
}

export const CONVERTER_TARGETS: ConverterTargetPreset[] = [
  // Video
  { id: "mp4_h264", label: "MP4 (H.264)", detail: "Universal AVC + AAC", category: "video" },
  { id: "mp4_hevc", label: "MP4 (H.265 / HEVC)", detail: "High compression HEVC", category: "video" },
  { id: "webm_vp9", label: "WEBM (VP9)", detail: "Web VP9 + Opus", category: "video" },
  { id: "mkv", label: "MKV", detail: "Matroska container", category: "video" },
  { id: "mov", label: "MOV", detail: "QuickTime compatible", category: "video" },
  { id: "gif", label: "GIF", detail: "256-color palette optimized", category: "video" },
  // Audio
  { id: "mp3_320", label: "MP3 (320k)", detail: "CBR 320 kbps", category: "audio" },
  { id: "mp3_192", label: "MP3 (192k)", detail: "Balanced 192 kbps", category: "audio" },
  { id: "flac", label: "FLAC", detail: "Lossless archival", category: "audio" },
  { id: "wav", label: "WAV", detail: "Uncompressed PCM", category: "audio" },
  { id: "ogg", label: "OGG", detail: "Vorbis audio", category: "audio" },
  { id: "m4a", label: "M4A", detail: "AAC audio container", category: "audio" },
  // Image
  { id: "webp", label: "WEBP", detail: "Modern web image", category: "image" },
  { id: "png", label: "PNG", detail: "Lossless raster", category: "image" },
  { id: "jpg", label: "JPG", detail: "Compact photo", category: "image" },
];

export interface QualityPresetOption {
  id: "original" | "high" | "medium" | "compact";
  label: string;
  hint: string;
}

export const QUALITY_PRESETS: QualityPresetOption[] = [
  { id: "original", label: "Original Quality", hint: "Lossless / Near-lossless" },
  { id: "high", label: "High", hint: "CRF 19 · Crisp detail" },
  { id: "medium", label: "Medium", hint: "CRF 23 · Balanced" },
  { id: "compact", label: "Discord/Telegram Compact", hint: "≤720p · Fast share" },
];
