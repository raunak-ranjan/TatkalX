use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::AppHandle;
use tauri_plugin_opener::OpenerExt;
use thiserror::Error;

pub const OFFICIAL_IRCTC_HOST: &str = "www.irctc.co.in";
pub const OFFICIAL_IRCTC_URL: &str = "https://www.irctc.co.in/nget/train-search";
const DUPLICATE_LAUNCH_COOLDOWN: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserReadiness {
    pub ready: bool,
    pub handler: Option<String>,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChromeStatus {
    pub installed: bool,
    pub executable_path: Option<String>,
    pub is_running: bool,
    pub is_default_https_browser: bool,
    pub tab_reuse_supported: bool,
    pub password_manager_note: String,
    pub detail: String,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum BrowserError {
    #[error("Blocked URL '{url}': only the official IRCTC train-search page ({OFFICIAL_IRCTC_URL}) is permitted.")]
    DisallowedUrl { url: String },
    #[error("Duplicate browser launch suppressed (cooldown active).")]
    DuplicateLaunchSuppressed,
    #[error("Default browser is unavailable or not configured for HTTPS links.")]
    BrowserUnavailable,
    #[error("Failed to open official IRCTC page: {reason}")]
    OpenFailed { reason: String },
}

pub fn validate_official_irctc_url(url: &str) -> Result<(), BrowserError> {
    let trimmed = url.trim();
    if trimmed == OFFICIAL_IRCTC_URL
        && trimmed.starts_with("https://")
        && trimmed
            .strip_prefix("https://")
            .and_then(|rest| rest.split('/').next())
            == Some(OFFICIAL_IRCTC_HOST)
    {
        Ok(())
    } else {
        Err(BrowserError::DisallowedUrl {
            url: url.to_string(),
        })
    }
}

pub trait UrlOpener: Send + Sync {
    fn open_official_irctc(&self) -> Result<(), BrowserError>;
    fn check_readiness(&self) -> BrowserReadiness {
        BrowserReadiness {
            ready: true,
            handler: Some("System default HTTPS browser".to_string()),
            detail: "Default browser handler available.".to_string(),
        }
    }
}

#[derive(Default)]
struct LaunchGuardState {
    in_flight: bool,
    last_success: Option<Instant>,
}

struct InFlightReset<'a> {
    state: &'a Mutex<LaunchGuardState>,
    succeeded: bool,
}

impl Drop for InFlightReset<'_> {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.state.lock() {
            guard.in_flight = false;
            if self.succeeded {
                guard.last_success = Some(Instant::now());
            }
        }
    }
}

/// Wraps any `UrlOpener` with URL allowlist enforcement, atomic in-flight
/// serialization, and duplicate-launch cooldown protection.
/// Failed launches clear `in_flight` without setting the cooldown timestamp.
pub struct GuardedUrlOpener<T: UrlOpener> {
    inner: T,
    state: Mutex<LaunchGuardState>,
    cooldown: Duration,
}

impl<T: UrlOpener> GuardedUrlOpener<T> {
    pub fn new(inner: T) -> Self {
        Self::with_cooldown(inner, DUPLICATE_LAUNCH_COOLDOWN)
    }

    pub fn with_cooldown(inner: T, cooldown: Duration) -> Self {
        Self {
            inner,
            state: Mutex::new(LaunchGuardState::default()),
            cooldown,
        }
    }
}

impl<T: UrlOpener> UrlOpener for GuardedUrlOpener<T> {
    fn open_official_irctc(&self) -> Result<(), BrowserError> {
        validate_official_irctc_url(OFFICIAL_IRCTC_URL)?;
        let now = Instant::now();
        {
            let mut guard = self.state.lock().map_err(|_| BrowserError::OpenFailed {
                reason: "Browser launch guard lock poisoned".to_string(),
            })?;
            if guard.in_flight {
                return Err(BrowserError::DuplicateLaunchSuppressed);
            }
            if let Some(prev) = guard.last_success {
                if now.duration_since(prev) < self.cooldown {
                    return Err(BrowserError::DuplicateLaunchSuppressed);
                }
            }
            guard.in_flight = true;
        }

        let mut reset = InFlightReset {
            state: &self.state,
            succeeded: false,
        };
        self.inner.open_official_irctc()?;
        reset.succeeded = true;
        Ok(())
    }

