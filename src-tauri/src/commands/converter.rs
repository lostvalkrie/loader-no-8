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
    ConvertBatchRequest, ConvertBatchResult, ConvertProgressEvent, LocalMediaFile, SavedFileRecord,
};
use crate::utils::{
    create_staging_dir, format_duration, format_eta_seconds, resolve_unique_output_path,
    silent_command, ProcessManager,
};

fn classify_extension(ext: &str) -> &'static str {
    match ext.to_lowercase().as_str() {
        "mp4" | "mkv" | "webm" | "mov" | "avi" | "flv" | "wmv" | "m4v" | "ts" | "gif" | "mpeg"
        | "mpg" | "3gp" | "vob" | "ogv" => "video",
        "mp3" | "wav" | "flac" | "ogg" | "opus" | "m4a" | "aac" | "wma" | "aiff" | "alac"
        | "ac3" => "audio",
        "png" | "jpg" | "jpeg" | "webp" | "bmp" | "tiff" | "tif" | "avif" | "ico" => "image",
        _ => "video",
    }
}

fn target_preset_info(target_format: &str) -> (&'static str, &'static str, &'static str) {
    // Returns (extension, display_label, disambiguator_suffix)
    match target_format {
        "mp4_h264" => ("mp4", "MP4 (H.264)", "h264"),
        "mp4_hevc" => ("mp4", "MP4 (H.265 / HEVC)", "hevc"),
        "mp4_av1" => ("mp4", "MP4 (AV1)", "av1"),
        "webm_vp9" => ("webm", "WEBM (VP9)", "vp9"),
        "webm_av1" => ("webm", "WEBM (AV1)", "av1"),
        "mkv" => ("mkv", "MKV", "mkv"),
        "mov" => ("mov", "MOV", "mov"),
        "mov_prores" => ("mov", "MOV (ProRes)", "prores"),
        "avi" => ("avi", "AVI", "avi"),
        "ts" => ("ts", "MPEG-TS", "ts"),
        "gif" => ("gif", "GIF (Optimized)", "gif"),
        "webp_anim" => ("webp", "Animated WEBP", "anim"),
        "mp3_320" => ("mp3", "MP3 (320k)", "320k"),
        "mp3_192" => ("mp3", "MP3 (192k)", "192k"),
        "opus" => ("opus", "OPUS", "opus"),
        "aac" => ("aac", "AAC", "aac"),
        "m4a" => ("m4a", "M4A", "m4a"),
        "alac" => ("m4a", "ALAC", "alac"),
        "flac" => ("flac", "FLAC", "flac"),
        "wav" => ("wav", "WAV", "wav"),
        "aiff" => ("aiff", "AIFF", "aiff"),
        "ogg" => ("ogg", "OGG", "ogg"),
        "ac3" => ("ac3", "AC3", "ac3"),
        "wma" => ("wma", "WMA", "wma"),
        "webp" => ("webp", "WEBP", "webp"),
        "avif" => ("avif", "AVIF", "avif"),
        "png" => ("png", "PNG", "png"),
        "jpg" => ("jpg", "JPG", "jpg"),
        "bmp" => ("bmp", "BMP", "bmp"),
        "tiff" => ("tiff", "TIFF", "tiff"),
        "ico" => ("ico", "ICO", "ico"),
        _ => ("mp4", "MP4", "conv"),
    }
}

