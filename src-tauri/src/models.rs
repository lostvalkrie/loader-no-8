use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DependencyStatus {
    pub yt_dlp_installed: bool,
    pub yt_dlp_version: Option<String>,
    pub ffmpeg_installed: bool,
    pub ffmpeg_version: Option<String>,
    pub ffprobe_installed: bool,
    pub os: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub output_dir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolutionOption {
    pub id: String,
    pub label: String,
    pub height: Option<u32>,
    pub fps: Option<f64>,
    pub approx_size_bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaMetadata {
    pub id: String,
    pub url: String,
    pub title: String,
    pub uploader: Option<String>,
    pub duration_secs: Option<f64>,
    pub duration_formatted: String,
    pub thumbnail: Option<String>,
    pub extractor: Option<String>,
    pub view_count: Option<u64>,
    pub is_live: bool,
    pub audio_summary: Option<String>,
    pub is_lossless_audio: bool,
    pub resolutions: Vec<ResolutionOption>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadRequest {
    pub job_id: String,
    pub url: String,
    pub title: Option<String>,
    pub resolution: String,
    pub formats: Vec<String>,
    pub output_dir: String,
    #[serde(default)]
    pub duration_secs: Option<f64>,
    #[serde(default)]
    pub uploader: Option<String>,
    #[serde(default)]
    pub is_lossless_audio: bool,
    #[serde(default)]
    pub cookie_browser: Option<String>,
    #[serde(default)]
    pub cookie_file: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct YoutubePicksRequest {
    pub feed: String,
    #[serde(default)]
    pub cookie_browser: Option<String>,
    #[serde(default)]
    pub cookie_file: Option<String>,
    #[serde(default)]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct YoutubePickItem {
    pub id: String,
    pub title: String,
    pub url: String,
    pub channel: Option<String>,
    pub duration_formatted: String,
    pub thumbnail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadProgressEvent {
    pub job_id: String,
    pub format_id: String,
    pub format_label: String,
    pub format_index: usize,
    pub total_formats: usize,
    pub percent: f64,
    pub overall_percent: f64,
    pub speed: String,
    pub eta: String,
    pub downloaded_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    pub status: String,
    pub message: String,
    pub output_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedFileRecord {
    pub item_id: String,
    pub format_id: String,
    pub format_label: String,
    pub file_name: String,
    pub file_path: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadBatchResult {
    pub job_id: String,
    pub saved_files: Vec<SavedFileRecord>,
    pub cancelled: bool,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalMediaFile {
    pub id: String,
    pub path: String,
    pub name: String,
    pub extension: String,
    pub media_kind: String,
    pub size_bytes: u64,
    pub duration_secs: Option<f64>,
    pub duration_formatted: String,
    pub dimensions: Option<String>,
    pub codec_summary: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvertFileItem {
    pub id: String,
    pub path: String,
    pub name: String,
    pub media_kind: String,
    pub duration_secs: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvertBatchRequest {
    pub batch_id: String,
    pub files: Vec<ConvertFileItem>,
    pub target_format: String,
    pub quality_preset: String,
    pub output_dir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvertProgressEvent {
    pub batch_id: String,
    pub file_id: String,
    pub file_name: String,
    pub file_index: usize,
    pub total_files: usize,
    pub percent: f64,
    pub overall_percent: f64,
    pub speed: String,
    pub eta: String,
    pub status: String,
    pub message: String,
    pub output_path: Option<String>,
    pub output_size_bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvertBatchResult {
    pub batch_id: String,
    pub saved_files: Vec<SavedFileRecord>,
    pub cancelled: bool,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct YtDlpUpdateResult {
    pub status: String,
    pub previous_version: Option<String>,
    pub current_version: Option<String>,
    pub message: String,
}