    fn check_readiness(&self) -> BrowserReadiness {
        self.inner.check_readiness()
    }
}

pub struct TauriUrlOpener {
    app: AppHandle,
}

impl TauriUrlOpener {
    pub fn new(app: AppHandle) -> Self {
        Self { app }
    }
}

impl UrlOpener for TauriUrlOpener {
    fn open_official_irctc(&self) -> Result<(), BrowserError> {
        validate_official_irctc_url(OFFICIAL_IRCTC_URL)?;
        let readiness = self.check_readiness();
        if !readiness.ready {
            return Err(BrowserError::BrowserUnavailable);
        }
        self.app
            .opener()
            .open_url(OFFICIAL_IRCTC_URL, None::<&str>)
            .map_err(|e| BrowserError::OpenFailed {
                reason: e.to_string(),
            })
    }

    fn check_readiness(&self) -> BrowserReadiness {
        check_windows_https_handler()
    }
}

#[cfg(windows)]
fn check_windows_https_handler() -> BrowserReadiness {
    use std::ptr::null_mut;
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER,
        KEY_READ, REG_SZ,
    };

    fn read_reg_sz(root: HKEY, subkey: &str, value_name: &str) -> Option<String> {
        let subkey_w: Vec<u16> = format!("{subkey}\0").encode_utf16().collect();
        let val_w: Vec<u16> = format!("{value_name}\0").encode_utf16().collect();
        let mut hkey: HKEY = null_mut();
        if unsafe { RegOpenKeyExW(root, subkey_w.as_ptr(), 0, KEY_READ, &mut hkey) } != 0 {
            return None;
        }
        let mut buf = [0u16; 256];
        let mut buf_bytes = (buf.len() * 2) as u32;
        let mut val_type = 0u32;
        let status = unsafe {
            RegQueryValueExW(
                hkey,
                val_w.as_ptr(),
                null_mut(),
                &mut val_type,
                buf.as_mut_ptr() as *mut u8,
                &mut buf_bytes,
            )
        };
        unsafe {
            RegCloseKey(hkey);
        }
        if status == 0 && val_type == REG_SZ {
            let len = (buf_bytes as usize / 2).saturating_sub(1);
            let s = String::from_utf16_lossy(&buf[..len])
                .trim_end_matches('\0')
                .trim()
                .to_string();
            if !s.is_empty() {
                return Some(s);
            }
        }
        None
    }

    if let Some(prog_id) = read_reg_sz(
        HKEY_CURRENT_USER,
        "Software\\Microsoft\\Windows\\Shell\\Associations\\UrlAssociations\\https\\UserChoice",
        "ProgId",
    ) {
        let cmd_subkey = format!("{prog_id}\\shell\\open\\command");
        let user_cmd_subkey = format!("Software\\Classes\\{prog_id}\\shell\\open\\command");
        let has_cmd = read_reg_sz(HKEY_CLASSES_ROOT, &cmd_subkey, "").is_some()
            || read_reg_sz(HKEY_CURRENT_USER, &user_cmd_subkey, "").is_some();
        if has_cmd {
            return BrowserReadiness {
                ready: true,
                handler: Some(prog_id.clone()),
                detail: format!("Default HTTPS browser ready ({prog_id})."),
            };
        }
        return BrowserReadiness {
            ready: false,
            handler: Some(prog_id.clone()),
            detail: format!("Configured HTTPS handler '{prog_id}' has no open command."),
        };
    }

    if read_reg_sz(HKEY_CLASSES_ROOT, "https\\shell\\open\\command", "").is_some() {
        return BrowserReadiness {
            ready: true,
            handler: Some("https".to_string()),
            detail: "Default HTTPS shell handler ready.".to_string(),
        };
    }

    BrowserReadiness {
        ready: false,
        handler: None,
        detail: "No default HTTPS browser handler is configured in Windows.".to_string(),
    }
}

#[cfg(not(windows))]
fn check_windows_https_handler() -> BrowserReadiness {
    BrowserReadiness {
        ready: true,
        handler: Some("OS default browser".to_string()),
        detail: "Default browser handler available.".to_string(),
    }
}

