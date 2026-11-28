use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Instant;
use serde_json::Value;
use tauri::{AppHandle, Emitter, State};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::mpsc;

use crate::models::{
    DownloadBatchResult, DownloadProgressEvent, DownloadRequest, MediaMetadata, ResolutionOption,
    SavedFileRecord,
};
use crate::utils::{
    bundled_ffmpeg_dir, create_staging_dir, format_duration, format_eta_seconds,
    resolve_unique_output_path, silent_command, silent_command_path, ProcessManager,
};

pub fn format_display_label(format_id: &str) -> &'static str {
    match format_id {
        "original" => "Original",
        "mp4" => "MP4 (H.264)",
        "mkv" => "MKV",
        "webm" => "WEBM",
        "mp3" => "MP3 (320k)",
        "m4a" => "M4A / AAC",
        "flac" => "FLAC",
        "wav" => "WAV",
        "opus" => "OGG / OPUS",
        _ => "Media",
    }
}

fn format_collision_suffix(format_id: &str) -> &'static str {
    match format_id {
        "original" => "original",
        "mp4" => "h264",
        "mkv" => "mkv",
        "webm" => "webm",
        "mp3" => "mp3",
        "m4a" => "m4a",
        "flac" => "flac",
        "wav" => "wav",
        "opus" => "opus",
        _ => "alt",
    }
}


fn curl_binary() -> &'static Path {
    #[cfg(target_os = "windows")]
    {
        Path::new("curl.exe")
    }
    #[cfg(not(target_os = "windows"))]
    {
        Path::new("curl")
    }
}

fn is_pinterest_shortlink(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("https://pin.it/") || lower.starts_with("http://pin.it/")
}

fn is_pinterest_host(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    let without_scheme = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
        .unwrap_or("");
    let host = without_scheme.split('/').next().unwrap_or("");
    let host = host.split(':').next().unwrap_or("");
    host == "pinterest.com"
        || host.ends_with(".pinterest.com")
        || host.contains(".pinterest.")
        || host.starts_with("pinterest.")
}

fn extract_pinterest_pin_id(url: &str) -> Option<String> {
    if !is_pinterest_host(url) {
        return None;
    }
    let idx = url.find("/pin/")?;
    let after = &url[idx + 5..];
    let segment = after.split(['/', '?', '#']).next().unwrap_or("");
    if segment.is_empty() {
        return None;
    }
    let candidate = segment.rsplit("--").next().unwrap_or(segment);
    if !candidate.is_empty() && candidate.chars().all(|c| c.is_ascii_digit()) {
        Some(candidate.to_string())
    } else {
        None
    }
}