async fn probe_single_file(path_str: &str) -> Result<LocalMediaFile, String> {
    let path = PathBuf::from(path_str);
    let meta = tokio::fs::metadata(&path)
        .await
        .map_err(|e| format!("Cannot read '{path_str}': {e}"))?;

    if !meta.is_file() {
        return Err(format!("'{path_str}' is not a regular file."));
    }

    let size_bytes = meta.len();
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".to_string());
    let extension = path
        .extension()
        .map(|e| e.to_string_lossy().to_uppercase())
        .unwrap_or_else(|| "RAW".to_string());

    let mut media_kind = classify_extension(&extension).to_string();
    let mut duration_secs: Option<f64> = None;
    let mut dimensions: Option<String> = None;
    let mut codecs: Vec<String> = Vec::new();

    if let Ok(output) = silent_command("ffprobe")
        .args([
            "-v",
            "quiet",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
            path_str,
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .await
    {
        if output.status.success() {
            if let Ok(json) = serde_json::from_slice::<Value>(&output.stdout) {
                if let Some(dur_str) = json
                    .get("format")
                    .and_then(|f| f.get("duration"))
                    .and_then(|d| d.as_str())
                {
                    if let Ok(d) = dur_str.parse::<f64>() {
                        if d > 0.0 {
                            duration_secs = Some(d);
                        }
                    }
                }

                let mut has_video = false;
                let mut has_audio = false;

                if let Some(streams) = json.get("streams").and_then(|s| s.as_array()) {
                    for stream in streams {
                        let codec_type = stream
                            .get("codec_type")
                            .and_then(|c| c.as_str())
                            .unwrap_or("");
                        let codec_name = stream
                            .get("codec_name")
                            .and_then(|c| c.as_str())
                            .unwrap_or("");

                        if codec_type == "video" {
                            let disposition_attached = stream
                                .get("disposition")
                                .and_then(|d| d.get("attached_pic"))
                                .and_then(|a| a.as_i64())
                                .unwrap_or(0)
                                == 1;

                            if !disposition_attached {
                                has_video = true;
                                if dimensions.is_none() {
                                    if let (Some(w), Some(h)) = (
                                        stream.get("width").and_then(|v| v.as_u64()),
                                        stream.get("height").and_then(|v| v.as_u64()),
                                    ) {
                                        dimensions = Some(format!("{w}x{h}"));
                                    }
                                }
                                if !codec_name.is_empty() && !codecs.contains(&codec_name.to_uppercase()) {
                                    codecs.push(codec_name.to_uppercase());
                                }
                            }
                        } else if codec_type == "audio" {
                            has_audio = true;
                            if !codec_name.is_empty() && !codecs.contains(&codec_name.to_uppercase()) {
                                codecs.push(codec_name.to_uppercase());
                            }
                        }
                    }
                }

                if media_kind != "image" {
                    if has_video {
                        media_kind = "video".to_string();
                    } else if has_audio {
                        media_kind = "audio".to_string();
                    }
                } else {
                    duration_secs = None;
                }
            }
        }
    }

    let duration_formatted = if media_kind == "image" {
        "IMAGE".to_string()
    } else {
        format_duration(duration_secs)
    };

    let codec_summary = if codecs.is_empty() {
        None
    } else {
        Some(codecs.join(" · "))
    };

    Ok(LocalMediaFile {
        id: uuid::Uuid::new_v4().to_string(),
        path: path_str.to_string(),
        name,
        extension,
        media_kind,
        size_bytes,
        duration_secs,
        duration_formatted,
        dimensions,
        codec_summary,
    })
}

#[tauri::command]
pub async fn probe_local_files(paths: Vec<String>) -> Result<Vec<LocalMediaFile>, String> {
    let mut items = Vec::new();
    for p in paths {
        let trimmed = p.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(probed) = probe_single_file(trimmed).await {
            items.push(probed);
        }
    }
    Ok(items)
}

fn build_ffmpeg_conversion_args(
    input_path: &str,
    temp_output_path: &Path,
    target_format: &str,
    quality_preset: &str,
    media_kind: &str,
) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "-y".into(),
        "-hide_banner".into(),
        "-nostdin".into(),
        "-progress".into(),
        "pipe:1".into(),
        "-nostats".into(),
        "-i".into(),
        input_path.to_string(),
    ];

    let even_scale = match quality_preset {
        "compact" => "scale='min(1280,iw)':-2",
        _ => "scale=trunc(iw/2)*2:trunc(ih/2)*2",
    };

    let audio_br = match quality_preset {
        "original" => "320k",
        "high" => "256k",
        "medium" => "192k",
        "compact" => "128k",
        _ => "192k",
    };

    match target_format {
        "mp4_h264" => {
            // Always force H.264 (yuv420p) + AAC (192k default) + faststart — never stream-copy
            let (crf, preset, h264_audio_br) = match quality_preset {
                "original" => ("18", "fast", "192k"),
                "high" => ("20", "fast", "192k"),
                "medium" => ("23", "fast", "192k"),
                "compact" => ("28", "faster", "128k"),
                _ => ("20", "fast", "192k"),
            };
            args.extend([
                "-vf".into(),
                even_scale.into(),
                "-c:v".into(),
                "libx264".into(),
                "-preset".into(),
                preset.into(),
                "-crf".into(),
                crf.into(),
                "-pix_fmt".into(),
                "yuv420p".into(),
                "-c:a".into(),
                "aac".into(),
                "-b:a".into(),
                h264_audio_br.into(),
                "-movflags".into(),
                "+faststart".into(),
                "-f".into(),
                "mp4".into(),
            ]);
        }
        "mp4_hevc" => {
            let (crf, preset) = match quality_preset {
                "original" => ("18", "medium"),
                "high" => ("22", "medium"),
                "medium" => ("26", "fast"),
                "compact" => ("31", "faster"),
                _ => ("24", "medium"),
            };
            args.extend([
                "-vf".into(),
                even_scale.into(),
                "-c:v".into(),
                "libx265".into(),
                "-preset".into(),
                preset.into(),
                "-crf".into(),
                crf.into(),
                "-tag:v".into(),
                "hvc1".into(),
                "-pix_fmt".into(),
                "yuv420p".into(),
                "-c:a".into(),
                "aac".into(),
                "-b:a".into(),
                audio_br.into(),
                "-movflags".into(),
                "+faststart".into(),
                "-f".into(),
                "mp4".into(),
            ]);
        }
        "webm_vp9" => {
            let crf = match quality_preset {
                "original" => "18",
                "high" => "26",
                "medium" => "32",
                "compact" => "38",
                _ => "30",
            };
            args.extend([
                "-vf".into(),
                even_scale.into(),
                "-c:v".into(),
                "libvpx-vp9".into(),
                "-crf".into(),
                crf.into(),
                "-b:v".into(),
                "0".into(),
                "-row-mt".into(),
                "1".into(),
                "-deadline".into(),
                "good".into(),
                "-cpu-used".into(),
                "2".into(),
                "-c:a".into(),
                "libopus".into(),
                "-b:a".into(),
                audio_br.into(),
                "-f".into(),
                "webm".into(),
            ]);
        }
        "mkv" => {
            if quality_preset == "original" && media_kind != "image" {
                args.extend(["-c".into(), "copy".into(), "-f".into(), "matroska".into()]);
            } else {
                let crf = match quality_preset {
                    "original" => "16",
                    "high" => "19",
                    "medium" => "23",
                    "compact" => "28",
                    _ => "21",
                };
                args.extend([
                    "-vf".into(),
                    even_scale.into(),
                    "-c:v".into(),
                    "libx264".into(),
                    "-preset".into(),
                    "medium".into(),
                    "-crf".into(),
                    crf.into(),
                    "-pix_fmt".into(),
                    "yuv420p".into(),
                    "-c:a".into(),
                    "aac".into(),
                    "-b:a".into(),
                    audio_br.into(),
                    "-f".into(),
                    "matroska".into(),
                ]);
            }
        }
        "mov" => {
            let crf = match quality_preset {
                "original" => "16",
                "high" => "19",
                "medium" => "23",
                "compact" => "28",
                _ => "20",
            };
            args.extend([
                "-vf".into(),
                even_scale.into(),
                "-c:v".into(),
                "libx264".into(),
                "-preset".into(),
                "medium".into(),
                "-crf".into(),
                crf.into(),
                "-pix_fmt".into(),
                "yuv420p".into(),
                "-c:a".into(),
                "aac".into(),
                "-b:a".into(),
                audio_br.into(),
                "-movflags".into(),
                "+faststart".into(),
                "-f".into(),
                "mov".into(),
            ]);
        }
        "gif" => {
            let filter = match quality_preset {
                "original" | "high" => {
                    "fps=15,scale='min(720,iw)':-1:flags=lanczos,split[s0][s1];[s0]palettegen=max_colors=256:stats_mode=diff[p];[s1][p]paletteuse=dither=bayer:bayer_scale=5:diff_mode=rectangle"
                }
                "medium" => {
                    "fps=12,scale='min(540,iw)':-1:flags=lanczos,split[s0][s1];[s0]palettegen=max_colors=256:stats_mode=diff[p];[s1][p]paletteuse=dither=bayer:bayer_scale=5:diff_mode=rectangle"
                }
                "compact" => {
                    "fps=10,scale='min(400,iw)':-1:flags=lanczos,split[s0][s1];[s0]palettegen=max_colors=128:stats_mode=diff[p];[s1][p]paletteuse=dither=bayer:bayer_scale=3:diff_mode=rectangle"
                }
                _ => {
                    "fps=12,scale='min(600,iw)':-1:flags=lanczos,split[s0][s1];[s0]palettegen=stats_mode=diff[p];[s1][p]paletteuse"
                }
            };
            args.extend(["-vf".into(), filter.into(), "-loop".into(), "0".into(), "-f".into(), "gif".into()]);
        }
        "mp3_320" => {
            args.extend([
                "-vn".into(),
                "-c:a".into(),
                "libmp3lame".into(),
                "-b:a".into(),
                "320k".into(),
                "-f".into(),
                "mp3".into(),
            ]);
        }
        "mp3_192" => {
            let br = if quality_preset == "compact" { "128k" } else { "192k" };
            args.extend([
                "-vn".into(),
                "-c:a".into(),
                "libmp3lame".into(),
                "-b:a".into(),
                br.into(),
                "-f".into(),
                "mp3".into(),
            ]);
        }
        "flac" => {
            args.extend([
                "-vn".into(),
                "-c:a".into(),
                "flac".into(),
                "-compression_level".into(),
                "8".into(),
                "-f".into(),
                "flac".into(),
            ]);
        }
        "wav" => {
            args.extend([
                "-vn".into(),
                "-c:a".into(),
                "pcm_s16le".into(),
                "-f".into(),
                "wav".into(),
            ]);
        }
        "ogg" => {
            let q = match quality_preset {
                "original" => "8",
                "high" => "6",
                "medium" => "5",
                "compact" => "3",
                _ => "6",
            };
            args.extend([
                "-vn".into(),
                "-c:a".into(),
                "libvorbis".into(),
                "-q:a".into(),
                q.into(),
                "-f".into(),
                "ogg".into(),
            ]);
        }
        "m4a" => {
            args.extend([
                "-vn".into(),
                "-c:a".into(),
                "aac".into(),
                "-b:a".into(),
                audio_br.into(),
                "-movflags".into(),
                "+faststart".into(),
                "-f".into(),
                "ipod".into(),
            ]);
        }
        "webp" => {
            args.extend(["-frames:v".into(), "1".into(), "-c:v".into(), "libwebp".into()]);
            match quality_preset {
                "original" => args.extend(["-lossless".into(), "1".into()]),
                "high" => args.extend(["-quality".into(), "90".into()]),
                "medium" => args.extend(["-quality".into(), "80".into()]),
                "compact" => args.extend([
                    "-vf".into(),
                    "scale='min(1600,iw)':-1".into(),
                    "-quality".into(),
                    "68".into(),
                ]),
                _ => args.extend(["-quality".into(), "85".into()]),
            }
            args.extend(["-f".into(), "webp".into()]);
        }
        "png" => {
            args.extend(["-frames:v".into(), "1".into(), "-c:v".into(), "png".into()]);
            if quality_preset == "compact" {
                args.extend(["-vf".into(), "scale='min(1600,iw)':-1".into()]);
            }
            args.extend(["-f".into(), "image2".into()]);
        }
        "mp4_av1" => {
            let (crf, preset) = match quality_preset {
                "original" => ("22", "6"),
                "high" => ("26", "6"),
                "medium" => ("32", "7"),
                "compact" => ("38", "8"),
                _ => ("28", "6"),
            };
            args.extend([
                "-vf".into(),
                even_scale.into(),
                "-c:v".into(),
                "libsvtav1".into(),
                "-preset".into(),
                preset.into(),
                "-crf".into(),
                crf.into(),
                "-pix_fmt".into(),
                "yuv420p".into(),
                "-c:a".into(),
                "aac".into(),
                "-b:a".into(),
                audio_br.into(),
                "-movflags".into(),
                "+faststart".into(),
                "-f".into(),
                "mp4".into(),
            ]);
        }
        "webm_av1" => {
            let (crf, preset) = match quality_preset {
                "original" => ("22", "6"),
                "high" => ("26", "6"),
                "medium" => ("32", "7"),
                "compact" => ("38", "8"),
                _ => ("28", "6"),
            };
            args.extend([
                "-vf".into(),
                even_scale.into(),
                "-c:v".into(),
                "libsvtav1".into(),
                "-preset".into(),
                preset.into(),
                "-crf".into(),
                crf.into(),
                "-pix_fmt".into(),
                "yuv420p".into(),
                "-c:a".into(),
                "libopus".into(),
                "-b:a".into(),
                audio_br.into(),
                "-f".into(),
                "webm".into(),
            ]);
        }
        "mov_prores" => {
            let profile = match quality_preset {
                "original" | "high" => "3",
                "medium" => "2",
                "compact" => "1",
                _ => "2",
            };
            args.extend([
                "-vf".into(),
                even_scale.into(),
                "-c:v".into(),
                "prores_ks".into(),
                "-profile:v".into(),
                profile.into(),
                "-vendor".into(),
                "apl0".into(),
                "-pix_fmt".into(),
                "yuv422p10le".into(),
                "-c:a".into(),
                "pcm_s16le".into(),
                "-f".into(),
                "mov".into(),
            ]);
        }
        "avi" => {
            let qv = match quality_preset {
                "original" => "2",
                "high" => "4",
                "medium" => "6",
                "compact" => "9",
                _ => "4",
            };
            args.extend([
                "-vf".into(),
                even_scale.into(),
                "-c:v".into(),
                "mpeg4".into(),
                "-vtag".into(),
                "XVID".into(),
                "-q:v".into(),
                qv.into(),
                "-c:a".into(),
                "libmp3lame".into(),
                "-b:a".into(),
                audio_br.into(),
                "-f".into(),
                "avi".into(),
            ]);
        }
        "ts" => {
            let (crf, preset) = match quality_preset {
                "original" => ("18", "fast"),
                "high" => ("20", "fast"),
                "medium" => ("23", "fast"),
                "compact" => ("28", "faster"),
                _ => ("20", "fast"),
            };
            args.extend([
                "-vf".into(),
                even_scale.into(),
                "-c:v".into(),
                "libx264".into(),
                "-preset".into(),
                preset.into(),
                "-crf".into(),
                crf.into(),
                "-pix_fmt".into(),
                "yuv420p".into(),
                "-c:a".into(),
                "aac".into(),
                "-b:a".into(),
                audio_br.into(),
                "-f".into(),
                "mpegts".into(),
            ]);
        }
        "webp_anim" => {
            let vf = match quality_preset {
                "original" | "high" => "fps=15,scale='min(720,iw)':-2",
                "medium" => "fps=12,scale='min(540,iw)':-2",
                "compact" => "fps=10,scale='min(400,iw)':-2",
                _ => "fps=12,scale='min(600,iw)':-2",
            };
            args.extend([
                "-vf".into(),
                vf.into(),
                "-c:v".into(),
                "libwebp_anim".into(),
                "-loop".into(),
                "0".into(),
            ]);
            if quality_preset == "original" {
                args.extend(["-lossless".into(), "1".into()]);
            } else {
                let q = match quality_preset {
                    "high" => "85",
                    "medium" => "75",
                    "compact" => "60",
                    _ => "80",
                };
                args.extend(["-quality".into(), q.into()]);
            }
            args.extend(["-f".into(), "webp".into()]);
        }
        "opus" => {
            let br = match quality_preset {
                "original" => "256k",
                "high" => "192k",
                "medium" => "128k",
                "compact" => "96k",
                _ => "160k",
            };
            args.extend([
                "-vn".into(),
                "-c:a".into(),
                "libopus".into(),
                "-b:a".into(),
                br.into(),
                "-f".into(),
                "opus".into(),
            ]);
        }
        "aac" => {
            args.extend([
                "-vn".into(),
                "-c:a".into(),
                "aac".into(),
                "-b:a".into(),
                audio_br.into(),
                "-f".into(),
                "adts".into(),
            ]);
        }
        "alac" => {
            args.extend([
                "-vn".into(),
                "-c:a".into(),
                "alac".into(),
                "-f".into(),
                "ipod".into(),
            ]);
        }
        "aiff" => {
            args.extend([
                "-vn".into(),
                "-c:a".into(),
                "pcm_s16be".into(),
                "-f".into(),
                "aiff".into(),
            ]);
        }
        "ac3" => {
            let br = match quality_preset {
                "original" => "448k",
                "high" => "384k",
                "medium" => "256k",
                "compact" => "192k",
                _ => "384k",
            };
            args.extend([
                "-vn".into(),
                "-c:a".into(),
                "ac3".into(),
                "-b:a".into(),
                br.into(),
                "-f".into(),
                "ac3".into(),
            ]);
        }
        "wma" => {
            args.extend([
                "-vn".into(),
                "-c:a".into(),
                "wmav2".into(),
                "-b:a".into(),
                audio_br.into(),
                "-f".into(),
                "asf".into(),
            ]);
        }
        "jpg" => {
            let qv = match quality_preset {
                "original" => "2",
                "high" => "3",
                "medium" => "6",
                "compact" => "11",
                _ => "4",
            };
            args.extend([
                "-frames:v".into(),
                "1".into(),
                "-q:v".into(),
                qv.into(),
                "-f".into(),
                "image2".into(),
            ]);
        }
        "avif" => {
            let crf = match quality_preset {
                "original" => "18",
                "high" => "24",
                "medium" => "30",
                "compact" => "38",
                _ => "24",
            };
            let vf = if quality_preset == "compact" {
                "scale='min(1600,iw)':-2"
            } else {
                "scale=trunc(iw/2)*2:trunc(ih/2)*2"
            };
            args.extend([
                "-frames:v".into(),
                "1".into(),
                "-vf".into(),
                vf.into(),
                "-c:v".into(),
                "libsvtav1".into(),
                "-preset".into(),
                "6".into(),
                "-crf".into(),
                crf.into(),
                "-pix_fmt".into(),
                "yuv420p".into(),
                "-f".into(),
                "avif".into(),
            ]);
        }
        "bmp" => {
            args.extend(["-frames:v".into(), "1".into(), "-c:v".into(), "bmp".into()]);
            if quality_preset == "compact" {
                args.extend(["-vf".into(), "scale='min(1600,iw)':-1".into()]);
            }
            args.extend(["-f".into(), "image2".into()]);
        }
        "tiff" => {
            args.extend([
                "-frames:v".into(),
                "1".into(),
                "-c:v".into(),
                "tiff".into(),
                "-compression_algo".into(),
                "lzw".into(),
            ]);
            if quality_preset == "compact" {
                args.extend(["-vf".into(), "scale='min(1600,iw)':-1".into()]);
            }
            args.extend(["-f".into(), "image2".into()]);
        }
        "ico" => {
            args.extend([
                "-frames:v".into(),
                "1".into(),
                "-vf".into(),
                "scale='min(256,iw)':'min(256,ih)':force_original_aspect_ratio=decrease".into(),
                "-pix_fmt".into(),
                "rgba".into(),
                "-c:v".into(),
                "png".into(),
                "-f".into(),
                "ico".into(),
            ]);
        }
        _ => {}
    }

    args.push(temp_output_path.to_string_lossy().to_string());
    args
}

