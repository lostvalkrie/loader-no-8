use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};
use serde_json::Value;
use tauri::{AppHandle, Emitter, State};
use crate::models::{
    DownloadBatchResult, DownloadProgressEvent, DownloadRequest, MediaMetadata, ResolutionOption,
    SavedFileRecord, YoutubePickItem, YoutubePicksRequest,
};
use crate::utils::{
    bundled_ffmpeg_dir, create_staging_dir, format_duration, format_eta_seconds,
    move_staged_file, resolve_unique_output_path, silent_command, silent_command_path,
    spawn_process_line_reader, FfmpegProgressState, ProcessManager,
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

async fn curl_output(args: &[&str]) -> Result<Vec<u8>, String> {
    let output = silent_command_path(curl_binary())
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .await
        .map_err(|e| format!("Failed to run curl: {e}"))?;

    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if err.is_empty() {
            "curl request failed".to_string()
        } else {
            err
        });
    }

    Ok(output.stdout)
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

    if let Ok(stdout) = curl_output(&[
        "-sIL",
        "--max-time",
        "10",
        "-o",
        null_sink,
        "-w",
        "%{url_effective}",
        trimmed,
    ])
    .await
    {
        let effective = String::from_utf8_lossy(&stdout).trim().to_string();
        if effective.starts_with("http://") || effective.starts_with("https://") {
            return effective;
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

    let stdout = curl_output(&[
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
    .await
    .map_err(|e| format!("Pinterest request failed: {e}"))?;

    let parsed: Value = serde_json::from_slice(&stdout)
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

fn is_lossless_acodec(codec: &str) -> bool {
    let lower = codec.trim().to_ascii_lowercase();
    matches!(lower.as_str(), "flac" | "alac" | "wav" | "aiff") || lower.starts_with("pcm_")
}

fn format_codec_display(codec: &str) -> String {
    let base = codec.split('.').next().unwrap_or(codec).trim();
    match base.to_ascii_lowercase().as_str() {
        "mp4a" => "AAC".to_string(),
        other => other.to_ascii_uppercase(),
    }
}

fn extract_audio_quality_info(json: &Value) -> (Option<String>, bool) {
    let mut best_lossless: Option<String> = None;
    let mut best_lossy: Option<(u8, f64, String)> = None;

    if let Some(formats) = json.get("formats").and_then(|v| v.as_array()) {
        for fmt in formats {
            let acodec = fmt.get("acodec").and_then(|v| v.as_str()).unwrap_or("none");
            if acodec == "none" || acodec.trim().is_empty() {
                continue;
            }
            if is_lossless_acodec(acodec) {
                best_lossless = Some(format!("{} · Lossless", format_codec_display(acodec)));
                break;
            }
            let vcodec = fmt.get("vcodec").and_then(|v| v.as_str()).unwrap_or("none");
            let audio_only_rank: u8 = if vcodec == "none" { 1 } else { 0 };
            let abr = fmt
                .get("abr")
                .and_then(|v| v.as_f64())
                .or_else(|| {
                    if vcodec == "none" {
                        fmt.get("tbr").and_then(|v| v.as_f64())
                    } else {
                        None
                    }
                })
                .unwrap_or(0.0);
            let label = format_codec_display(acodec);
            let replace = match &best_lossy {
                None => true,
                Some((r, b, _)) => (audio_only_rank, abr) > (*r, *b),
            };
            if replace {
                best_lossy = Some((audio_only_rank, abr, label));
            }
        }
    }

    if let Some(lossless) = best_lossless {
        return (Some(lossless), true);
    }

    if let Some((_, abr, label)) = best_lossy {
        let summary = if abr > 0.0 {
            format!("{label} · {} kbps", abr.round() as u32)
        } else {
            label
        };
        return (Some(summary), false);
    }

    if let Some(acodec) = json
        .get("acodec")
        .and_then(|v| v.as_str())
        .filter(|s| *s != "none" && !s.trim().is_empty())
    {
        let display = format_codec_display(acodec);
        if is_lossless_acodec(acodec) {
            return (Some(format!("{display} · Lossless")), true);
        }
        let abr = json.get("abr").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let summary = if abr > 0.0 {
            format!("{display} · {} kbps", abr.round() as u32)
        } else {
            display
        };
        return (Some(summary), false);
    }

    (None, false)
}

fn strip_bracket_segments(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut paren_depth: usize = 0;
    let mut bracket_depth: usize = 0;
    for ch in raw.chars() {
        match ch {
            '(' => paren_depth += 1,
            ')' => paren_depth = paren_depth.saturating_sub(1),
            '[' => bracket_depth += 1,
            ']' => bracket_depth = bracket_depth.saturating_sub(1),
            _ if paren_depth == 0 && bracket_depth == 0 => out.push(ch),
            _ => {}
        }
    }
    out
}

fn normalize_search_tokens(raw: &str) -> Vec<String> {
    let stripped = strip_bracket_segments(raw);
    let noise = [
        "official", "video", "audio", "lyrics", "lyric", "visualizer", "hd", "hq", "4k", "mv",
        "remastered", "remaster", "feat", "ft", "topic",
    ];
    let mut tokens: Vec<String> = Vec::new();
    for part in stripped.split(|c: char| !c.is_alphanumeric()) {
        let low = part.to_lowercase();
        if low.chars().count() < 2 || noise.contains(&low.as_str()) {
            continue;
        }
        if !tokens.contains(&low) {
            tokens.push(low);
        }
    }
    tokens
}

fn percent_encode_path_segment(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for byte in s.as_bytes() {
        let ch = *byte as char;
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | '~') {
            out.push(ch);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn parse_archive_duration_secs(val: Option<&Value>) -> Option<f64> {
    let v = val?;
    if let Some(num) = v.as_f64() {
        return (num > 0.0).then_some(num);
    }
    let s = v.as_str()?.trim();
    if let Ok(num) = s.parse::<f64>() {
        return (num > 0.0).then_some(num);
    }
    let parts: Vec<&str> = s.split(':').collect();
    match parts.len() {
        2 => {
            let m = parts[0].parse::<f64>().ok()?;
            let sec = parts[1].parse::<f64>().ok()?;
            Some(m * 60.0 + sec)
        }
        3 => {
            let h = parts[0].parse::<f64>().ok()?;
            let m = parts[1].parse::<f64>().ok()?;
            let sec = parts[2].parse::<f64>().ok()?;
            Some(h * 3600.0 + m * 60.0 + sec)
        }
        _ => None,
    }
}

async fn try_find_archive_org_flac_url(
    title: &str,
    uploader: Option<&str>,
    duration_secs: Option<f64>,
) -> Option<(String, String)> {
    let title_tokens = normalize_search_tokens(title);
    if title_tokens.len() < 2 {
        return None;
    }

    let mut query_terms: Vec<String> = title_tokens.iter().take(5).cloned().collect();
    if let Some(up) = uploader {
        for tok in normalize_search_tokens(up).into_iter().take(2) {
            if !query_terms.contains(&tok) {
                query_terms.push(tok);
            }
        }
    }

    let term_clause = query_terms
        .iter()
        .map(|t| format!("title:{t}"))
        .collect::<Vec<_>>()
        .join(" AND ");
    let lucene_query = format!(
        "mediatype:audio AND format:FLAC AND -access-restricted-item:true AND ({term_clause})"
    );

    let search_stdout = curl_output(&[
        "-sS",
        "-G",
        "--max-time",
        "6",
        "https://archive.org/advancedsearch.php",
        "--data-urlencode",
        &format!("q={lucene_query}"),
        "--data-urlencode",
        "fl[]=identifier",
        "--data-urlencode",
        "fl[]=title",
        "--data-urlencode",
        "rows=4",
        "--data-urlencode",
        "output=json",
    ])
    .await
    .ok()?;

    let search_json: Value = serde_json::from_slice(&search_stdout).ok()?;
    let docs = search_json
        .get("response")
        .and_then(|r| r.get("docs"))
        .and_then(|d| d.as_array())?;

    let mut handles = Vec::new();
    for doc in docs.iter().take(3) {
        let Some(identifier) = doc.get("identifier").and_then(|v| v.as_str()) else {
            continue;
        };
        let identifier = identifier.to_string();
        let item_title = doc
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_lowercase();
        let tokens = title_tokens.clone();

        handles.push(tokio::spawn(async move {
            let files_url = format!("https://archive.org/metadata/{identifier}/files");
            let files_stdout = curl_output(&["-sS", "--max-time", "6", &files_url])
                .await
                .ok()?;
            let files_json: Value = serde_json::from_slice(&files_stdout).ok()?;
            let files = files_json.get("result").and_then(|r| r.as_array())?;

            for file in files {
                let source = file.get("source").and_then(|v| v.as_str()).unwrap_or("");
                let format = file.get("format").and_then(|v| v.as_str()).unwrap_or("");
                let name = file.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let is_private = file
                    .get("private")
                    .and_then(|v| v.as_str())
                    .map(|s| s.eq_ignore_ascii_case("true"))
                    .unwrap_or(false);

                if is_private
                    || source != "original"
                    || (!format.eq_ignore_ascii_case("flac")
                        && !name.to_ascii_lowercase().ends_with(".flac"))
                {
                    continue;
                }

                if let Some(target_dur) = duration_secs.filter(|&d| d > 5.0) {
                    let Some(file_dur) = parse_archive_duration_secs(file.get("length")) else {
                        continue;
                    };
                    if (file_dur - target_dur).abs() > 8.0 {
                        continue;
                    }
                }

                let file_title = file
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_lowercase();
                let hay = format!("{} {} {}", item_title, file_title, name.to_lowercase());
                if !tokens.iter().all(|tok| hay.contains(tok.as_str())) {
                    continue;
                }

                let encoded_name = name
                    .split('/')
                    .map(percent_encode_path_segment)
                    .collect::<Vec<_>>()
                    .join("/");
                return Some(format!(
                    "https://archive.org/download/{identifier}/{encoded_name}"
                ));
            }
            None
        }));
    }

    for handle in handles {
        if let Ok(Some(dl_url)) = handle.await {
            return Some((dl_url, title.to_string()));
        }
    }

    None
}

async fn probe_is_flac_audio(file_path: &Path) -> bool {
    let Ok(output) = silent_command("ffprobe")
        .args([
            "-v",
            "quiet",
            "-print_format",
            "json",
            "-show_streams",
            &file_path.to_string_lossy(),
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .await
    else {
        return false;
    };

    if !output.status.success() {
        return false;
    }

    let Ok(json) = serde_json::from_slice::<Value>(&output.stdout) else {
        return false;
    };

    json.get("streams")
        .and_then(|s| s.as_array())
        .map(|streams| {
            streams.iter().any(|st| {
                st.get("codec_type").and_then(|v| v.as_str()) == Some("audio")
                    && st
                        .get("codec_name")
                        .and_then(|v| v.as_str())
                        .map(|c| c.eq_ignore_ascii_case("flac"))
                        .unwrap_or(false)
            })
        })
        .unwrap_or(false)
}

#[allow(clippy::too_many_arguments)]
async fn try_download_archive_org_flac(
    state: &Arc<ProcessManager>,
    title: &str,
    uploader: Option<&str>,
    duration_secs: Option<f64>,
    output_dir: &Path,
    job_id: &str,
) -> Result<Option<SavedFileRecord>, String> {
    let Some((dl_url, raw_stem)) =
        try_find_archive_org_flac_url(title, uploader, duration_secs).await
    else {
        return Ok(None);
    };

    if state.download_cancelled.load(Ordering::SeqCst) {
        return Err("Cancelled".to_string());
    }

    let temp_dir = create_staging_dir(output_dir, "loader-no-8-flac")?;
    let temp_file = temp_dir.join("original.flac");

    let mut child = match silent_command_path(curl_binary())
        .args(["-fL", "--max-time", "120", "-o"])
        .arg(&temp_file)
        .arg(&dl_url)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(c) => c,
        Err(_) => {
            let _ = std::fs::remove_dir_all(&temp_dir);
            return Ok(None);
        }
    };

    {
        let mut pid_guard = state.download_pid.lock().await;
        *pid_guard = child.id();
    }

    let wait_res = child.wait().await;
    {
        let mut pid_guard = state.download_pid.lock().await;
        *pid_guard = None;
    }

    if state.download_cancelled.load(Ordering::SeqCst) {
        let _ = std::fs::remove_dir_all(&temp_dir);
        return Err("Cancelled".to_string());
    }

    let ok_dl = wait_res.map(|s| s.success()).unwrap_or(false) && temp_file.is_file();
    if !ok_dl || !probe_is_flac_audio(&temp_file).await {
        let _ = std::fs::remove_dir_all(&temp_dir);
        return Ok(None);
    }

    let dest_path = resolve_unique_output_path(output_dir, &raw_stem, "flac", Some("orig"), false);
    let size_bytes = match move_staged_file(&temp_file, &dest_path) {
        Ok(bytes) => bytes,
        Err(_) => {
            let _ = std::fs::remove_dir_all(&temp_dir);
            return Ok(None);
        }
    };
    let _ = std::fs::remove_dir_all(&temp_dir);

    let file_name = dest_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let file_path_str = dest_path.to_string_lossy().to_string();

    Ok(Some(SavedFileRecord {
        item_id: format!("{job_id}-flac"),
        format_id: "flac".to_string(),
        format_label: "FLAC (ORIGINAL)".to_string(),
        file_name,
        file_path: file_path_str,
        size_bytes,
    }))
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

const COOKIE_BROWSER_ORDER: &[&str] = &[
    "zen",
    "firefox",
    "brave",
    "chrome",
    "edge",
    "vivaldi",
    "opera",
    "chromium",
];

fn env_path(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn browser_profile_candidates(browser: &str) -> Vec<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let appdata = env_path("APPDATA");
        let local_appdata = env_path("LOCALAPPDATA");
        let candidate = match browser {
            "zen" => appdata.map(|p| p.join("zen")),
            "firefox" => appdata.map(|p| p.join("Mozilla").join("Firefox")),
            "chrome" => local_appdata.map(|p| p.join("Google").join("Chrome").join("User Data")),
            "edge" => local_appdata.map(|p| p.join("Microsoft").join("Edge").join("User Data")),
            "brave" => local_appdata.map(|p| {
                p.join("BraveSoftware")
                    .join("Brave-Browser")
                    .join("User Data")
            }),
            "vivaldi" => local_appdata.map(|p| p.join("Vivaldi").join("User Data")),
            "opera" => appdata.map(|p| p.join("Opera Software").join("Opera Stable")),
            "chromium" => local_appdata.map(|p| p.join("Chromium").join("User Data")),
            _ => None,
        };
        return candidate.into_iter().collect();
    }

    #[cfg(target_os = "macos")]
    {
        let app_support = env_path("HOME").map(|p| p.join("Library").join("Application Support"));
        let candidate = match browser {
            "zen" => app_support.map(|p| p.join("zen")),
            "firefox" => app_support.map(|p| p.join("Firefox")),
            "chrome" => app_support.map(|p| p.join("Google").join("Chrome")),
            "edge" => app_support.map(|p| p.join("Microsoft Edge")),
            "brave" => app_support.map(|p| p.join("BraveSoftware").join("Brave-Browser")),
            "vivaldi" => app_support.map(|p| p.join("Vivaldi")),
            "opera" => app_support.map(|p| p.join("com.operasoftware.Opera")),
            "chromium" => app_support.map(|p| p.join("Chromium")),
            _ => None,
        };
        return candidate.into_iter().collect();
    }

    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        let home = env_path("HOME");
        let xdg_config = env_path("XDG_CONFIG_HOME")
            .or_else(|| home.as_ref().map(|h| h.join(".config")));
        let mut dirs = Vec::new();
        match browser {
            "zen" => {
                if let Some(cfg) = &xdg_config {
                    dirs.push(cfg.join("zen"));
                }
                if let Some(h) = &home {
                    dirs.push(h.join(".zen"));
                    dirs.push(h.join(".var/app/app.zen_browser.zen/.zen"));
                }
            }
            "firefox" => {
                if let Some(h) = &home {
                    dirs.push(h.join(".mozilla/firefox"));
                    dirs.push(h.join(".var/app/org.mozilla.firefox/.mozilla/firefox"));
                    dirs.push(h.join("snap/firefox/common/.mozilla/firefox"));
                }
            }
            "chrome" => {
                if let Some(cfg) = &xdg_config {
                    dirs.push(cfg.join("google-chrome"));
                }
            }
            "edge" => {
                if let Some(cfg) = &xdg_config {
                    dirs.push(cfg.join("microsoft-edge"));
                }
            }
            "brave" => {
                if let Some(cfg) = &xdg_config {
                    dirs.push(cfg.join("BraveSoftware/Brave-Browser"));
                }
            }
            "vivaldi" => {
                if let Some(cfg) = &xdg_config {
                    dirs.push(cfg.join("vivaldi"));
                }
            }
            "opera" => {
                if let Some(cfg) = &xdg_config {
                    dirs.push(cfg.join("opera"));
                }
            }
            "chromium" => {
                if let Some(cfg) = &xdg_config {
                    dirs.push(cfg.join("chromium"));
                }
            }
            _ => {}
        }
        dirs
    }
}

fn detect_installed_browsers() -> Vec<String> {
    COOKIE_BROWSER_ORDER
        .iter()
        .filter(|id| browser_profile_candidates(id).iter().any(|p| p.is_dir()))
        .map(|id| (*id).to_string())
        .collect()
}

fn normalize_cookie_browser(raw: Option<&str>) -> Option<&'static str> {
    let lower = raw?.trim().to_ascii_lowercase();
    match lower.as_str() {
        "auto" => Some("auto"),
        "zen" => Some("zen"),
        "firefox" => Some("firefox"),
        "chrome" => Some("chrome"),
        "edge" => Some("edge"),
        "brave" => Some("brave"),
        "opera" => Some("opera"),
        "vivaldi" => Some("vivaldi"),
        "chromium" => Some("chromium"),
        _ => None,
    }
}

fn resolve_cookie_browser_spec(browser: &str) -> Option<String> {
    match browser {
        "auto" => detect_installed_browsers()
            .into_iter()
            .next()
            .and_then(|first| resolve_cookie_browser_spec(&first)),
        "zen" => browser_profile_candidates("zen")
            .into_iter()
            .find(|p| p.is_dir())
            .map(|p| format!("firefox:{}", p.display())),
        "firefox" => {
            let candidates = browser_profile_candidates("firefox");
            if let Some(existing) = candidates.iter().find(|p| p.is_dir()) {
                let is_flatpak_or_snap = existing.to_string_lossy().contains(".var/app")
                    || existing.to_string_lossy().contains("/snap/");
                if is_flatpak_or_snap {
                    return Some(format!("firefox:{}", existing.display()));
                }
            }
            Some("firefox".to_string())
        }
        "chrome" | "edge" | "brave" | "opera" | "vivaldi" | "chromium" => {
            Some(browser.to_string())
        }
        _ => None,
    }
}

fn has_cookie_source(cookie_browser: Option<&str>, cookie_file: Option<&str>) -> bool {
    if cookie_file
        .map(str::trim)
        .is_some_and(|s| !s.is_empty())
    {
        return true;
    }
    match normalize_cookie_browser(cookie_browser) {
        Some("auto") => !detect_installed_browsers().is_empty(),
        Some(_) => true,
        None => false,
    }
}

fn needs_cookie_fallback(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    lower.contains("sign in")
        || lower.contains("login")
        || lower.contains("members-only")
        || lower.contains("private video")
        || lower.contains("confirm you're not a bot")
        || lower.contains("cookies")
        || lower.contains("age-restricted")
        || lower.contains("inappropriate for some users")
}

fn append_cookie_args(
    args: &mut Vec<String>,
    cookie_browser: Option<&str>,
    cookie_file: Option<&str>,
) {
    if let Some(file) = cookie_file.map(str::trim).filter(|s| !s.is_empty()) {
        args.extend(["--cookies".into(), file.to_string()]);
        return;
    }
    if let Some(spec) = normalize_cookie_browser(cookie_browser).and_then(resolve_cookie_browser_spec) {
        args.extend(["--cookies-from-browser".into(), spec]);
    }
}

fn youtube_feed_target(feed: &str) -> Option<&'static str> {
    match feed.trim().to_ascii_lowercase().as_str() {
        "rec" | "recommended" => Some(":ytrec"),
        "liked" | "fav" => Some(":ytfav"),
        "watch_later" | "wl" => Some(":ytwatchlater"),
        "subs" | "subscriptions" => Some(":ytsubs"),
        "mix" => Some("https://www.youtube.com/playlist?list=RDMM"),
        _ => None,
    }
}

fn format_yt_dlp_stderr(stderr: &[u8], fallback: &str) -> String {
    let text = String::from_utf8_lossy(stderr);
    if text.contains("Extracted 0 cookies") || text.contains("Login details are needed") {
        return "No active YouTube cookies found in the selected browser. Open YouTube there or pick cookies.txt.".to_string();
    }
    let err_line = text
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or(fallback);
    err_line.trim_start_matches("ERROR: ").to_string()
}

fn parse_youtube_picks_json(raw: &str, limit: usize) -> Result<Vec<YoutubePickItem>, String> {
    let json: Value = serde_json::from_str(raw.trim()).or_else(|_| {
        let first_json_line = raw
            .lines()
            .find(|line| line.trim_start().starts_with('{'))
            .ok_or_else(|| "yt-dlp returned an empty playlist response.".to_string())?;
        serde_json::from_str(first_json_line)
            .map_err(|e| format!("Failed to parse YouTube feed JSON: {e}"))
    })?;
    let entries = json
        .get("entries")
        .and_then(|v| v.as_array())
        .map(|v| v.as_slice())
        .unwrap_or(&[]);

    let mut items = Vec::new();
    for entry in entries.iter().take(limit) {
        let Some(id) = entry
            .get("id")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let title = entry
            .get("title")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Untitled Video")
            .to_string();
        if title == "[Deleted video]" || title == "[Private video]" {
            continue;
        }
        let url = entry
            .get("url")
            .and_then(|v| v.as_str())
            .filter(|u| u.starts_with("http://") || u.starts_with("https://"))
            .map(|u| u.to_string())
            .unwrap_or_else(|| format!("https://www.youtube.com/watch?v={id}"));
        let channel = entry
            .get("channel")
            .or_else(|| entry.get("uploader"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string());
        let duration_secs = entry.get("duration").and_then(|v| v.as_f64());
        let duration_formatted = format_duration(duration_secs);
        let thumbnail = entry
            .get("thumbnails")
            .and_then(|v| v.as_array())
            .and_then(|arr| arr.last())
            .and_then(|t| t.get("url"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .or_else(|| Some(format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg")));

        items.push(YoutubePickItem {
            id: id.to_string(),
            title,
            url,
            channel,
            duration_formatted,
            thumbnail,
        });
    }
    Ok(items)
}

#[tauri::command]
pub fn detect_cookie_browsers() -> Vec<String> {
    detect_installed_browsers()
}

async fn run_yt_dlp_picks(
    target: &str,
    limit: u32,
    cookie_browser: Option<&str>,
    cookie_file: Option<&str>,
) -> Result<Vec<YoutubePickItem>, String> {
    let limit_str = limit.to_string();
    let mut args: Vec<String> = vec![
        "--dump-single-json".into(),
        "--flat-playlist".into(),
        "--playlist-end".into(),
        limit_str,
        "--no-warnings".into(),
        "--socket-timeout".into(),
        "15".into(),
        "--encoding".into(),
        "utf-8".into(),
    ];
    append_cookie_args(&mut args, cookie_browser, cookie_file);
    args.push(target.to_string());

    let output = silent_command("yt-dlp")
        .args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .await
        .map_err(|e| format!("Failed to execute yt-dlp ({e})."))?;

    if !output.status.success() {
        return Err(format_yt_dlp_stderr(
            &output.stderr,
            "Could not load YouTube account feed.",
        ));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_youtube_picks_json(&stdout, limit as usize)
}

#[tauri::command]
pub async fn fetch_youtube_picks(
    request: YoutubePicksRequest,
) -> Result<Vec<YoutubePickItem>, String> {
    let target = youtube_feed_target(&request.feed)
        .ok_or_else(|| "Unsupported YouTube feed preset.".to_string())?;
    let limit = request.limit.unwrap_or(5).clamp(1, 15);
    let has_cookie_file = request
        .cookie_file
        .as_deref()
        .map(str::trim)
        .is_some_and(|s| !s.is_empty());
    let browser = normalize_cookie_browser(request.cookie_browser.as_deref());

    if has_cookie_file {
        return run_yt_dlp_picks(target, limit, None, request.cookie_file.as_deref()).await;
    }

    match browser {
        Some("auto") => {
            let detected = detect_installed_browsers();
            if detected.is_empty() {
                return Err(
                    "No installed browsers detected. Pick cookies.txt or sign in to YouTube in Zen/Firefox/Chrome."
                        .to_string(),
                );
            }
            let mut last_err = None;
            let mut saw_empty_ok = false;
            for candidate in detected {
                match run_yt_dlp_picks(target, limit, Some(&candidate), None).await {
                    Ok(items) if !items.is_empty() => return Ok(items),
                    Ok(_) => saw_empty_ok = true,
                    Err(err) => last_err = Some(err),
                }
            }
            if saw_empty_ok {
                return Ok(Vec::new());
            }
            Err(last_err.unwrap_or_else(|| {
                "No signed-in YouTube session found in detected browsers. Try cookies.txt."
                    .to_string()
            }))
        }
        Some(specific) => run_yt_dlp_picks(target, limit, Some(specific), None).await,
        None => Err("Select a browser session or cookies.txt file first.".to_string()),
    }
}

#[tauri::command]
pub async fn fetch_url_metadata(
    url: String,
    cookie_browser: Option<String>,
    cookie_file: Option<String>,
) -> Result<MediaMetadata, String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err("Please enter a valid media URL.".to_string());
    }

    let resolved_url = resolve_pinterest_url(trimmed).await;
    let trimmed = resolved_url.as_str();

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
            audio_summary: None,
            is_lossless_audio: false,
            resolutions: vec![ResolutionOption {
                id: "best".to_string(),
                label: res_label,
                height: pin.height.map(|h| h as u32),
                fps: None,
                approx_size_bytes: None,
            }],
        });
    }

    let build_meta_args = |browser: Option<&str>, file: Option<&str>| {
        let mut args: Vec<String> = vec![
            "--dump-json".into(),
            "--no-playlist".into(),
            "--no-warnings".into(),
            "--socket-timeout".into(),
            "15".into(),
            "--encoding".into(),
            "utf-8".into(),
        ];
        append_cookie_args(&mut args, browser, file);
        args.push(trimmed.to_string());
        args
    };

    let mut output = silent_command("yt-dlp")
        .args(build_meta_args(None, None))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .await
        .map_err(|e| {
            format!("Failed to execute yt-dlp. Ensure yt-dlp is installed and in PATH ({e}).")
        })?;

    if !output.status.success()
        && has_cookie_source(cookie_browser.as_deref(), cookie_file.as_deref())
        && needs_cookie_fallback(&String::from_utf8_lossy(&output.stderr))
    {
        output = silent_command("yt-dlp")
            .args(build_meta_args(
                cookie_browser.as_deref(),
                cookie_file.as_deref(),
            ))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .await
            .map_err(|e| {
                format!("Failed to execute yt-dlp. Ensure yt-dlp is installed and in PATH ({e}).")
            })?;
    }

    if !output.status.success() {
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
    let (audio_summary, is_lossless_audio) = extract_audio_quality_info(&json);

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
        audio_summary,
        is_lossless_audio,
        resolutions,
    })
}

fn build_yt_dlp_args(
    url: &str,
    format_id: &str,
    resolution: &str,
    temp_dir: &Path,
    cookie_browser: Option<&str>,
    cookie_file: Option<&str>,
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
                "ba[acodec=flac]/ba[acodec=wav]/ba[acodec=alac]/ba/b".into(),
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

    append_cookie_args(&mut args, cookie_browser, cookie_file);
    args.push(url.to_string());
    args
}

async fn probe_mp4_stream_info(file_path: &Path) -> (Option<f64>, bool) {
    let Ok(output) = silent_command("ffprobe")
        .args([
            "-v",
            "quiet",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
            &file_path.to_string_lossy(),
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .await
    else {
        return (None, false);
    };

    if !output.status.success() {
        return (None, false);
    }

    let Ok(json) = serde_json::from_slice::<Value>(&output.stdout) else {
        return (None, false);
    };

    let duration = json
        .get("format")
        .and_then(|f| f.get("duration"))
        .and_then(|d| d.as_str())
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|&d| d > 0.0);

    let mut has_h264 = false;
    let mut audio_compatible = true;

    if let Some(streams) = json.get("streams").and_then(|s| s.as_array()) {
        for stream in streams {
            let codec_type = stream
                .get("codec_type")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let codec_name = stream
                .get("codec_name")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if codec_type == "video" {
                let attached = stream
                    .get("disposition")
                    .and_then(|d| d.get("attached_pic"))
                    .and_then(|a| a.as_i64())
                    .unwrap_or(0)
                    == 1;
                if !attached {
                    let pix_fmt = stream
                        .get("pix_fmt")
                        .and_then(|v| v.as_str())
                        .unwrap_or("yuv420p");
                    has_h264 = codec_name.eq_ignore_ascii_case("h264") && pix_fmt == "yuv420p";
                }
            } else if codec_type == "audio" && !codec_name.eq_ignore_ascii_case("aac") {
                audio_compatible = false;
            }
        }
    }

    (duration, has_h264 && audio_compatible)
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
    let (duration_secs, can_fast_remux) = probe_mp4_stream_info(src_file).await;

    let mut args: Vec<String> = vec![
        "-y".into(),
        "-hide_banner".into(),
        "-nostdin".into(),
        "-progress".into(),
        "pipe:1".into(),
        "-nostats".into(),
        "-i".into(),
        src_file.to_string_lossy().to_string(),
    ];
    if can_fast_remux {
        args.extend([
            "-c".into(),
            "copy".into(),
            "-movflags".into(),
            "+faststart".into(),
            "-f".into(),
            "mp4".into(),
            encoded_tmp.to_string_lossy().to_string(),
        ]);
    } else {
        args.extend([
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
        ]);
    }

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

    let mut rx = spawn_process_line_reader(&mut child);
    let started_at = Instant::now();
    let mut last_emit: Option<Instant> = None;
    let mut ff_prog = FfmpegProgressState::new("FFmpeg");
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

        if ff_prog.feed_line(trimmed) {
            if let Some(prev) = last_emit {
                if prev.elapsed() < Duration::from_millis(90) {
                    continue;
                }
            }
            last_emit = Some(Instant::now());
            let encode_ratio = match duration_secs {
                Some(d) if d > 0.0 => (ff_prog.out_time_secs / d).clamp(0.0, 0.99),
                _ => 0.5,
            };
            // Map transcode progress across 65%..99.5% of the MP4 step
            let step_pct = 65.0 + encode_ratio * 34.5;
            let overall =
                (((format_index - 1) as f64 + (step_pct / 100.0)) / (total_formats as f64)) * 100.0;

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
                    speed: ff_prog.speed.clone(),
                    eta,
                    downloaded_bytes: None,
                    total_bytes: None,
                    status: "postprocessing".to_string(),
                    message: if can_fast_remux {
                        format!("Remuxing MP4 faststart ({format_index}/{total_formats})...")
                    } else {
                        format!("Transcoding H.264 / AAC ({format_index}/{total_formats})...")
                    },
                    output_path: None,
                },
            );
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

#[allow(clippy::too_many_arguments)]
fn emit_download_cancelled(
    app: &AppHandle,
    job_id: String,
    format_id: String,
    format_label: String,
    format_index: usize,
    total_formats: usize,
    percent: f64,
    overall_percent: f64,
    saved_files: Vec<SavedFileRecord>,
    errors: Vec<String>,
) -> DownloadBatchResult {
    let _ = app.emit(
        "download-progress",
        DownloadProgressEvent {
            job_id: job_id.clone(),
            format_id,
            format_label,
            format_index,
            total_formats,
            percent,
            overall_percent,
            speed: "--".to_string(),
            eta: "--:--".to_string(),
            downloaded_bytes: None,
            total_bytes: None,
            status: "cancelled".to_string(),
            message: "Download cancelled by user.".to_string(),
            output_path: None,
        },
    );
    DownloadBatchResult {
        job_id,
        saved_files,
        cancelled: true,
        errors,
    }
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
        let mut image_targets: Vec<&str> = Vec::new();
        for fmt in &request.formats {
            let mapped = match fmt.as_str() {
                "img_original" | "original" => Some("original"),
                "img_png" | "png" => Some("png"),
                "img_jpg" | "jpg" => Some("jpg"),
                "img_webp" | "webp" => Some("webp"),
                "img_ico" | "ico" => Some("ico"),
                _ => None,
            };
            if let Some(m) = mapped {
                if !image_targets.contains(&m) {
                    image_targets.push(m);
                }
            }
        }
        if image_targets.is_empty() {
            image_targets.push("original");
        }

        let ext = image_ext_from_url(&pin.image_url);
        let total_img_formats = image_targets.len();
        let first_label = match image_targets[0] {
            "original" => format!("IMAGE ({})", ext.to_ascii_uppercase()),
            other => other.to_ascii_uppercase(),
        };

        let _ = app.emit(
            "download-progress",
            DownloadProgressEvent {
                job_id: request.job_id.clone(),
                format_id: request
                    .formats
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "image".to_string()),
                format_label: first_label,
                format_index: 1,
                total_formats: total_img_formats,
                percent: 15.0,
                overall_percent: 15.0 / (total_img_formats as f64),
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
        if let Err(err) = curl_output(&[
            "-fL",
            "--max-time",
            "60",
            "-o",
            &temp_file.to_string_lossy(),
            &pin.image_url,
        ])
        .await
        {
            let _ = std::fs::remove_dir_all(&temp_dir);
            return Err(format!("Pinterest image download failed: {err}"));
        }

        if !temp_file.exists() {
            let _ = std::fs::remove_dir_all(&temp_dir);
            return Err("Pinterest image download produced no file.".to_string());
        }

        let raw_stem = request
            .title
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&pin.title);

        let mut img_saved: Vec<SavedFileRecord> = Vec::new();
        let mut img_errors: Vec<String> = Vec::new();

        for (idx, target) in image_targets.iter().enumerate() {
            if state.download_cancelled.load(Ordering::SeqCst) {
                let _ = std::fs::remove_dir_all(&temp_dir);
                return Ok(DownloadBatchResult {
                    job_id: request.job_id,
                    saved_files: img_saved,
                    cancelled: true,
                    errors: img_errors,
                });
            }

            let format_index = idx + 1;
            let (out_ext, format_id, format_label) = match *target {
                "original" => (
                    ext,
                    "img_original".to_string(),
                    format!("IMAGE ({})", ext.to_ascii_uppercase()),
                ),
                other => (other, format!("img_{other}"), other.to_ascii_uppercase()),
            };

            let dest_path =
                resolve_unique_output_path(&output_dir, raw_stem, out_ext, Some("pin"), false);

            let size_res: Result<u64, String> = if *target == "original" || *target == ext {
                std::fs::copy(&temp_file, &dest_path)
                    .map(|_| std::fs::metadata(&dest_path).map(|m| m.len()).unwrap_or(0))
                    .map_err(|e| format!("Failed saving image as {out_ext}: {e}"))
            } else {
                let staged_out = temp_dir.join(format!("converted_{idx}.{out_ext}"));
                let ff_args = super::converter::build_ffmpeg_conversion_args(
                    &temp_file.to_string_lossy(),
                    &staged_out,
                    target,
                    "high",
                    "image",
                );
                match silent_command("ffmpeg")
                    .args(&ff_args)
                    .stdout(Stdio::null())
                    .stderr(Stdio::piped())
                    .output()
                    .await
                {
                    Ok(out) if out.status.success() && staged_out.is_file() => {
                        move_staged_file(&staged_out, &dest_path)
                    }
                    Ok(out) => {
                        let stderr_msg = String::from_utf8_lossy(&out.stderr);
                        let msg = stderr_msg
                            .lines()
                            .rev()
                            .find(|l| !l.trim().is_empty())
                            .unwrap_or("FFmpeg image conversion failed")
                            .trim();
                        Err(format!("{format_label}: {msg}"))
                    }
                    Err(e) => Err(format!("{format_label}: Failed to start ffmpeg: {e}")),
                }
            };

            match size_res {
                Ok(size_bytes) => {
                    let file_name = dest_path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default();
                    let file_path_str = dest_path.to_string_lossy().to_string();
                    img_saved.push(SavedFileRecord {
                        item_id: format!("{}-{format_id}", request.job_id),
                        format_id: format_id.clone(),
                        format_label: format_label.clone(),
                        file_name,
                        file_path: file_path_str.clone(),
                        size_bytes,
                    });

                    let overall = ((format_index as f64) / (total_img_formats as f64)) * 100.0;
                    let status = if format_index == total_img_formats {
                        "completed"
                    } else {
                        "format_completed"
                    };
                    let _ = app.emit(
                        "download-progress",
                        DownloadProgressEvent {
                            job_id: request.job_id.clone(),
                            format_id,
                            format_label,
                            format_index,
                            total_formats: total_img_formats,
                            percent: 100.0,
                            overall_percent: overall,
                            speed: "Done".to_string(),
                            eta: "00:00".to_string(),
                            downloaded_bytes: Some(size_bytes),
                            total_bytes: Some(size_bytes),
                            status: status.to_string(),
                            message: if status == "completed" {
                                if total_img_formats == 1 {
                                    "Saved Pinterest image.".to_string()
                                } else {
                                    "Saved Pinterest image formats.".to_string()
                                }
                            } else {
                                format!("Saved {out_ext} ({format_index}/{total_img_formats})...")
                            },
                            output_path: Some(file_path_str),
                        },
                    );
                }
                Err(err) => img_errors.push(err),
            }
        }

        let _ = std::fs::remove_dir_all(&temp_dir);

        return Ok(DownloadBatchResult {
            job_id: request.job_id,
            saved_files: img_saved,
            cancelled: false,
            errors: img_errors,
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
        let format_label = if format_id == "flac" && request.is_lossless_audio {
            "FLAC (ORIGINAL)".to_string()
        } else {
            format_display_label(format_id).to_string()
        };
        let is_forced_mp4_transcode = format_id == "mp4";

        if format_id == "flac" && !request.is_lossless_audio {
            if let Some(search_title) = request
                .title
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let _ = app.emit(
                    "download-progress",
                    DownloadProgressEvent {
                        job_id: request.job_id.clone(),
                        format_id: "flac".to_string(),
                        format_label: "FLAC (LOOKUP)".to_string(),
                        format_index,
                        total_formats,
                        percent: 10.0,
                        overall_percent: ((idx as f64) / (total_formats as f64)) * 100.0,
                        speed: "--".to_string(),
                        eta: "--:--".to_string(),
                        downloaded_bytes: None,
                        total_bytes: None,
                        status: "starting".to_string(),
                        message: "Checking open lossless FLAC sources...".to_string(),
                        output_path: None,
                    },
                );

                match try_download_archive_org_flac(
                    state.inner(),
                    search_title,
                    request.uploader.as_deref(),
                    request.duration_secs,
                    &output_dir,
                    &request.job_id,
                )
                .await
                {
                    Ok(Some(saved)) => {
                        let out_path = saved.file_path.clone();
                        let out_size = saved.size_bytes;
                        saved_files.push(saved);
                        let _ = app.emit(
                            "download-progress",
                            DownloadProgressEvent {
                                job_id: request.job_id.clone(),
                                format_id: "flac".to_string(),
                                format_label: "FLAC (ORIGINAL)".to_string(),
                                format_index,
                                total_formats,
                                percent: 100.0,
                                overall_percent: ((format_index as f64) / (total_formats as f64))
                                    * 100.0,
                                speed: "Done".to_string(),
                                eta: "00:00".to_string(),
                                downloaded_bytes: Some(out_size),
                                total_bytes: Some(out_size),
                                status: "format_completed".to_string(),
                                message: "Saved verified lossless FLAC (Internet Archive)."
                                    .to_string(),
                                output_path: Some(out_path),
                            },
                        );
                        continue;
                    }
                    Err(_) if state.download_cancelled.load(Ordering::SeqCst) => {
                        return Ok(emit_download_cancelled(
                            &app,
                            request.job_id,
                            format_id.clone(),
                            format_label,
                            format_index,
                            total_formats,
                            0.0,
                            ((idx as f64) / (total_formats as f64)) * 100.0,
                            saved_files,
                            errors,
                        ));
                    }
                    _ => {}
                }
            }
        }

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

        let mut temp_dir = create_staging_dir(&output_dir, &format!("loader-no-8-dl-{idx}"))?;
        let mut last_stderr = String::new();
        let mut current_percent: f64 = 0.0;
        let mut status_res = Ok(std::process::ExitStatus::default());

        let can_retry_cookies = has_cookie_source(
            request.cookie_browser.as_deref(),
            request.cookie_file.as_deref(),
        );
        let attempts: [(Option<&str>, Option<&str>); 2] = [
            (None, None),
            (
                request.cookie_browser.as_deref(),
                request.cookie_file.as_deref(),
            ),
        ];

        for (attempt_idx, (try_browser, try_file)) in attempts.into_iter().enumerate() {
            if attempt_idx == 1 {
                if state.download_cancelled.load(Ordering::SeqCst)
                    || !can_retry_cookies
                    || !needs_cookie_fallback(&last_stderr)
                {
                    break;
                }
                let _ = std::fs::remove_dir_all(&temp_dir);
                temp_dir = create_staging_dir(&output_dir, &format!("loader-no-8-dl-{idx}-c"))?;
                last_stderr.clear();
                current_percent = 0.0;
            }

            let args = build_yt_dlp_args(
                &url,
                format_id,
                &request.resolution,
                &temp_dir,
                try_browser,
                try_file,
            );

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

            let mut rx = spawn_process_line_reader(&mut child);
            let mut last_emit: Option<Instant> = None;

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
                        let total_bytes =
                            parse_u64_opt(parts[4]).or_else(|| parse_u64_opt(parts[5]));

                        if let Some(prev) = last_emit {
                            if prev.elapsed() < Duration::from_millis(90) {
                                continue;
                            }
                        }
                        last_emit = Some(Instant::now());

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
                    let overall =
                        (((idx as f64) + (mux_pct / 100.0)) / (total_formats as f64)) * 100.0;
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

            status_res = child.wait().await;
            {
                let mut pid_guard = state.download_pid.lock().await;
                *pid_guard = None;
            }

            if matches!(&status_res, Ok(exit) if exit.success()) {
                break;
            }
        }

        if state.download_cancelled.load(Ordering::SeqCst) {
            let _ = std::fs::remove_dir_all(&temp_dir);
            return Ok(emit_download_cancelled(
                &app,
                request.job_id,
                format_id.clone(),
                format_label,
                format_index,
                total_formats,
                current_percent,
                ((idx as f64) / (total_formats as f64)) * 100.0,
                saved_files,
                errors,
            ));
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
                                    return Ok(emit_download_cancelled(
                                        &app,
                                        request.job_id,
                                        format_id.clone(),
                                        format_label,
                                        format_index,
                                        total_formats,
                                        current_percent,
                                        ((idx as f64) / (total_formats as f64)) * 100.0,
                                        saved_files,
                                        errors,
                                    ));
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

                        let size_bytes = move_staged_file(&src_file, &dest_path)?;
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
    use super::{
        extract_audio_quality_info, extract_pinterest_pin_id, format_yt_dlp_stderr,
        image_ext_from_url, needs_cookie_fallback, normalize_cookie_browser, normalize_search_tokens,
        parse_archive_duration_secs, parse_youtube_picks_json, percent_encode_path_segment,
        youtube_feed_target,
    };

    #[test]
    fn parses_pinterest_pin_ids() {
        assert_eq!(
            extract_pinterest_pin_id("https://www.pinterest.com/pin/664281013778109217/"),
            Some("664281013778109217".to_string())
        );
        assert_eq!(
            extract_pinterest_pin_id("https://de.pinterest.com/pin/my-cool-pin--2885187256207927/?mt=login"),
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

    #[test]
    fn extracts_search_tokens_and_durations() {
        assert_eq!(
            normalize_search_tokens("Artist - Track Name (Official Video) [4K]"),
            vec!["artist", "track", "name"]
        );
        assert_eq!(
            parse_archive_duration_secs(Some(&serde_json::json!("03:34"))),
            Some(214.0)
        );
        assert_eq!(
            parse_archive_duration_secs(Some(&serde_json::json!("127.5"))),
            Some(127.5)
        );
        assert_eq!(
            percent_encode_path_segment("Track 01 (Live).flac"),
            "Track%2001%20%28Live%29.flac"
        );
    }

    #[test]
    fn summarizes_audio_streams() {
        let lossy = serde_json::json!({
            "formats": [
                { "vcodec": "avc1", "acodec": "none" },
                { "vcodec": "none", "acodec": "opus", "abr": 160.2 }
            ]
        });
        assert_eq!(
            extract_audio_quality_info(&lossy),
            (Some("OPUS · 160 kbps".to_string()), false)
        );

        let lossless = serde_json::json!({
            "formats": [
                { "vcodec": "none", "acodec": "flac", "abr": 950.0 }
            ]
        });
        assert_eq!(
            extract_audio_quality_info(&lossless),
            (Some("FLAC · Lossless".to_string()), true)
        );
    }

    #[test]
    fn parses_youtube_picks_and_feeds() {
        assert_eq!(normalize_cookie_browser(Some("auto")), Some("auto"));
        assert_eq!(normalize_cookie_browser(Some("Zen")), Some("zen"));
        assert!(needs_cookie_fallback("ERROR: Sign in to confirm you're not a bot"));
        assert!(!needs_cookie_fallback("ERROR: HTTP Error 503: Service Unavailable"));
        assert_eq!(youtube_feed_target("rec"), Some(":ytrec"));
        assert!(format_yt_dlp_stderr(b"Extracted 0 cookies from firefox\nERROR: Login details are needed", "fallback").contains("No active YouTube cookies"));
        assert_eq!(youtube_feed_target("liked"), Some(":ytfav"));
        assert_eq!(youtube_feed_target("watch_later"), Some(":ytwatchlater"));
        assert_eq!(youtube_feed_target("invalid"), None);

        let payload = r#"{"entries":[
            {"id":"abc123","title":"Demo Track","channel":"Artist","duration":125},
            {"id":"skip1","title":"[Private video]"},
            {"id":"def456","title":"Second Pick","uploader":"Chan2","duration":60,"url":"https://www.youtube.com/watch?v=def456"}
        ]}"#;
        let items = parse_youtube_picks_json(payload, 5).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].url, "https://www.youtube.com/watch?v=abc123");
        assert_eq!(items[0].duration_formatted, "02:05");
        assert_eq!(items[1].channel.as_deref(), Some("Chan2"));
    }
}