pub fn evaluate_chrome_status(
    existing_exe: Option<&Path>,
    is_running: bool,
    https_readiness: &BrowserReadiness,
) -> ChromeStatus {
    let is_default = https_readiness
        .handler
        .as_deref()
        .map(|h| h.to_ascii_lowercase().contains("chrome"))
        .unwrap_or(false);

    match existing_exe {
        Some(path) => ChromeStatus {
            installed: true,
            executable_path: Some(path.to_string_lossy().to_string()),
            is_running,
            is_default_https_browser: is_default,
            tab_reuse_supported: false,
            password_manager_note: "Uses your existing default Chrome profile so Google Chrome Password Manager handles saved IRCTC credentials natively. TatkalX never reads Chrome password files.".to_string(),
            detail: if is_running {
                "Google Chrome is installed and running. Launching official IRCTC in your existing Chrome session.".to_string()
            } else {
                "Google Chrome is installed (not currently running). Launching official IRCTC in your default Chrome profile.".to_string()
            },
        },
        None => ChromeStatus {
            installed: false,
            executable_path: None,
            is_running: false,
            is_default_https_browser: is_default,
            tab_reuse_supported: false,
            password_manager_note: "Google Chrome was not found in standard Windows locations. Install Chrome or use the default browser fallback.".to_string(),
            detail: "Google Chrome executable not detected in standard Windows installation paths.".to_string(),
        },
    }
}

pub fn detect_chrome_status() -> ChromeStatus {
    let readiness = check_windows_https_handler();
    #[cfg(windows)]
    {
        let candidates = windows_chrome_candidates();
        let found = candidates.into_iter().find(|p| p.is_file());
        let is_running = is_windows_chrome_running();
        evaluate_chrome_status(found.as_deref(), is_running, &readiness)
    }
    #[cfg(not(windows))]
    {
        evaluate_chrome_status(None, false, &readiness)
    }
}

#[cfg(windows)]
fn windows_chrome_candidates() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for env_key in ["ProgramFiles", "ProgramFiles(x86)", "LocalAppData"] {
        if let Ok(base) = std::env::var(env_key) {
            paths.push(
                PathBuf::from(base)
                    .join("Google")
                    .join("Chrome")
                    .join("Application")
                    .join("chrome.exe"),
            );
        }
    }
    paths
}

#[cfg(windows)]
fn is_windows_chrome_running() -> bool {
    std::process::Command::new("tasklist")
        .args(["/FI", "IMAGENAME eq chrome.exe", "/NH"])
        .output()
        .map(|out| {
            let text = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
            text.contains("chrome.exe")
        })
        .unwrap_or(false)
}

