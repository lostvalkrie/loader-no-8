use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use tokio::process::Command;
use tokio::sync::{Mutex, Notify};
use tauri::{AppHandle, Manager};

use crate::models::{AppSettings, DependencyStatus};

#[cfg(target_os = "windows")]
pub const CREATE_NO_WINDOW: u32 = 0x08000000;

/// Build an async `tokio::process::Command`:
/// - On Windows: sets `CREATE_NO_WINDOW` so console windows never pop up.
/// - On Unix/Linux: isolates the child into its own process group (`pgid = pid`)
///   so cancelling kills the entire process tree (`yt-dlp` + child `ffmpeg`).
static RESOURCE_DIR: OnceLock<PathBuf> = OnceLock::new();

pub fn init_resource_dir(dir: PathBuf) {
    let _ = RESOURCE_DIR.set(dir);
}

fn clean_path(path: PathBuf) -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        let raw = path.to_string_lossy();
        if let Some(stripped) = raw.strip_prefix(r"\\?\") {
            return PathBuf::from(stripped);
        }
    }
    path
}

fn binary_filename(program: &str) -> String {
    #[cfg(target_os = "windows")]
    {
        if program.ends_with(".exe") {
            program.to_string()
        } else {
            format!("{program}.exe")
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        program.to_string()
    }
}

/// Resolve an external tool binary (`yt-dlp`, `ffmpeg`, `ffprobe`), preferring
/// bundled app resources before falling back to system `PATH`.
pub fn resolve_binary(program: &str) -> PathBuf {
    let exe_name = binary_filename(program);
    let mut base_dirs: Vec<PathBuf> = Vec::new();

    if let Some(res_dir) = RESOURCE_DIR.get() {
        base_dirs.push(res_dir.clone());
    }
    if let Ok(current_exe) = std::env::current_exe() {
        if let Some(parent) = current_exe.parent() {
            base_dirs.push(parent.to_path_buf());
        }
    }

    for base in base_dirs {
        for candidate in [
            base.join("bin").join(&exe_name),
            base.join("resources").join("bin").join(&exe_name),
            base.join(&exe_name),
        ] {
            if candidate.is_file() {
                return clean_path(candidate);
            }
        }
    }

    PathBuf::from(program)
}

/// Returns the parent directory of bundled `ffmpeg` if resolved from app resources.
pub fn bundled_ffmpeg_dir() -> Option<PathBuf> {
    let resolved = resolve_binary("ffmpeg");
    let parent = resolved.parent()?;
    if parent.as_os_str().is_empty() {
        None
    } else {
        Some(parent.to_path_buf())
    }
}

pub fn silent_command(program: &str) -> Command {
    let resolved = resolve_binary(program);
    let mut std_cmd = std::process::Command::new(resolved);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        std_cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        std_cmd.process_group(0);
    }
    Command::from(std_cmd)
}

/// Manages active child processes and cancellation triggers for downloads and conversions.
pub struct ProcessManager {
    pub download_cancelled: AtomicBool,
    pub download_pid: Mutex<Option<u32>>,
    pub download_notify: Notify,

    pub convert_cancelled: AtomicBool,
    pub convert_pid: Mutex<Option<u32>>,
    pub convert_notify: Notify,
}

impl ProcessManager {
    pub fn new() -> Self {
        Self {
            download_cancelled: AtomicBool::new(false),
            download_pid: Mutex::new(None),
            download_notify: Notify::new(),
            convert_cancelled: AtomicBool::new(false),
            convert_pid: Mutex::new(None),
            convert_notify: Notify::new(),
        }
    }

    pub async fn cancel_download_tree(&self) {
        self.download_cancelled.store(true, Ordering::SeqCst);
        self.download_notify.notify_waiters();
        let pid_opt = *self.download_pid.lock().await;
        if let Some(pid) = pid_opt {
            kill_process_tree(pid).await;
        }
    }

    pub async fn cancel_convert_tree(&self) {
        self.convert_cancelled.store(true, Ordering::SeqCst);
        self.convert_notify.notify_waiters();
        let pid_opt = *self.convert_pid.lock().await;
        if let Some(pid) = pid_opt {
            kill_process_tree(pid).await;
        }
    }
}

