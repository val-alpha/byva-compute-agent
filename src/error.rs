use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("konfigurasi tidak valid: {0}")]
    Config(String),

    #[error("koneksi ke MCP Byva-Brain gagal: {0}")]
    Mcp(String),

    #[error("autentikasi ke Byva-Brain ditolak (401/403): periksa BYVA_TOKEN")]
    Auth,

    #[error("tool MCP '{tool}' gagal: {message}")]
    Tool { tool: String, message: String },

    #[error("gagal mengurai data: {0}")]
    Parse(String),

    #[error("tidak ditemukan: {0}")]
    NotFound(String),

    #[error("tugas {id} tidak ditemukan")]
    TaskNotFound { id: String },

    #[error("tugas {id} gagal: {message}")]
    TaskFailed { id: String, message: String },

    #[error("timeout operasi: {0}")]
    Timeout(String),

    #[error("gagal sementara setelah {attempts} percobaan: {last_error}")]
    Transient { attempts: u32, last_error: String },

    #[error("kesalahan internal: {0}")]
    Internal(String),
}

impl Error {
    pub fn is_retryable(&self) -> bool {
        matches!(
            self,
            Error::Mcp(_) | Error::Timeout(_) | Error::Transient { .. }
        )
    }
}

pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hanya_error_sementara_yang_bisa_diulang() {
        assert!(Error::Mcp("koneksi putus".into()).is_retryable());
        assert!(Error::Timeout("30s".into()).is_retryable());
        assert!(!Error::Auth.is_retryable());
        assert!(!Error::Config("url kosong".into()).is_retryable());
        assert!(!Error::Tool {
            tool: "write_note".into(),
            message: "catatan tidak valid".into()
        }
        .is_retryable());
    }

    #[test]
    fn pesan_error_dalam_bahasa_indonesia() {
        let e = Error::Config("BYVA_TOKEN kosong".into());
        assert_eq!(e.to_string(), "konfigurasi tidak valid: BYVA_TOKEN kosong");
    }
}