async fn resolve_pinterest_url(raw_url: &str) -> String {
    let trimmed = raw_url.trim();
    if !is_pinterest_shortlink(trimmed) {
        return trimmed.to_string();
    }

    let null_sink = if cfg!(target_os = "windows") {
        "NUL"
    } else {
        "/dev/null"
    };

    if let Ok(output) = silent_command_path(curl_binary())
        .args([
            "-sIL",
            "--max-time",
            "10",
            "-o",
            null_sink,
            "-w",
            "%{url_effective}",
            trimmed,
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .await
    {
        if output.status.success() {
            let effective = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if effective.starts_with("http://") || effective.starts_with("https://") {
                return effective;
            }
        }
    }

    trimmed.to_string()
}

#[derive(Debug, Clone)]
struct PinterestImagePin {
    pin_id: String,
    title: String,
    uploader: Option<String>,
    image_url: String,
    width: Option<u64>,
    height: Option<u64>,
}

async fn fetch_pinterest_pin_json(pin_id: &str) -> Result<Value, String> {
    let payload = serde_json::json!({
        "options": {
            "field_set_key": "unauth_react_main_pin",
            "id": pin_id,
        }
    })
    .to_string();

    let output = silent_command_path(curl_binary())
        .args([
            "-sS",
            "-G",
            "--max-time",
            "12",
            "https://www.pinterest.com/resource/PinResource/get/",
            "--data-urlencode",
            &format!("data={payload}"),
            "-H",
            "X-Pinterest-PWS-Handler: www/[username].js",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .await
        .map_err(|e| format!("Failed to query Pinterest metadata: {e}"))?;

    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        return Err(format!("Pinterest request failed: {}", err.trim()));
    }

    let parsed: Value = serde_json::from_slice(&output.stdout)
        .map_err(|e| format!("Failed to parse Pinterest JSON: {e}"))?;

    parsed
        .get("resource_response")
        .and_then(|r| r.get("data"))
        .filter(|d| !d.is_null())
        .cloned()
        .ok_or_else(|| "Pinterest returned no pin data (the pin may be private or unavailable).".to_string())
}

fn parse_pinterest_image_pin(pin_id: &str, data: &Value) -> Option<PinterestImagePin> {
    let has_videos = data
        .get("videos")
        .and_then(|v| v.get("video_list"))
        .and_then(|vl| vl.as_object())
        .map(|obj| !obj.is_empty())
        .unwrap_or(false);
    let has_story_video = data
        .get("story_pin_data")
        .and_then(|s| s.get("pages"))
        .and_then(|p| p.as_array())
        .map(|pages| {
            pages.iter().any(|page| {
                page.get("blocks")
                    .and_then(|b| b.as_array())
                    .map(|blocks| {
                        blocks.iter().any(|blk| {
                            blk.get("video")
                                .and_then(|v| v.get("video_list"))
                                .and_then(|vl| vl.as_object())
                                .map(|obj| !obj.is_empty())
                                .unwrap_or(false)
                        })
                    })
                    .unwrap_or(false)
            })
        })
        .unwrap_or(false);

    if has_videos || has_story_video {
        return None;
    }

    let images = data.get("images")?.as_object()?;
    let img_obj = images
        .get("orig")
        .or_else(|| images.get("736x"))
        .or_else(|| images.get("564x"))
        .or_else(|| images.values().next())?;
    let image_url = img_obj.get("url")?.as_str()?.trim().to_string();
    if image_url.is_empty() {
        return None;
    }

    let width = img_obj.get("width").and_then(|v| v.as_u64());
    let height = img_obj.get("height").and_then(|v| v.as_u64());

    let title = data
        .get("title")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            data.get("grid_title")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .or_else(|| {
            data.get("seo_alt_text")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("Pinterest Pin {pin_id}"));

    let uploader = data
        .get("closeup_attribution")
        .and_then(|a| a.get("full_name"))
        .and_then(|v| v.as_str())
        .or_else(|| {
            data.get("pinner")
                .and_then(|p| p.get("full_name"))
                .and_then(|v| v.as_str())
        })
        .or_else(|| {
            data.get("pinner")
                .and_then(|p| p.get("username"))
                .and_then(|v| v.as_str())
        })
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());

    Some(PinterestImagePin {
        pin_id: pin_id.to_string(),
        title,
        uploader,
        image_url,
        width,
        height,
    })
}

async fn try_fetch_pinterest_image_pin(url: &str) -> Option<PinterestImagePin> {
    let pin_id = extract_pinterest_pin_id(url)?;
    let data = fetch_pinterest_pin_json(&pin_id).await.ok()?;
    parse_pinterest_image_pin(&pin_id, &data)
}

fn image_ext_from_url(image_url: &str) -> &'static str {
    let path_part = image_url.split(['?', '#']).next().unwrap_or(image_url);
    let ext = path_part
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "png" => "png",
        "gif" => "gif",
        "webp" => "webp",
        "jpeg" | "jpg" => "jpg",
        _ => "jpg",
    }
}

fn resolution_label_for_height(h: u32) -> String {
    match h {
        4320..=u32::MAX => format!("{h}p (8K)"),
        2160..=4319 => format!("{h}p (4K)"),
        1440..=2159 => format!("{h}p (2K QHD)"),
        1080..=1439 => format!("{h}p (Full HD)"),
        720..=1079 => format!("{h}p (HD)"),
        480..=719 => format!("{h}p (SD)"),
        _ => format!("{h}p"),
    }
}

#[tauri::command]
pub async fn fetch_url_metadata(url: String) -> Result<MediaMetadata, String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err("Please enter a valid media URL.".to_string());
    }

    let resolved_url = resolve_pinterest_url(trimmed).await;
    let trimmed = resolved_url.as_str();

    let output = silent_command("yt-dlp")
        .args([
            "--dump-json",
            "--no-playlist",
            "--no-warnings",
            "--encoding",
            "utf-8",
            trimmed,
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .await
        .map_err(|e| {
            format!("Failed to execute yt-dlp. Ensure yt-dlp is installed and in PATH ({e}).")
        })?;

    if !output.status.success() {
        if let Some(pin) = try_fetch_pinterest_image_pin(trimmed).await {
            let res_label = match (pin.width, pin.height) {
                (Some(w), Some(h)) => format!("Original Image ({w}×{h})"),
                _ => "Original Image".to_string(),
            };
            return Ok(MediaMetadata {
                id: pin.pin_id,
                url: trimmed.to_string(),
                title: pin.title,
                uploader: pin.uploader,
                duration_secs: None,
                duration_formatted: "IMAGE".to_string(),
                thumbnail: Some(pin.image_url),
                extractor: Some("Pinterest".to_string()),
                view_count: None,
                is_live: false,
                resolutions: vec![ResolutionOption {
                    id: "best".to_string(),
                    label: res_label,
                    height: pin.height.map(|h| h as u32),
                    fps: None,
                    approx_size_bytes: None,
                }],
            });
        }

        let stderr = String::from_utf8_lossy(&output.stderr);
        let err_line = stderr
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("Unable to fetch metadata for this URL.");
        return Err(err_line.trim_start_matches("ERROR: ").to_string());
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let first_json_line = stdout
        .lines()
        .find(|line| line.trim_start().starts_with('{'))
        .ok_or_else(|| "yt-dlp returned an empty response.".to_string())?;

    let json: Value = serde_json::from_str(first_json_line)
        .map_err(|e| format!("Failed to parse yt-dlp metadata JSON: {e}"))?;

    let id = json
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("media")
        .to_string();

    let title = json
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("Untitled Media")
        .to_string();

    let uploader = json
        .get("uploader")
        .and_then(|v| v.as_str())
        .or_else(|| json.get("channel").and_then(|v| v.as_str()))
        .or_else(|| json.get("uploader_id").and_then(|v| v.as_str()))
        .map(|s| s.to_string());

    let duration_secs = json.get("duration").and_then(|v| v.as_f64());
    let duration_formatted = if json.get("is_live").and_then(|v| v.as_bool()).unwrap_or(false) {
        "LIVE".to_string()
    } else {
        format_duration(duration_secs)
    };

    let thumbnail = json
        .get("thumbnail")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    let extractor = json
        .get("extractor_key")
        .and_then(|v| v.as_str())
        .or_else(|| json.get("extractor").and_then(|v| v.as_str()))
        .map(|s| s.to_string());

    let view_count = json.get("view_count").and_then(|v| v.as_u64());
    let is_live = json.get("is_live").and_then(|v| v.as_bool()).unwrap_or(false);

    let mut height_map: BTreeMap<u32, (Option<f64>, Option<u64>)> = BTreeMap::new();
    if let Some(formats) = json.get("formats").and_then(|v| v.as_array()) {
        for fmt in formats {
            let vcodec = fmt.get("vcodec").and_then(|v| v.as_str()).unwrap_or("none");
            if vcodec == "none" {
                continue;
            }
            if let Some(h) = fmt.get("height").and_then(|v| v.as_u64()) {
                if h >= 144 {
                    let h_u32 = h as u32;
                    let fps = fmt.get("fps").and_then(|v| v.as_f64());
                    let size = fmt
                        .get("filesize")
                        .and_then(|v| v.as_u64())
                        .or_else(|| fmt.get("filesize_approx").and_then(|v| v.as_u64()));

                    let entry = height_map.entry(h_u32).or_insert((None, None));
                    if fps.unwrap_or(0.0) > entry.0.unwrap_or(0.0) {
                        entry.0 = fps;
                    }
                    if size.unwrap_or(0) > entry.1.unwrap_or(0) {
                        entry.1 = size;
                    }
                }
            }
        }
    }

    let mut resolutions = Vec::new();
    resolutions.push(ResolutionOption {
        id: "best".to_string(),
        label: "Best Available".to_string(),
        height: None,
        fps: None,
        approx_size_bytes: None,
    });

    for (&height, &(fps, approx_size_bytes)) in height_map.iter().rev() {
        resolutions.push(ResolutionOption {
            id: height.to_string(),
            label: resolution_label_for_height(height),
            height: Some(height),
            fps,
            approx_size_bytes,
        });
    }

    if resolutions.len() == 1 {
        for (h, label) in [
            (2160u32, "2160p (4K)"),
            (1440, "1440p (2K QHD)"),
            (1080, "1080p (Full HD)"),
            (720, "720p (HD)"),
            (480, "480p (SD)"),
        ] {
            resolutions.push(ResolutionOption {
                id: h.to_string(),
                label: label.to_string(),
                height: Some(h),
                fps: None,
                approx_size_bytes: None,
            });
        }
    }

    Ok(MediaMetadata {
        id,
        url: trimmed.to_string(),
        title,
        uploader,
        duration_secs,
        duration_formatted,
        thumbnail,
        extractor,
        view_count,
        is_live,
        resolutions,
    })
}

fn build_yt_dlp_args(
    url: &str,
    format_id: &str,
    resolution: &str,
    temp_dir: &Path,
) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "--newline".into(),
        "--no-playlist".into(),
        "--no-warnings".into(),
        "--encoding".into(),
        "utf-8".into(),
        "--progress".into(),
        "--progress-template".into(),
        "download:L8PROG|%(progress._percent_str)s|%(progress._speed_str)s|%(progress._eta_str)s|%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s".into(),
        "-P".into(),
        temp_dir.to_string_lossy().to_string(),
        "-o".into(),
        "%(title).180B.%(ext)s".into(),
    ];

    #[cfg(target_os = "windows")]
    {
        args.push("--windows-filenames".into());
    }

    if let Some(ffmpeg_dir) = bundled_ffmpeg_dir() {
        args.push("--ffmpeg-location".into());
        args.push(ffmpeg_dir.to_string_lossy().to_string());
    }

    let parsed_height = resolution.parse::<u32>().ok();
    let video_selector = match parsed_height {
        Some(h) => format!("bv*[height<={h}]+ba/b[height<={h}]/bv*+ba/b"),
        None => "bv*+ba/b".to_string(),
    };

    match format_id {
        "original" => {
            args.extend(["-f".into(), video_selector]);
        }
        "mp4" => {
            // Download best stream up to target resolution without yt-dlp container recoding;
            // authoritative H.264/AAC +faststart FFmpeg transcoding runs immediately after.
            args.extend(["-f".into(), video_selector]);
        }
        "mkv" => {
            args.extend([
                "-f".into(),
                video_selector,
                "--merge-output-format".into(),
                "mkv".into(),
                "--remux-video".into(),
                "mkv".into(),
            ]);
        }
        "webm" => {
            args.extend([
                "-f".into(),
                video_selector,
                "-S".into(),
                "vcodec:vp9,acodec:opus".into(),
                "--merge-output-format".into(),
                "webm".into(),
                "--recode-video".into(),
                "webm".into(),
            ]);
        }
        "mp3" => {
            args.extend([
                "-f".into(),
                "ba/b".into(),
                "-x".into(),
                "--audio-format".into(),
                "mp3".into(),
                "--audio-quality".into(),
                "320K".into(),
                "--embed-metadata".into(),
                "--embed-thumbnail".into(),
                "--convert-thumbnails".into(),
                "jpg".into(),
            ]);
        }
        "m4a" => {
            args.extend([
                "-f".into(),
                "ba[ext=m4a]/ba/b".into(),
                "-x".into(),
                "--audio-format".into(),
                "m4a".into(),
                "--audio-quality".into(),
                "0".into(),
                "--embed-metadata".into(),
                "--embed-thumbnail".into(),
                "--convert-thumbnails".into(),
                "jpg".into(),
            ]);
        }
        "flac" => {
            args.extend([
                "-f".into(),
                "ba/b".into(),
                "-x".into(),
                "--audio-format".into(),
                "flac".into(),
                "--embed-metadata".into(),
                "--embed-thumbnail".into(),
                "--convert-thumbnails".into(),
                "jpg".into(),
            ]);
        }
        "wav" => {
            args.extend([
                "-f".into(),
                "ba/b".into(),
                "-x".into(),
                "--audio-format".into(),
                "wav".into(),
                "--embed-metadata".into(),
            ]);
        }
        "opus" => {
            args.extend([
                "-f".into(),
                "ba[acodec^=opus]/ba/b".into(),
                "-x".into(),
                "--audio-format".into(),
                "opus".into(),
                "--audio-quality".into(),
                "0".into(),
                "--embed-metadata".into(),
                "--embed-thumbnail".into(),
                "--convert-thumbnails".into(),
                "jpg".into(),
            ]);
        }
        _ => {
            args.extend(["-f".into(), video_selector]);
        }
    }

    args.push(url.to_string());
    args
}