#[tauri::command]
pub async fn start_conversion(
    app: AppHandle,
    state: State<'_, Arc<ProcessManager>>,
    request: ConvertBatchRequest,
) -> Result<ConvertBatchResult, String> {
    if request.files.is_empty() {
        return Err("Queue at least one media file to convert.".to_string());
    }

    let output_dir = PathBuf::from(request.output_dir.trim());
    std::fs::create_dir_all(&output_dir)
        .map_err(|e| format!("Failed to create output directory: {e}"))?;

    state.convert_cancelled.store(false, Ordering::SeqCst);

    let (target_ext, target_label, target_tag) = target_preset_info(&request.target_format);
    let total_files = request.files.len();
    let mut saved_files: Vec<SavedFileRecord> = Vec::new();
    let mut errors: Vec<String> = Vec::new();

    for (idx, item) in request.files.iter().enumerate() {
        if state.convert_cancelled.load(Ordering::SeqCst) {
            break;
        }

        let file_index = idx + 1;
        let src_path = PathBuf::from(&item.path);
        let stem = src_path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "converted".to_string());

        let staging_dir = create_staging_dir(&output_dir, "loader-no-8-conv")?;
        let temp_file = staging_dir.join(format!("out.{target_ext}"));

        let _ = app.emit(
            "convert-progress",
            ConvertProgressEvent {
                batch_id: request.batch_id.clone(),
                file_id: item.id.clone(),
                file_name: item.name.clone(),
                file_index,
                total_files,
                percent: 0.0,
                overall_percent: ((idx as f64) / (total_files as f64)) * 100.0,
                speed: "--".to_string(),
                eta: "--:--".to_string(),
                status: "starting".to_string(),
                message: format!("Converting to {target_label}..."),
                output_path: None,
                output_size_bytes: None,
            },
        );

        let args = build_ffmpeg_conversion_args(
            &item.path,
            &temp_file,
            &request.target_format,
            &request.quality_preset,
            &item.media_kind,
        );

        let mut child = match silent_command("ffmpeg")
            .args(&args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
        {
            Ok(c) => c,
            Err(e) => {
                return Err(format!(
                    "Failed to launch ffmpeg. Ensure ffmpeg is installed and in PATH ({e})."
                ));
            }
        };

        {
            let mut pid_guard = state.convert_pid.lock().await;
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
        let mut speed_str = "--".to_string();
        let mut current_percent: f64 = 0.0;
        let mut last_stderr = String::new();

        while let Some((is_err, line)) = rx.recv().await {
            if state.convert_cancelled.load(Ordering::SeqCst) {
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
                let key = key.trim();
                let val = val.trim();
                match key {
                    "out_time_us" | "out_time_ms" => {
                        if let Ok(us) = val.parse::<f64>() {
                            if us >= 0.0 {
                                out_time_secs = us / 1_000_000.0;
                            }
                        }
                    }
                    "speed" => {
                        if !val.is_empty() && val != "N/A" {
                            speed_str = val.to_string();
                        }
                    }
                    "progress" => {
                        if val == "continue" {
                            let eta = if let Some(total_dur) = item.duration_secs {
                                if total_dur > 0.0 {
                                    current_percent =
                                        ((out_time_secs / total_dur) * 100.0).clamp(1.0, 99.0);
                                    let elapsed = started_at.elapsed().as_secs_f64();
                                    if current_percent > 2.0 && elapsed > 0.25 {
                                        let est_total = elapsed / (current_percent / 100.0);
                                        format_eta_seconds((est_total - elapsed).max(0.0))
                                    } else {
                                        "--:--".to_string()
                                    }
                                } else {
                                    current_percent = (current_percent + 8.0).min(92.0);
                                    "--:--".to_string()
                                }
                            } else {
                                current_percent = 50.0;
                                "--:--".to_string()
                            };

                            let overall = (((idx as f64) + (current_percent / 100.0))
                                / (total_files as f64))
                                * 100.0;

                            let _ = app.emit(
                                "convert-progress",
                                ConvertProgressEvent {
                                    batch_id: request.batch_id.clone(),
                                    file_id: item.id.clone(),
                                    file_name: item.name.clone(),
                                    file_index,
                                    total_files,
                                    percent: current_percent,
                                    overall_percent: overall.clamp(0.0, 99.5),
                                    speed: speed_str.clone(),
                                    eta,
                                    status: "converting".to_string(),
                                    message: format!("Encoding {target_label}..."),
                                    output_path: None,
                                    output_size_bytes: None,
                                },
                            );
                        }
                    }
                    _ => {}
                }
            }
        }

        let status_res = child.wait().await;
        {
            let mut pid_guard = state.convert_pid.lock().await;
            *pid_guard = None;
        }

        if state.convert_cancelled.load(Ordering::SeqCst) {
            let _ = std::fs::remove_dir_all(&staging_dir);
            let _ = app.emit(
                "convert-progress",
                ConvertProgressEvent {
                    batch_id: request.batch_id.clone(),
                    file_id: item.id.clone(),
                    file_name: item.name.clone(),
                    file_index,
                    total_files,
                    percent: current_percent,
                    overall_percent: ((idx as f64) / (total_files as f64)) * 100.0,
                    speed: "--".to_string(),
                    eta: "--:--".to_string(),
                    status: "cancelled".to_string(),
                    message: "Conversion cancelled.".to_string(),
                    output_path: None,
                    output_size_bytes: None,
                },
            );
            return Ok(ConvertBatchResult {
                batch_id: request.batch_id,
                saved_files,
                cancelled: true,
                errors,
            });
        }

        match status_res {
            Ok(exit) if exit.success() && temp_file.exists() => {
                let dest_path = resolve_unique_output_path(
                    &output_dir,
                    &stem,
                    target_ext,
                    Some(target_tag),
                    false,
                );

                if std::fs::rename(&temp_file, &dest_path).is_err() {
                    std::fs::copy(&temp_file, &dest_path)
                        .map_err(|e| format!("Failed writing converted file: {e}"))?;
                }
                let _ = std::fs::remove_dir_all(&staging_dir);

                let out_size = std::fs::metadata(&dest_path).map(|m| m.len()).unwrap_or(0);
                let out_name = dest_path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                let out_path_str = dest_path.to_string_lossy().to_string();

                saved_files.push(SavedFileRecord {
                    item_id: item.id.clone(),
                    format_id: request.target_format.clone(),
                    format_label: target_label.to_string(),
                    file_name: out_name,
                    file_path: out_path_str.clone(),
                    size_bytes: out_size,
                });

                let _ = app.emit(
                    "convert-progress",
                    ConvertProgressEvent {
                        batch_id: request.batch_id.clone(),
                        file_id: item.id.clone(),
                        file_name: item.name.clone(),
                        file_index,
                        total_files,
                        percent: 100.0,
                        overall_percent: ((file_index as f64) / (total_files as f64)) * 100.0,
                        speed: speed_str,
                        eta: "00:00".to_string(),
                        status: "file_completed".to_string(),
                        message: format!("Converted to {target_label}"),
                        output_path: Some(out_path_str),
                        output_size_bytes: Some(out_size),
                    },
                );
            }
            Ok(_) => {
                let _ = std::fs::remove_dir_all(&staging_dir);
                let err_msg = if last_stderr.is_empty() {
                    format!("{}: FFmpeg conversion failed.", item.name)
                } else {
                    format!("{}: {last_stderr}", item.name)
                };
                errors.push(err_msg.clone());
                let _ = app.emit(
                    "convert-progress",
                    ConvertProgressEvent {
                        batch_id: request.batch_id.clone(),
                        file_id: item.id.clone(),
                        file_name: item.name.clone(),
                        file_index,
                        total_files,
                        percent: current_percent,
                        overall_percent: ((file_index as f64) / (total_files as f64)) * 100.0,
                        speed: "--".to_string(),
                        eta: "--:--".to_string(),
                        status: "error".to_string(),
                        message: err_msg,
                        output_path: None,
                        output_size_bytes: None,
                    },
                );
            }
            Err(e) => {
                let _ = std::fs::remove_dir_all(&staging_dir);
                errors.push(format!("{}: Process error ({e})", item.name));
            }
        }
    }

    let _ = app.emit(
        "convert-progress",
        ConvertProgressEvent {
            batch_id: request.batch_id.clone(),
            file_id: "all".to_string(),
            file_name: "Batch".to_string(),
            file_index: total_files,
            total_files,
            percent: 100.0,
            overall_percent: 100.0,
            speed: "Done".to_string(),
            eta: "00:00".to_string(),
            status: if saved_files.is_empty() && !errors.is_empty() {
                "error".to_string()
            } else {
                "completed".to_string()
            },
            message: if errors.is_empty() {
                format!("Converted {} file(s) successfully.", saved_files.len())
            } else {
                errors.join(" | ")
            },
            output_path: saved_files.last().map(|f| f.file_path.clone()),
            output_size_bytes: None,
        },
    );

    Ok(ConvertBatchResult {
        batch_id: request.batch_id,
        saved_files,
        cancelled: false,
        errors,
    })
}

#[tauri::command]
pub async fn cancel_conversion(state: State<'_, Arc<ProcessManager>>) -> Result<(), String> {
    state.cancel_convert_tree().await;
    Ok(())
}
