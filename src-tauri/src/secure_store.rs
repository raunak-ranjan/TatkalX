use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SecureStoreError {
    #[error("OS data protection failed (code {code})")]
    ProtectionFailed { code: u32 },
    #[error("OS data unprotection failed (code {code})")]
    UnprotectionFailed { code: u32 },
    #[error("Invalid stored payload encoding: {0}")]
    InvalidEncoding(String),
}

pub fn protection_mode_label() -> &'static str {
    #[cfg(windows)]
    {
        "Windows DPAPI (current-user OS-backed)"
    }
    #[cfg(not(windows))]
    {
        "Prototype-only local encoding (non-Windows)"
    }
}

pub fn protect_string(plaintext: &str) -> Result<String, SecureStoreError> {
    #[cfg(windows)]
    {
        windows_dpapi::protect(plaintext.as_bytes())
    }
    #[cfg(not(windows))]
    {
        Ok(format!("proto:{}", STANDARD.encode(plaintext.as_bytes())))
    }
}

pub fn unprotect_string(stored: &str) -> Result<String, SecureStoreError> {
    if let Some(b64) = stored.strip_prefix("dpapi:") {
        #[cfg(windows)]
        {
            let bytes = STANDARD
                .decode(b64)
                .map_err(|e| SecureStoreError::InvalidEncoding(e.to_string()))?;
            let plain = windows_dpapi::unprotect(&bytes)?;
            String::from_utf8(plain).map_err(|e| SecureStoreError::InvalidEncoding(e.to_string()))
        }
        #[cfg(not(windows))]
        {
            let _ = b64;
            Err(SecureStoreError::InvalidEncoding(
                "DPAPI payload cannot be decrypted on non-Windows".to_string(),
            ))
        }
    } else if let Some(b64) = stored.strip_prefix("proto:") {
        let bytes = STANDARD
            .decode(b64)
            .map_err(|e| SecureStoreError::InvalidEncoding(e.to_string()))?;
        String::from_utf8(bytes).map_err(|e| SecureStoreError::InvalidEncoding(e.to_string()))
    } else {
        Err(SecureStoreError::InvalidEncoding(
            "Missing protection prefix".to_string(),
        ))
    }
}

#[cfg(windows)]
mod windows_dpapi {
    use super::*;
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::{GetLastError, LocalFree};
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    pub fn protect(data: &[u8]) -> Result<String, SecureStoreError> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(data.len())
                .map_err(|_| SecureStoreError::InvalidEncoding("Payload too large".to_string()))?,
            pbData: data.as_ptr() as *mut u8,
        };
        let mut output = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: null_mut(),
        };

        let ok = unsafe {
            CryptProtectData(
                &input,
                null(),
                null(),
                null_mut(),
                null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };

        if ok == 0 {
            let code = unsafe { GetLastError() };
            return Err(SecureStoreError::ProtectionFailed { code });
        }

        let slice = unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) };
        let encoded = format!("dpapi:{}", STANDARD.encode(slice));
        unsafe {
            LocalFree(output.pbData as _);
        }
        Ok(encoded)
    }

    pub fn unprotect(data: &[u8]) -> Result<Vec<u8>, SecureStoreError> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(data.len())
                .map_err(|_| SecureStoreError::InvalidEncoding("Payload too large".to_string()))?,
            pbData: data.as_ptr() as *mut u8,
        };
        let mut output = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: null_mut(),
        };

        let ok = unsafe {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null_mut(),
                null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };

        if ok == 0 {
            let code = unsafe { GetLastError() };
            return Err(SecureStoreError::UnprotectionFailed { code });
        }

        let plain =
            unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) }.to_vec();
        unsafe {
            LocalFree(output.pbData as _);
        }
        Ok(plain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_passenger_payload() {
        let secret = r#"[{"name":"Aarav Sharma","age":29}]"#;
        let protected = protect_string(secret).expect("protect should succeed");
        assert_ne!(protected, secret);
        #[cfg(windows)]
        assert!(protected.starts_with("dpapi:"));

        let restored = unprotect_string(&protected).expect("unprotect should succeed");
        assert_eq!(restored, secret);
    }

    #[test]
    fn rejects_corrupted_payload() {
        let err = unprotect_string("dpapi:not-valid-base64!!!").unwrap_err();
        assert!(matches!(err, SecureStoreError::InvalidEncoding(_)));
    }
}