impl Default for ProcessManager {
    fn default() -> Self {
        Self::new()
    }
}

pub async fn kill_process_tree(pid: u32) {
    #[cfg(target_os = "windows")]
    {
        let _ = silent_command("taskkill")
            .args(["/F", "/T", "/PID", &pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
    }
    #[cfg(unix)]
    {
        // Send SIGTERM then SIGKILL to the entire process group (-pid)
        let neg_pgid = format!("-{pid}");
        let _ = Command::new("kill")
            .args(["-TERM", "--", &neg_pgid])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
        let _ = Command::new("kill")
            .args(["-KILL", "--", &neg_pgid])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
    }
}

/// Creates a hidden staging directory inside `output_dir` (same filesystem for O(1) rename
/// and avoids filling Arch Linux RAM `/tmp` tmpfs on large 4K files), with `temp_dir()` fallback.
pub fn create_staging_dir(output_dir: &Path, prefix: &str) -> Result<PathBuf, String> {
    let dir_name = format!(".{prefix}-{}", uuid::Uuid::new_v4());
    let preferred = output_dir.join(&dir_name);
    if std::fs::create_dir_all(&preferred).is_ok() {
        return Ok(preferred);
    }
    let fallback = std::env::temp_dir().join(dir_name);
    std::fs::create_dir_all(&fallback)
        .map_err(|e| format!("Failed to create temporary staging folder: {e}"))?;
    Ok(fallback)
}

pub fn format_duration(secs_opt: Option<f64>) -> String {
    let Some(secs_f) = secs_opt else {
        return "--:--".to_string();
    };
    if !secs_f.is_finite() || secs_f < 0.0 {
        return "--:--".to_string();
    }
    let total = secs_f.round() as u64;
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let seconds = total % 60;
    if hours > 0 {
        format!("{hours:02}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes:02}:{seconds:02}")
    }
}

pub fn format_eta_seconds(secs: f64) -> String {
    if !secs.is_finite() || secs <= 0.0 {
        return "00:00".to_string();
    }
    format_duration(Some(secs))
}

pub fn sanitize_stem(name: &str) -> String {
    #[cfg(target_os = "windows")]
    let forbidden: &[char] = &['<', '>', ':', '"', '/', '\\', '|', '?', '*'];
    #[cfg(not(target_os = "windows"))]
    let forbidden: &[char] = &['/'];

    let cleaned: String = name
        .chars()
        .map(|c| {
            if forbidden.contains(&c) || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_end_matches('.');
    if trimmed.is_empty() {
        "media_output".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Resolves a destination path inside `output_dir` guaranteed not to overwrite any existing file.
/// When a collision exists (or `force_suffix` is true), appends `_{suffix}` (e.g. `_h264.mp4`).
pub fn resolve_unique_output_path(
    output_dir: &Path,
    raw_stem: &str,
    ext: &str,
    disambiguator_suffix: Option<&str>,
    force_suffix: bool,
) -> PathBuf {
    let stem = sanitize_stem(raw_stem);
    let clean_ext = ext.trim_start_matches('.');

    if !force_suffix {
        let primary = output_dir.join(format!("{stem}.{clean_ext}"));
        if !primary.exists() {
            return primary;
        }
    }

    if let Some(raw_tag) = disambiguator_suffix {
        let suffix = raw_tag.trim_start_matches('_');
        let tagged = output_dir.join(format!("{stem}_{suffix}.{clean_ext}"));
        if !tagged.exists() {
            return tagged;
        }
        for counter in 2..10_000 {
            let candidate = output_dir.join(format!("{stem}_{suffix}_{counter}.{clean_ext}"));
            if !candidate.exists() {
                return candidate;
            }
        }
    }

    for counter in 1..10_000 {
        let candidate = output_dir.join(format!("{stem}_{counter}.{clean_ext}"));
        if !candidate.exists() {
            return candidate;
        }
    }

    output_dir.join(format!("{stem}_{}.{clean_ext}", uuid::Uuid::new_v4()))
}

pub fn default_downloads_dir() -> PathBuf {
    dirs::download_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join("Downloads")))
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
}

fn settings_file_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_config_dir()
        .map_err(|e| format!("Failed to resolve config directory: {e}"))?;
    Ok(dir.join("settings.json"))
}

pub fn load_app_settings(app: &AppHandle) -> AppSettings {
    if let Ok(path) = settings_file_path(app) {
        if let Ok(raw) = std::fs::read_to_string(&path) {
            if let Ok(parsed) = serde_json::from_str::<AppSettings>(&raw) {
                if !parsed.output_dir.trim().is_empty() {
                    return parsed;
                }
            }
        }
    }
    AppSettings {
        output_dir: default_downloads_dir().to_string_lossy().to_string(),
    }
}

pub fn save_app_settings(app: &AppHandle, settings: &AppSettings) -> Result<(), String> {
    let path = settings_file_path(app)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create config directory: {e}"))?;
    }
    let json = serde_json::to_string_pretty(settings)
        .map_err(|e| format!("Failed to serialize settings: {e}"))?;
    std::fs::write(&path, json).map_err(|e| format!("Failed to save settings: {e}"))?;
    Ok(())
}

async fn check_binary_version(bin: &str, args: &[&str]) -> Option<String> {
    let output = silent_command(bin)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .await
        .ok()?;

    if !output.status.success() {
        return None;
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let first_line = stdout.lines().next().unwrap_or("").trim().to_string();
    if first_line.is_empty() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let fallback = stderr.lines().next().unwrap_or("installed").trim().to_string();
        Some(fallback)
    } else {
        Some(first_line)
    }
}

fn detect_platform_id() -> String {
    #[cfg(target_os = "linux")]
    {
        if let Ok(os_release) = std::fs::read_to_string("/etc/os-release") {
            let lower = os_release.to_lowercase();
            if lower.contains("id=arch") || lower.contains("id_like=arch") || lower.contains("id_like=\"arch\"") {
                return "arch".to_string();
            }
        }
    }
    std::env::consts::OS.to_string()
}

#[tauri::command]
pub async fn check_dependencies() -> Result<DependencyStatus, String> {
    let (yt_dlp_ver, ffmpeg_ver, ffprobe_ver) = tokio::join!(
        check_binary_version("yt-dlp", &["--version"]),
        check_binary_version("ffmpeg", &["-version"]),
        check_binary_version("ffprobe", &["-version"]),
    );

    let clean_ffmpeg = ffmpeg_ver.as_ref().map(|line| {
        line.split("Copyright")
            .next()
            .unwrap_or(line)
            .trim()
            .to_string()
    });

    Ok(DependencyStatus {
        yt_dlp_installed: yt_dlp_ver.is_some(),
        yt_dlp_version: yt_dlp_ver,
        ffmpeg_installed: clean_ffmpeg.is_some(),
        ffmpeg_version: clean_ffmpeg,
        ffprobe_installed: ffprobe_ver.is_some(),
        os: detect_platform_id(),
    })
}

#[tauri::command]
pub async fn get_settings(app: AppHandle) -> Result<AppSettings, String> {
    Ok(load_app_settings(&app))
}

#[tauri::command]
pub async fn set_output_dir(app: AppHandle, output_dir: String) -> Result<AppSettings, String> {
    let trimmed = output_dir.trim();
    if trimmed.is_empty() {
        return Err("Output directory cannot be empty.".to_string());
    }
    let path = PathBuf::from(trimmed);
    std::fs::create_dir_all(&path)
        .map_err(|e| format!("Unable to access or create directory '{trimmed}': {e}"))?;

    let settings = AppSettings {
        output_dir: path.to_string_lossy().to_string(),
    };
    save_app_settings(&app, &settings)?;
    Ok(settings)
}

#[tauri::command]
pub async fn open_folder(path: String) -> Result<(), String> {
    let target = PathBuf::from(path.trim());
    let dir_to_open = if target.is_file() {
        target
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or(target)
    } else {
        if !target.exists() {
            std::fs::create_dir_all(&target)
                .map_err(|e| format!("Could not create directory: {e}"))?;
        }
        target
    };

    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(&dir_to_open)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Failed to launch Explorer: {e}"))?;
    }

    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(&dir_to_open)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Failed to open Finder: {e}"))?;
    }

    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(&dir_to_open)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Failed to open file manager via xdg-open: {e}"))?;
    }

    Ok(())
}
