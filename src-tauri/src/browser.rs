use tauri::AppHandle;
use tauri_plugin_opener::OpenerExt;
use thiserror::Error;

pub const OFFICIAL_IRCTC_URL: &str = "https://www.irctc.co.in/nget/train-search";

#[derive(Debug, Error, PartialEq, Eq)]
pub enum BrowserError {
    #[error("Blocked URL '{url}': only the official IRCTC train-search page is permitted.")]
    DisallowedUrl { url: String },
    #[error("Failed to open official IRCTC page: {reason}")]
    OpenFailed { reason: String },
}

pub fn validate_official_irctc_url(url: &str) -> Result<(), BrowserError> {
    if url == OFFICIAL_IRCTC_URL {
        Ok(())
    } else {
        Err(BrowserError::DisallowedUrl {
            url: url.to_string(),
        })
    }
}

pub trait UrlOpener: Send + Sync {
    fn open_official_irctc(&self) -> Result<(), BrowserError>;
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
        self.app
            .opener()
            .open_url(OFFICIAL_IRCTC_URL, None::<&str>)
            .map_err(|e| BrowserError::OpenFailed {
                reason: e.to_string(),
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    }
}