async fn probe_duration_secs(file_path: &Path) -> Option<f64> {
    let output = silent_command("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "default=noprint_wrappers=1:nokey=1",
            &file_path.to_string_lossy(),
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .await
        .ok()?;

    if !output.status.success() {
        return None;
    }

    String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|&d| d > 0.0)
}

/// Forces universal H.264 (`libx264`, `yuv420p`) + AAC (`192k`) + `+faststart` MP4 transcoding
/// so HEVC/AV1 streams inside `.mp4` containers (TikTok, YouTube, etc.) play everywhere.
#[allow(clippy::too_many_arguments)]
async fn transcode_to_compatible_mp4(
    app: &AppHandle,
    state: &Arc<ProcessManager>,
    src_file: &Path,
    temp_dir: &Path,
    job_id: &str,
    format_label: &str,
    format_index: usize,
    total_formats: usize,
) -> Result<PathBuf, String> {
    let stem = src_file
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "video".to_string());

    let encoded_tmp = temp_dir.join(format!("{stem}.__h264_tmp__.mp4"));
    let final_staged_mp4 = temp_dir.join(format!("{stem}.mp4"));
    let duration_secs = probe_duration_secs(src_file).await;

    let args: Vec<String> = vec![
        "-y".into(),
        "-hide_banner".into(),
        "-nostdin".into(),
        "-progress".into(),
        "pipe:1".into(),
        "-nostats".into(),
        "-i".into(),
        src_file.to_string_lossy().to_string(),
        "-vf".into(),
        "scale=trunc(iw/2)*2:trunc(ih/2)*2".into(),
        "-c:v".into(),
        "libx264".into(),
        "-preset".into(),
        "fast".into(),
        "-crf".into(),
        "20".into(),
        "-pix_fmt".into(),
        "yuv420p".into(),
        "-c:a".into(),
        "aac".into(),
        "-b:a".into(),
        "192k".into(),
        "-movflags".into(),
        "+faststart".into(),
        "-f".into(),
        "mp4".into(),
        encoded_tmp.to_string_lossy().to_string(),
    ];

    let mut child = silent_command("ffmpeg")
        .args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to start ffmpeg for H.264/AAC MP4 transcode: {e}"))?;

    {
        let mut pid_guard = state.download_pid.lock().await;
        *pid_guard = child.id();
    }

    let (tx, mut rx) = mpsc::unbounded_channel::<(bool, String)>();

    if let Some(stdout) = child.stdout.take() {
        let tx_out = tx.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let _ = tx_out.send((false, line));
            }
        });
    }

    if let Some(stderr) = child.stderr.take() {
        let tx_err = tx.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let _ = tx_err.send((true, line));
            }
        });
    }
    drop(tx);

    let started_at = Instant::now();
    let mut out_time_secs: f64 = 0.0;
    let mut speed_str = "FFmpeg".to_string();
    let mut last_stderr = String::new();

    while let Some((is_err, line)) = rx.recv().await {
        if state.download_cancelled.load(Ordering::SeqCst) {
            let _ = child.start_kill();
            break;
        }

        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        if is_err {
            last_stderr = trimmed.to_string();
            continue;
        }

        if let Some((key, val)) = trimmed.split_once('=') {
            match key.trim() {
                "out_time_us" | "out_time_ms" => {
                    if let Ok(us) = val.trim().parse::<f64>() {
                        if us >= 0.0 {
                            out_time_secs = us / 1_000_000.0;
                        }
                    }
                }
                "speed" => {
                    let v = val.trim();
                    if !v.is_empty() && v != "N/A" {
                        speed_str = v.to_string();
                    }
                }
                "progress" if val.trim() == "continue" => {
                    let encode_ratio = match duration_secs {
                        Some(d) if d > 0.0 => (out_time_secs / d).clamp(0.0, 0.99),
                        _ => 0.5,
                    };
                    // Map transcode progress across 65%..99.5% of the MP4 step
                    let step_pct = 65.0 + encode_ratio * 34.5;
                    let overall = (((format_index - 1) as f64 + (step_pct / 100.0))
                        / (total_formats as f64))
                        * 100.0;

                    let eta = if encode_ratio > 0.03 {
                        let elapsed = started_at.elapsed().as_secs_f64();
                        let est_total = elapsed / encode_ratio;
                        format_eta_seconds((est_total - elapsed).max(0.0))
                    } else {
                        "--:--".to_string()
                    };

                    let _ = app.emit(
                        "download-progress",
                        DownloadProgressEvent {
                            job_id: job_id.to_string(),
                            format_id: "mp4".to_string(),
                            format_label: format_label.to_string(),
                            format_index,
                            total_formats,
                            percent: step_pct,
                            overall_percent: overall.clamp(0.0, 99.5),
                            speed: speed_str.clone(),
                            eta,
                            downloaded_bytes: None,
                            total_bytes: None,
                            status: "postprocessing".to_string(),
                            message: format!(
                                "Transcoding H.264 / AAC ({format_index}/{total_formats})..."
                            ),
                            output_path: None,
                        },
                    );
                }
                _ => {}
            }
        }
    }

    let exit_status = child
        .wait()
        .await
        .map_err(|e| format!("FFmpeg wait error: {e}"))?;

    {
        let mut pid_guard = state.download_pid.lock().await;
        *pid_guard = None;
    }

    if state.download_cancelled.load(Ordering::SeqCst) {
        let _ = std::fs::remove_file(&encoded_tmp);
        return Err("Cancelled".to_string());
    }

    if !exit_status.success() || !encoded_tmp.exists() {
        let _ = std::fs::remove_file(&encoded_tmp);
        return Err(if last_stderr.is_empty() {
            "FFmpeg failed while transcoding MP4 (H.264/AAC).".to_string()
        } else {
            format!("FFmpeg H.264 transcode error: {last_stderr}")
        });
    }

    let _ = std::fs::remove_file(src_file);
    std::fs::rename(&encoded_tmp, &final_staged_mp4).map_err(|e| {
        format!("Failed finalizing transcoded MP4 in staging folder: {e}")
    })?;

    Ok(final_staged_mp4)
}

