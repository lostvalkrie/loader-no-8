use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use tauri::{AppHandle, Manager, State};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{mpsc, Mutex};

use crate::models::{AppSettings, DependencyStatus, YtDlpUpdateResult};

#[cfg(target_os = "windows")]
pub const CREATE_NO_WINDOW: u32 = 0x08000000;

/// Build an async `tokio::process::Command`:
/// - On Windows: sets `CREATE_NO_WINDOW` so console windows never pop up.
/// - On Unix/Linux: isolates the child into its own process group (`pgid = pid`)
///   so cancelling kills the entire process tree (`yt-dlp` + child `ffmpeg`).
static RESOURCE_DIR: OnceLock<PathBuf> = OnceLock::new();
static LOCAL_BIN_DIR: OnceLock<PathBuf> = OnceLock::new();

pub fn init_app_dirs(resource_dir: Option<PathBuf>, local_data_dir: Option<PathBuf>) {
    if let Some(dir) = resource_dir {
        let _ = RESOURCE_DIR.set(dir);
    }
    if let Some(dir) = local_data_dir {
        let _ = LOCAL_BIN_DIR.set(dir.join("bin"));
    }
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

fn resolve_bundled_binary(program: &str) -> Option<PathBuf> {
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
                return Some(clean_path(candidate));
            }
        }
    }

    None
}