/// Launches the official IRCTC train-search URL inside the user's existing
/// Chrome installation (default profile, no remote debugging flags, no profile
/// switching), or falls back cleanly with an explicit error if Chrome is absent.
pub fn launch_irctc_in_existing_chrome() -> Result<ChromeStatus, BrowserError> {
    validate_official_irctc_url(OFFICIAL_IRCTC_URL)?;
    let status = detect_chrome_status();
    let Some(ref exe) = status.executable_path else {
        return Err(BrowserError::BrowserUnavailable);
    };
    std::process::Command::new(exe)
        .arg(OFFICIAL_IRCTC_URL)
        .spawn()
        .map_err(|e| BrowserError::OpenFailed {
            reason: format!("Failed to launch Google Chrome: {e}"),
        })?;
    Ok(status)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Barrier};

    struct CountingOpener {
        count: AtomicUsize,
        should_fail: AtomicBool,
        delay: Duration,
    }

    impl CountingOpener {
        fn new(should_fail: bool, delay: Duration) -> Self {
            Self {
                count: AtomicUsize::new(0),
                should_fail: AtomicBool::new(should_fail),
                delay,
            }
        }
    }

    impl UrlOpener for CountingOpener {
        fn open_official_irctc(&self) -> Result<(), BrowserError> {
            if !self.delay.is_zero() {
                std::thread::sleep(self.delay);
            }
            if self.should_fail.load(Ordering::SeqCst) {
                return Err(BrowserError::OpenFailed {
                    reason: "No default browser".to_string(),
                });
            }
            self.count.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    struct UnavailableOpener;

    impl UrlOpener for UnavailableOpener {
        fn open_official_irctc(&self) -> Result<(), BrowserError> {
            if !self.check_readiness().ready {
                return Err(BrowserError::BrowserUnavailable);
            }
            Ok(())
        }

        fn check_readiness(&self) -> BrowserReadiness {
            BrowserReadiness {
                ready: false,
                handler: None,
                detail: "No HTTPS browser configured.".to_string(),
            }
        }
    }

    #[test]
    fn allows_only_official_irctc_url() {
        assert_eq!(validate_official_irctc_url(OFFICIAL_IRCTC_URL), Ok(()));
        assert_eq!(
            validate_official_irctc_url("https://example.com"),
            Err(BrowserError::DisallowedUrl {
                url: "https://example.com".to_string()
            })
        );
        assert_eq!(
            validate_official_irctc_url("https://www.irctc.co.in/nget/payment"),
            Err(BrowserError::DisallowedUrl {
                url: "https://www.irctc.co.in/nget/payment".to_string()
            })
        );
        assert_eq!(
            validate_official_irctc_url("http://www.irctc.co.in/nget/train-search"),
            Err(BrowserError::DisallowedUrl {
                url: "http://www.irctc.co.in/nget/train-search".to_string()
            })
        );
    }

    #[test]
    fn suppresses_duplicate_browser_launches_within_cooldown() {
        let guarded = GuardedUrlOpener::with_cooldown(
            CountingOpener::new(false, Duration::ZERO),
            Duration::from_secs(60),
        );
        assert_eq!(guarded.open_official_irctc(), Ok(()));
        assert_eq!(
            guarded.open_official_irctc(),
            Err(BrowserError::DuplicateLaunchSuppressed)
        );
        assert_eq!(guarded.inner.count.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn concurrent_launches_allow_only_one_and_failed_launch_releases_guard() {
        let guarded = Arc::new(GuardedUrlOpener::with_cooldown(
            CountingOpener::new(false, Duration::from_millis(25)),
            Duration::from_secs(60),
        ));
        let barrier = Arc::new(Barrier::new(4));
        let mut handles = Vec::new();
        for _ in 0..4 {
            let g = Arc::clone(&guarded);
            let b = Arc::clone(&barrier);
            handles.push(std::thread::spawn(move || {
                b.wait();
                g.open_official_irctc()
            }));
        }
        let results: Vec<Result<(), BrowserError>> =
            handles.into_iter().map(|h| h.join().unwrap()).collect();
        assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
        assert_eq!(
            results
                .iter()
                .filter(|r| matches!(r, Err(BrowserError::DuplicateLaunchSuppressed)))
                .count(),
            3
        );
        assert_eq!(guarded.inner.count.load(Ordering::SeqCst), 1);

        // Failed launch must NOT permanently lock or set cooldown
        let retry_guarded = GuardedUrlOpener::with_cooldown(
            CountingOpener::new(true, Duration::ZERO),
            Duration::from_secs(60),
        );
        assert!(matches!(
            retry_guarded.open_official_irctc(),
            Err(BrowserError::OpenFailed { .. })
        ));
        retry_guarded
            .inner
            .should_fail
            .store(false, Ordering::SeqCst);
        assert_eq!(retry_guarded.open_official_irctc(), Ok(()));
        assert_eq!(retry_guarded.inner.count.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn unavailable_browser_readiness_returns_clear_error() {
        let opener = GuardedUrlOpener::new(UnavailableOpener);
        assert!(!opener.check_readiness().ready);
        assert_eq!(
            opener.open_official_irctc(),
            Err(BrowserError::BrowserUnavailable)
        );
    }

    #[test]
    fn evaluates_chrome_installation_and_running_detection() {
        let ready = BrowserReadiness {
            ready: true,
            handler: Some("ChromeHTML".to_string()),
            detail: "Default HTTPS browser ready (ChromeHTML).".to_string(),
        };
        let exe = PathBuf::from(r"C:\Program Files\Google\Chrome\Application\chrome.exe");

        let running_status = evaluate_chrome_status(Some(&exe), true, &ready);
        assert!(running_status.installed);
        assert!(running_status.is_running);
        assert!(running_status.is_default_https_browser);
        assert!(!running_status.tab_reuse_supported);
        assert!(running_status.detail.contains("running"));

        let missing_status = evaluate_chrome_status(None, false, &ready);
        assert!(!missing_status.installed);
        assert!(!missing_status.is_running);
        assert!(missing_status.executable_path.is_none());
    }
}