fn parse_percent_str(raw: &str) -> Option<f64> {
    let cleaned = raw.trim().trim_end_matches('%').trim();
    cleaned.parse::<f64>().ok()
}

fn parse_u64_opt(raw: &str) -> Option<u64> {
    let cleaned = raw.trim();
    if cleaned.is_empty() || cleaned == "NA" || cleaned == "None" {
        return None;
    }
    cleaned
        .parse::<u64>()
        .ok()
        .or_else(|| cleaned.parse::<f64>().ok().map(|v| v as u64))
}

fn collect_completed_files(temp_dir: &Path) -> Vec<PathBuf> {
    let mut results = Vec::new();
    if let Ok(entries) = std::fs::read_dir(temp_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            if name.ends_with(".part")
                || name.ends_with(".ytdl")
                || name.ends_with(".temp")
                || name.contains(".__h264_tmp__")
                || name.ends_with(".webp")
                || name.ends_with(".jpg")
                || name.ends_with(".png")
            {
                continue;
            }
            results.push(path);
        }
    }
    results
}

#[tauri::command]
pub async fn start_download(
    app: AppHandle,
    state: State<'_, Arc<ProcessManager>>,
    request: DownloadRequest,
) -> Result<DownloadBatchResult, String> {
    let raw_url = request.url.trim().to_string();
    if raw_url.is_empty() {
        return Err("URL cannot be empty.".to_string());
    }
    if request.formats.is_empty() {
        return Err("Select at least one output format.".to_string());
    }

    let url = resolve_pinterest_url(&raw_url).await;

    let output_dir = PathBuf::from(request.output_dir.trim());
    std::fs::create_dir_all(&output_dir)
        .map_err(|e| format!("Failed to create output directory: {e}"))?;

    state.download_cancelled.store(false, Ordering::SeqCst);

    if let Some(pin) = try_fetch_pinterest_image_pin(&url).await {
        let ext = image_ext_from_url(&pin.image_url);
        let format_label = format!("IMAGE ({})", ext.to_ascii_uppercase());
        let _ = app.emit(
            "download-progress",
            DownloadProgressEvent {
                job_id: request.job_id.clone(),
                format_id: "image".to_string(),
                format_label: format_label.clone(),
                format_index: 1,
                total_formats: 1,
                percent: 15.0,
                overall_percent: 15.0,
                speed: "--".to_string(),
                eta: "--:--".to_string(),
                downloaded_bytes: None,
                total_bytes: None,
                status: "downloading".to_string(),
                message: "Downloading Pinterest image...".to_string(),
                output_path: None,
            },
        );

        let temp_dir = create_staging_dir(&output_dir, "loader-no-8-pin")?;
        let temp_file = temp_dir.join(format!("pin.{ext}"));
        let dl_output = silent_command_path(curl_binary())
            .args([
                "-fL",
                "--max-time",
                "60",
                "-o",
                &temp_file.to_string_lossy(),
                &pin.image_url,
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .await
            .map_err(|e| {
                let _ = std::fs::remove_dir_all(&temp_dir);
                format!("Failed to download Pinterest image: {e}")
            })?;

        if !dl_output.status.success() || !temp_file.exists() {
            let _ = std::fs::remove_dir_all(&temp_dir);
            let err = String::from_utf8_lossy(&dl_output.stderr);
            return Err(format!("Pinterest image download failed: {}", err.trim()));
        }

        let raw_stem = request
            .title
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&pin.title);
        let dest_path = resolve_unique_output_path(&output_dir, raw_stem, ext, Some("pin"), false);

        if std::fs::rename(&temp_file, &dest_path).is_err() {
            std::fs::copy(&temp_file, &dest_path).map_err(|e| {
                let _ = std::fs::remove_dir_all(&temp_dir);
                format!("Failed moving Pinterest image to output folder: {e}")
            })?;
        }
        let _ = std::fs::remove_dir_all(&temp_dir);

        let size_bytes = std::fs::metadata(&dest_path).map(|m| m.len()).unwrap_or(0);
        let file_name = dest_path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let file_path_str = dest_path.to_string_lossy().to_string();

        let saved = SavedFileRecord {
            item_id: format!("{}-image", request.job_id),
            format_id: "image".to_string(),
            format_label: format_label.clone(),
            file_name,
            file_path: file_path_str.clone(),
            size_bytes,
        };

        let _ = app.emit(
            "download-progress",
            DownloadProgressEvent {
                job_id: request.job_id.clone(),
                format_id: "image".to_string(),
                format_label,
                format_index: 1,
                total_formats: 1,
                percent: 100.0,
                overall_percent: 100.0,
                speed: "Done".to_string(),
                eta: "00:00".to_string(),
                downloaded_bytes: Some(size_bytes),
                total_bytes: Some(size_bytes),
                status: "completed".to_string(),
                message: "Saved Pinterest image.".to_string(),
                output_path: Some(file_path_str),
            },
        );

        return Ok(DownloadBatchResult {
            job_id: request.job_id,
            saved_files: vec![saved],
            cancelled: false,
            errors: Vec::new(),
        });
    }

    // Ensure "original" always executes before "mp4" if both are selected so the
    // untouched Original keeps its native filename and MP4 appends "_h264.mp4" if needed.
    let mut ordered_formats = request.formats.clone();
    if let Some(orig_pos) = ordered_formats.iter().position(|f| f == "original") {
        if orig_pos > 0 {
            let orig = ordered_formats.remove(orig_pos);
            ordered_formats.insert(0, orig);
        }
    }

    let both_original_and_mp4 = ordered_formats.iter().any(|f| f == "original")
        && ordered_formats.iter().any(|f| f == "mp4");
    let mut original_was_mp4 = false;

    let total_formats = ordered_formats.len();
    let mut saved_files: Vec<SavedFileRecord> = Vec::new();
    let mut errors: Vec<String> = Vec::new();

    for (idx, format_id) in ordered_formats.iter().enumerate() {
        if state.download_cancelled.load(Ordering::SeqCst) {
            break;
        }

        let format_index = idx + 1;
        let format_label = format_display_label(format_id).to_string();
        let is_forced_mp4_transcode = format_id == "mp4";

        let _ = app.emit(
            "download-progress",
            DownloadProgressEvent {
                job_id: request.job_id.clone(),
                format_id: format_id.clone(),
                format_label: format_label.clone(),
                format_index,
                total_formats,
                percent: 0.0,
                overall_percent: ((idx as f64) / (total_formats as f64)) * 100.0,
                speed: "--".to_string(),
                eta: "--:--".to_string(),
                downloaded_bytes: None,
                total_bytes: None,
                status: "starting".to_string(),
                message: format!("Initializing {format_label} ({format_index}/{total_formats})..."),
                output_path: None,
            },
        );

        let temp_dir = create_staging_dir(&output_dir, &format!("loader-no-8-dl-{idx}"))?;
        let args = build_yt_dlp_args(&url, format_id, &request.resolution, &temp_dir);

        let mut child = match silent_command("yt-dlp")
            .args(&args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
        {
            Ok(c) => c,
            Err(e) => {
                let _ = std::fs::remove_dir_all(&temp_dir);
                return Err(format!("Failed to start yt-dlp: {e}"));
            }
        };

        {
            let mut pid_guard = state.download_pid.lock().await;
            *pid_guard = child.id();
        }

        let (tx, mut rx) = mpsc::unbounded_channel::<(bool, String)>();

        if let Some(stdout) = child.stdout.take() {
            let tx_out = tx.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stdout).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let _ = tx_out.send((false, line));
                }
            });
        }

        if let Some(stderr) = child.stderr.take() {
            let tx_err = tx.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let _ = tx_err.send((true, line));
                }
            });
        }
        drop(tx);

        let mut last_stderr = String::new();
        let mut current_percent: f64 = 0.0;

        while let Some((is_err, line)) = rx.recv().await {
            if state.download_cancelled.load(Ordering::SeqCst) {
                let _ = child.start_kill();
                break;
            }

            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }

            if is_err {
                last_stderr = trimmed.to_string();
                continue;
            }

            if let Some(rest) = trimmed.strip_prefix("L8PROG|") {
                let parts: Vec<&str> = rest.split('|').collect();
                if parts.len() >= 6 {
                    if let Some(pct) = parse_percent_str(parts[0]) {
                        let raw_pct = pct.clamp(0.0, 100.0);
                        // Scale download phase to 0..65% when an H.264 transcode follows
                        current_percent = if is_forced_mp4_transcode {
                            raw_pct * 0.65
                        } else {
                            raw_pct
                        };
                    }
                    let speed_raw = parts[1].trim();
                    let eta_raw = parts[2].trim();
                    let speed = if speed_raw.is_empty()
                        || speed_raw == "Unknown B/s"
                        || speed_raw == "NA"
                    {
                        "--".to_string()
                    } else {
                        speed_raw.to_string()
                    };
                    let eta = if eta_raw.is_empty() || eta_raw == "Unknown" || eta_raw == "NA" {
                        "--:--".to_string()
                    } else {
                        eta_raw.to_string()
                    };
                    let downloaded_bytes = parse_u64_opt(parts[3]);
                    let total_bytes = parse_u64_opt(parts[4]).or_else(|| parse_u64_opt(parts[5]));

                    let overall = (((idx as f64) + (current_percent / 100.0))
                        / (total_formats as f64))
                        * 100.0;

                    let _ = app.emit(
                        "download-progress",
                        DownloadProgressEvent {
                            job_id: request.job_id.clone(),
                            format_id: format_id.clone(),
                            format_label: format_label.clone(),
                            format_index,
                            total_formats,
                            percent: current_percent,
                            overall_percent: overall.clamp(0.0, 99.5),
                            speed,
                            eta,
                            downloaded_bytes,
                            total_bytes,
                            status: "downloading".to_string(),
                            message: format!(
                                "Downloading {format_label} ({format_index}/{total_formats})"
                            ),
                            output_path: None,
                        },
                    );
                }
            } else if trimmed.starts_with("[ExtractAudio]")
                || trimmed.starts_with("[Merger]")
                || trimmed.starts_with("[VideoConvertor]")
                || trimmed.starts_with("[VideoRemuxer]")
                || trimmed.starts_with("[EmbedThumbnail]")
                || trimmed.starts_with("[Metadata]")
            {
                let mux_pct = if is_forced_mp4_transcode { 65.0 } else { 97.0 };
                let overall = (((idx as f64) + (mux_pct / 100.0)) / (total_formats as f64)) * 100.0;
                let _ = app.emit(
                    "download-progress",
                    DownloadProgressEvent {
                        job_id: request.job_id.clone(),
                        format_id: format_id.clone(),
                        format_label: format_label.clone(),
                        format_index,
                        total_formats,
                        percent: mux_pct,
                        overall_percent: overall.clamp(0.0, 99.5),
                        speed: "FFmpeg".to_string(),
                        eta: "00:01".to_string(),
                        downloaded_bytes: None,
                        total_bytes: None,
                        status: "postprocessing".to_string(),
                        message: format!("Muxing {format_label}..."),
                        output_path: None,
                    },
                );
            }
        }

        let status_res = child.wait().await;
        {
            let mut pid_guard = state.download_pid.lock().await;
            *pid_guard = None;
        }

        if state.download_cancelled.load(Ordering::SeqCst) {
            let _ = std::fs::remove_dir_all(&temp_dir);
            let _ = app.emit(
                "download-progress",
                DownloadProgressEvent {
                    job_id: request.job_id.clone(),
                    format_id: format_id.clone(),
                    format_label,
                    format_index,
                    total_formats,
                    percent: current_percent,
                    overall_percent: ((idx as f64) / (total_formats as f64)) * 100.0,
                    speed: "--".to_string(),
                    eta: "--:--".to_string(),
                    downloaded_bytes: None,
                    total_bytes: None,
                    status: "cancelled".to_string(),
                    message: "Download cancelled by user.".to_string(),
                    output_path: None,
                },
            );
            return Ok(DownloadBatchResult {
                job_id: request.job_id,
                saved_files,
                cancelled: true,
                errors,
            });
        }

        match status_res {
            Ok(exit) if exit.success() => {
                let mut produced = collect_completed_files(&temp_dir);
                if produced.is_empty() {
                    errors.push(format!(
                        "{format_label}: Download finished, but no output file was produced."
                    ));
                } else {
                    // When "mp4" is selected, ALWAYS force FFmpeg H.264/AAC +faststart transcode
                    if is_forced_mp4_transcode {
                        let mut transcoded_files = Vec::new();
                        let mut transcode_failed = false;

                        for raw_file in produced {
                            let _ = app.emit(
                                "download-progress",
                                DownloadProgressEvent {
                                    job_id: request.job_id.clone(),
                                    format_id: format_id.clone(),
                                    format_label: format_label.clone(),
                                    format_index,
                                    total_formats,
                                    percent: 65.0,
                                    overall_percent: (((idx as f64) + 0.65)
                                        / (total_formats as f64))
                                        * 100.0,
                                    speed: "FFmpeg".to_string(),
                                    eta: "--:--".to_string(),
                                    downloaded_bytes: None,
                                    total_bytes: None,
                                    status: "postprocessing".to_string(),
                                    message: format!(
                                        "Transcoding H.264 / AAC ({format_index}/{total_formats})..."
                                    ),
                                    output_path: None,
                                },
                            );

                            match transcode_to_compatible_mp4(
                                &app,
                                state.inner(),
                                &raw_file,
                                &temp_dir,
                                &request.job_id,
                                &format_label,
                                format_index,
                                total_formats,
                            )
                            .await
                            {
                                Ok(mp4_path) => transcoded_files.push(mp4_path),
                                Err(_err) if state.download_cancelled.load(Ordering::SeqCst) => {
                                    let _ = std::fs::remove_dir_all(&temp_dir);
                                    let _ = app.emit(
                                        "download-progress",
                                        DownloadProgressEvent {
                                            job_id: request.job_id.clone(),
                                            format_id: format_id.clone(),
                                            format_label,
                                            format_index,
                                            total_formats,
                                            percent: current_percent,
                                            overall_percent: ((idx as f64)
                                                / (total_formats as f64))
                                                * 100.0,
                                            speed: "--".to_string(),
                                            eta: "--:--".to_string(),
                                            downloaded_bytes: None,
                                            total_bytes: None,
                                            status: "cancelled".to_string(),
                                            message: "Download cancelled by user.".to_string(),
                                            output_path: None,
                                        },
                                    );
                                    return Ok(DownloadBatchResult {
                                        job_id: request.job_id,
                                        saved_files,
                                        cancelled: true,
                                        errors,
                                    });
                                }
                                Err(err) => {
                                    errors.push(format!("{format_label}: {err}"));
                                    transcode_failed = true;
                                }
                            }
                        }

                        if transcode_failed && transcoded_files.is_empty() {
                            let _ = std::fs::remove_dir_all(&temp_dir);
                            continue;
                        }
                        produced = transcoded_files;
                    }

                    for src_file in produced {
                        let stem = src_file
                            .file_stem()
                            .map(|s| s.to_string_lossy().to_string())
                            .or_else(|| request.title.clone())
                            .unwrap_or_else(|| "media".to_string());
                        let ext = src_file
                            .extension()
                            .map(|e| e.to_string_lossy().to_string())
                            .unwrap_or_else(|| format_id.clone());

                        if format_id == "original" && ext.eq_ignore_ascii_case("mp4") {
                            original_was_mp4 = true;
                        }

                        // Force `_h264.mp4` suffix if both Original and MP4 were queued and Original is `.mp4`
                        // (resolve_unique_output_path also appends `_h264` automatically on any existing `.mp4` collision)
                        let force_h264_suffix =
                            format_id == "mp4" && both_original_and_mp4 && original_was_mp4;

                        let dest_path = resolve_unique_output_path(
                            &output_dir,
                            &stem,
                            &ext,
                            Some(format_collision_suffix(format_id)),
                            force_h264_suffix,
                        );

                        if std::fs::rename(&src_file, &dest_path).is_err() {
                            std::fs::copy(&src_file, &dest_path).map_err(|e| {
                                format!("Failed moving file to output folder: {e}")
                            })?;
                            let _ = std::fs::remove_file(&src_file);
                        }

                        let size_bytes = std::fs::metadata(&dest_path)
                            .map(|m| m.len())
                            .unwrap_or(0);
                        let file_name = dest_path
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_default();
                        let file_path_str = dest_path.to_string_lossy().to_string();

                        saved_files.push(SavedFileRecord {
                            item_id: format!("{}-{format_id}", request.job_id),
                            format_id: format_id.clone(),
                            format_label: format_label.clone(),
                            file_name,
                            file_path: file_path_str.clone(),
                            size_bytes,
                        });

                        let _ = app.emit(
                            "download-progress",
                            DownloadProgressEvent {
                                job_id: request.job_id.clone(),
                                format_id: format_id.clone(),
                                format_label: format_label.clone(),
                                format_index,
                                total_formats,
                                percent: 100.0,
                                overall_percent: ((format_index as f64) / (total_formats as f64))
                                    * 100.0,
                                speed: "Done".to_string(),
                                eta: "00:00".to_string(),
                                downloaded_bytes: Some(size_bytes),
                                total_bytes: Some(size_bytes),
                                status: "format_completed".to_string(),
                                message: format!("Saved {format_label}"),
                                output_path: Some(file_path_str),
                            },
                        );
                    }
                }
            }
            Ok(_) => {
                let err_msg = if last_stderr.is_empty() {
                    format!("{format_label}: yt-dlp exited with an error.")
                } else {
                    format!(
                        "{format_label}: {}",
                        last_stderr.trim_start_matches("ERROR: ")
                    )
                };
                errors.push(err_msg.clone());
                let _ = app.emit(
                    "download-progress",
                    DownloadProgressEvent {
                        job_id: request.job_id.clone(),
                        format_id: format_id.clone(),
                        format_label,
                        format_index,
                        total_formats,
                        percent: current_percent,
                        overall_percent: ((format_index as f64) / (total_formats as f64)) * 100.0,
                        speed: "--".to_string(),
                        eta: "--:--".to_string(),
                        downloaded_bytes: None,
                        total_bytes: None,
                        status: "error".to_string(),
                        message: err_msg,
                        output_path: None,
                    },
                );
            }
            Err(e) => {
                errors.push(format!("{format_label}: Process wait error ({e})"));
            }
        }

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    let final_status = if saved_files.is_empty() && !errors.is_empty() {
        "error"
    } else {
        "completed"
    };

    let _ = app.emit(
        "download-progress",
        DownloadProgressEvent {
            job_id: request.job_id.clone(),
            format_id: "all".to_string(),
            format_label: "Batch".to_string(),
            format_index: total_formats,
            total_formats,
            percent: 100.0,
            overall_percent: 100.0,
            speed: "Done".to_string(),
            eta: "00:00".to_string(),
            downloaded_bytes: None,
            total_bytes: None,
            status: final_status.to_string(),
            message: if errors.is_empty() {
                format!("Completed {} format(s) successfully.", saved_files.len())
            } else {
                errors.join(" | ")
            },
            output_path: saved_files.last().map(|f| f.file_path.clone()),
        },
    );

    Ok(DownloadBatchResult {
        job_id: request.job_id,
        saved_files,
        cancelled: false,
        errors,
    })
}

#[tauri::command]
pub async fn cancel_download(state: State<'_, Arc<ProcessManager>>) -> Result<(), String> {
    state.cancel_download_tree().await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{extract_pinterest_pin_id, image_ext_from_url};

    #[test]
    fn parses_pinterest_pin_ids() {
        assert_eq!(
            extract_pinterest_pin_id("https://www.pinterest.com/pin/664281013778109217/"),
            Some("664281013778109217".to_string())
        );
        assert_eq!(
            extract_pinterest_pin_id("https://ru.pinterest.com/pin/my-cool-pin--2885187256207927/?mt=login"),
            Some("2885187256207927".to_string())
        );
        assert_eq!(
            extract_pinterest_pin_id("https://www.youtube.com/watch?v=dQw4w9WgXcQ"),
            None
        );
    }

    #[test]
    fn detects_image_extensions() {
        assert_eq!(
            image_ext_from_url("https://i.pinimg.com/originals/51/22/2f/test.png?foo=1"),
            "png"
        );
        assert_eq!(
            image_ext_from_url("https://i.pinimg.com/originals/ab/cd/ef/anim.gif"),
            "gif"
        );
    }
}