/// Resolve an external tool binary (`yt-dlp`, `ffmpeg`, `ffprobe`), preferring:
/// 1. User-writable updated binary in `%LOCALAPPDATA%/.../bin` (for self-updated `yt-dlp`)
/// 2. Bundled app resources (`.msi` package)
/// 3. System `PATH`
pub fn resolve_binary(program: &str) -> PathBuf {
    let exe_name = binary_filename(program);
    if let Some(local_bin) = LOCAL_BIN_DIR.get() {
        let local_candidate = local_bin.join(&exe_name);
        if local_candidate.is_file() {
            return clean_path(local_candidate);
        }
    }

    if let Some(bundled) = resolve_bundled_binary(program) {
        return bundled;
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

pub fn silent_command_path(program_path: &Path) -> Command {
    let mut std_cmd = std::process::Command::new(program_path);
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

pub fn silent_command(program: &str) -> Command {
    let resolved = resolve_binary(program);
    silent_command_path(&resolved)
}

pub fn spawn_process_line_reader(child: &mut Child) -> mpsc::UnboundedReceiver<(bool, String)> {
    let (tx, rx) = mpsc::unbounded_channel::<(bool, String)>();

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

    rx
}

pub struct FfmpegProgressState {
    pub out_time_secs: f64,
    pub speed: String,
}

impl FfmpegProgressState {
    pub fn new(initial_speed: &str) -> Self {
        Self {
            out_time_secs: 0.0,
            speed: initial_speed.to_string(),
        }
    }

    pub fn feed_line(&mut self, line: &str) -> bool {
        let Some((key, val)) = line.split_once('=') else {
            return false;
        };
        let key = key.trim();
        let val = val.trim();
        match key {
            "out_time_us" | "out_time_ms" => {
                if let Ok(us) = val.parse::<f64>() {
                    if us >= 0.0 {
                        self.out_time_secs = us / 1_000_000.0;
                    }
                }
                false
            }
            "speed" => {
                if !val.is_empty() && val != "N/A" {
                    self.speed = val.to_string();
                }
                false
            }
            "progress" => val == "continue",
            _ => false,
        }
    }
}

pub fn move_staged_file(src_file: &Path, dest_path: &Path) -> Result<u64, String> {
    if std::fs::rename(src_file, dest_path).is_err() {
        std::fs::copy(src_file, dest_path)
            .map_err(|e| format!("Failed moving file to output folder: {e}"))?;
        let _ = std::fs::remove_file(src_file);
    }
    Ok(std::fs::metadata(dest_path).map(|m| m.len()).unwrap_or(0))
}

/// Manages active child processes and cancellation triggers for downloads and conversions.
pub struct ProcessManager {
    pub download_cancelled: AtomicBool,
    pub download_pid: Mutex<Option<u32>>,

    pub convert_cancelled: AtomicBool,
    pub convert_pid: Mutex<Option<u32>>,
}

impl ProcessManager {
    pub fn new() -> Self {
        Self {
            download_cancelled: AtomicBool::new(false),
            download_pid: Mutex::new(None),
            convert_cancelled: AtomicBool::new(false),
            convert_pid: Mutex::new(None),
        }
    }

    pub async fn cancel_download_tree(&self) {
        self.download_cancelled.store(true, Ordering::SeqCst);
        let pid_opt = *self.download_pid.lock().await;
        if let Some(pid) = pid_opt {
            kill_process_tree(pid).await;
        }
    }

    pub async fn cancel_convert_tree(&self) {
        self.convert_cancelled.store(true, Ordering::SeqCst);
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

async fn check_path_version(bin_path: &Path, args: &[&str]) -> Option<String> {
    let output = silent_command_path(bin_path)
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
        let fallback = stderr
            .lines()
            .next()
            .unwrap_or("installed")
            .trim()
            .to_string();
        Some(fallback)
    } else {
        Some(first_line)
    }
}

async fn check_binary_version(bin: &str, args: &[&str]) -> Option<String> {
    let resolved = resolve_binary(bin);
    check_path_version(&resolved, args).await
}

#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
fn parse_yt_dlp_version(version: &str) -> Option<Vec<u32>> {
    let trimmed = version.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parts: Option<Vec<u32>> = trimmed.split('.').map(|s| s.parse::<u32>().ok()).collect();
    parts.filter(|p| !p.is_empty())
}

fn detect_platform_id() -> String {
    #[cfg(target_os = "linux")]
    {
        if let Ok(os_release) = std::fs::read_to_string("/etc/os-release") {
            let lower = os_release.to_lowercase();
            if lower.contains("id=arch")
                || lower.contains("id_like=arch")
                || lower.contains("id_like=\"arch\"")
            {
                return "arch".to_string();
            }
        }
    }
    std::env::consts::OS.to_string()
}

#[cfg(target_os = "windows")]
async fn sync_bundled_yt_dlp_if_newer() {
    let Some(local_bin) = LOCAL_BIN_DIR.get() else {
        return;
    };
    let local_exe = local_bin.join("yt-dlp.exe");
    let Some(bundled_exe) = resolve_bundled_binary("yt-dlp") else {
        return;
    };
    if !local_exe.is_file() || bundled_exe == local_exe {
        return;
    }

    let local_mtime = std::fs::metadata(&local_exe)
        .and_then(|m| m.modified())
        .ok();
    let bundled_mtime = std::fs::metadata(&bundled_exe)
        .and_then(|m| m.modified())
        .ok();
    let should_compare = match (bundled_mtime, local_mtime) {
        (Some(b), Some(l)) => b > l,
        _ => false,
    };
    if !should_compare {
        return;
    }

    let (local_ver, bundled_ver) = tokio::join!(
        check_path_version(&local_exe, &["--version"]),
        check_path_version(&bundled_exe, &["--version"]),
    );
    if let (Some(lv), Some(bv)) = (local_ver, bundled_ver) {
        if parse_yt_dlp_version(&bv) > parse_yt_dlp_version(&lv) {
            let _ = std::fs::remove_file(&local_exe);
        }
    }
}

#[tauri::command]
pub async fn check_dependencies() -> Result<DependencyStatus, String> {
    #[cfg(target_os = "windows")]
    sync_bundled_yt_dlp_if_newer().await;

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
        target.parent().map(|p| p.to_path_buf()).unwrap_or(target)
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

#[cfg(target_os = "windows")]
const YT_DLP_AUTO_CHECK_INTERVAL_SECS: u64 = 24 * 60 * 60;

#[cfg(target_os = "windows")]
fn yt_dlp_check_stamp_path(local_bin: &Path) -> PathBuf {
    local_bin
        .parent()
        .unwrap_or(local_bin)
        .join("yt-dlp-last-check.txt")
}

#[cfg(target_os = "windows")]
fn now_unix_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(target_os = "windows")]
fn should_run_auto_check(stamp_path: &Path) -> bool {
    let Ok(raw) = std::fs::read_to_string(stamp_path) else {
        return true;
    };
    let Ok(last) = raw.trim().parse::<u64>() else {
        return true;
    };
    now_unix_secs().saturating_sub(last) >= YT_DLP_AUTO_CHECK_INTERVAL_SECS
}

#[cfg(target_os = "windows")]
async fn fetch_latest_yt_dlp_tag() -> Result<String, String> {
    let output = silent_command_path(Path::new("curl.exe"))
        .args([
            "-sI",
            "--max-time",
            "12",
            "https://github.com/yt-dlp/yt-dlp/releases/latest",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .await
        .map_err(|e| format!("Failed to check yt-dlp release via curl.exe: {e}"))?;

    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "Unable to reach GitHub for yt-dlp update: {}",
            err.trim()
        ));
    }

    let headers = String::from_utf8_lossy(&output.stdout);
    for line in headers.lines() {
        let trimmed = line.trim();
        if trimmed.len() >= 9 && trimmed[..9].eq_ignore_ascii_case("location:") {
            let url = trimmed[9..].trim();
            if let Some(tag) = url.rsplit('/').next() {
                let clean_tag = tag.trim();
                if !clean_tag.is_empty() && clean_tag != "latest" {
                    return Ok(clean_tag.to_string());
                }
            }
        }
    }

    Err("Could not determine latest yt-dlp version from GitHub redirect.".to_string())
}

#[tauri::command]
pub async fn update_yt_dlp(
    state: State<'_, Arc<ProcessManager>>,
    force: bool,
) -> Result<YtDlpUpdateResult, String> {
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (&state, force);
        Ok(YtDlpUpdateResult {
            status: "unsupported".to_string(),
            previous_version: None,
            current_version: None,
            message: "Automatic yt-dlp self-update is enabled on Windows; use your system package manager.".to_string(),
        })
    }

    #[cfg(target_os = "windows")]
    {
        let local_bin = LOCAL_BIN_DIR
            .get()
            .cloned()
            .or_else(|| dirs::data_local_dir().map(|d| d.join("loader-no-8").join("bin")))
            .ok_or_else(|| "Failed to resolve local data directory for yt-dlp.".to_string())?;

        std::fs::create_dir_all(&local_bin)
            .map_err(|e| format!("Failed to create local bin directory: {e}"))?;

        let stamp_path = yt_dlp_check_stamp_path(&local_bin);
        let current_version = check_binary_version("yt-dlp", &["--version"]).await;

        if !force && current_version.is_some() && !should_run_auto_check(&stamp_path) {
            return Ok(YtDlpUpdateResult {
                status: "skipped".to_string(),
                previous_version: current_version.clone(),
                current_version,
                message: "Recent yt-dlp check already performed.".to_string(),
            });
        }

        if state.download_pid.lock().await.is_some() {
            if !force {
                return Ok(YtDlpUpdateResult {
                    status: "skipped".to_string(),
                    previous_version: current_version.clone(),
                    current_version,
                    message: "Skipped auto-update while a download is active.".to_string(),
                });
            }
            return Err(
                "Cannot update yt-dlp while a download is active. Cancel the download first."
                    .to_string(),
            );
        }

        let latest_tag = fetch_latest_yt_dlp_tag().await?;
        let _ = std::fs::write(&stamp_path, now_unix_secs().to_string());

        if let Some(ref cur) = current_version {
            if let (Some(latest_parts), Some(cur_parts)) =
                (parse_yt_dlp_version(&latest_tag), parse_yt_dlp_version(cur))
            {
                if latest_parts <= cur_parts {
                    return Ok(YtDlpUpdateResult {
                        status: "up_to_date".to_string(),
                        previous_version: Some(cur.clone()),
                        current_version: Some(cur.clone()),
                        message: format!("yt-dlp {cur} is already up to date."),
                    });
                }
            } else if latest_tag == *cur {
                return Ok(YtDlpUpdateResult {
                    status: "up_to_date".to_string(),
                    previous_version: Some(cur.clone()),
                    current_version: Some(cur.clone()),
                    message: format!("yt-dlp {cur} is already up to date."),
                });
            }
        }

        let target_exe = local_bin.join("yt-dlp.exe");
        let tmp_exe = local_bin.join(format!("yt-dlp.{}.tmp.exe", uuid::Uuid::new_v4()));

        let dl_output = silent_command_path(Path::new("curl.exe"))
            .args([
                "-fL",
                "--retry",
                "2",
                "--max-time",
                "120",
                "-o",
                &tmp_exe.to_string_lossy(),
                "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .await
            .map_err(|e| {
                let _ = std::fs::remove_file(&tmp_exe);
                format!("Failed to download yt-dlp.exe via curl.exe: {e}")
            })?;

        if !dl_output.status.success() || !tmp_exe.is_file() {
            let _ = std::fs::remove_file(&tmp_exe);
            let err = String::from_utf8_lossy(&dl_output.stderr);
            return Err(format!("Failed to download yt-dlp.exe: {}", err.trim()));
        }

        let verified_ver = check_path_version(&tmp_exe, &["--version"]).await;
        if verified_ver.is_none() {
            let _ = std::fs::remove_file(&tmp_exe);
            return Err("Downloaded yt-dlp.exe failed verification (--version).".to_string());
        }

        if state.download_pid.lock().await.is_some() {
            let _ = std::fs::remove_file(&tmp_exe);
            return Err("Download started during update; aborted yt-dlp replacement.".to_string());
        }

        let _ = std::fs::remove_file(&target_exe);
        std::fs::rename(&tmp_exe, &target_exe).map_err(|e| {
            let _ = std::fs::remove_file(&tmp_exe);
            format!("Failed to install updated yt-dlp.exe: {e}")
        })?;

        let final_ver = verified_ver.unwrap_or(latest_tag);
        Ok(YtDlpUpdateResult {
            status: "updated".to_string(),
            previous_version: current_version,
            current_version: Some(final_ver.clone()),
            message: format!("Updated yt-dlp to {final_ver}."),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{parse_yt_dlp_version, FfmpegProgressState};

    #[test]
    fn compares_yt_dlp_versions() {
        assert!(parse_yt_dlp_version("2026.11.23") > parse_yt_dlp_version("2026.11.20"));
        assert!(parse_yt_dlp_version("2026.11.23.1") > parse_yt_dlp_version("2026.11.23"));
        assert_eq!(parse_yt_dlp_version(""), None);
    }

    #[test]
    fn parses_ffmpeg_progress_lines() {
        let mut prog = FfmpegProgressState::new("--");
        assert!(!prog.feed_line("out_time_us=1500000"));
        assert_eq!(prog.out_time_secs, 1.5);
        assert!(!prog.feed_line("speed=2.4x"));
        assert_eq!(prog.speed, "2.4x");
        assert!(!prog.feed_line("speed=N/A"));
        assert_eq!(prog.speed, "2.4x");
        assert!(prog.feed_line("progress=continue"));
        assert!(!prog.feed_line("progress=end"));
    }
}
