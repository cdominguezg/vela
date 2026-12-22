use std::io;
use std::path::{Path, PathBuf};

use base64::engine::general_purpose::STANDARD;
use base64::Engine;

const CA_FILE: &str = "ca-certificates.pem";

/// Writes the root certificates the system trusts to a PEM file. Exported again
/// on every run, so it follows operating system updates and user settings.
pub fn export_system_roots(directory: &Path) -> io::Result<PathBuf> {
    let roots = rustls_native_certs::load_native_certs();
    if roots.certs.is_empty() {
        return Err(io::Error::other("the system trust store is empty"));
    }
    let pem = roots
        .certs
        .iter()
        .map(|certificate| to_pem(certificate))
        .collect::<String>();

    std::fs::create_dir_all(directory)?;
    let path = directory.join(CA_FILE);
    std::fs::write(&path, pem)?;
    Ok(path)
}

fn to_pem(der: &[u8]) -> String {
    let encoded = STANDARD.encode(der);
    let mut pem = String::from("-----BEGIN CERTIFICATE-----\n");
    for (index, character) in encoded.chars().enumerate() {
        if index > 0 && index % 64 == 0 {
            pem.push('\n');
        }
        pem.push(character);
    }
    pem.push_str("\n-----END CERTIFICATE-----\n");
    pem
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exports_the_system_roots_as_pem() {
        let directory = std::env::temp_dir().join(format!("vela-{}", uuid::Uuid::new_v4()));

        let path = export_system_roots(&directory).expect("export");
        let pem = std::fs::read_to_string(&path).expect("read");
        std::fs::remove_dir_all(&directory).expect("clean up");

        assert!(pem.matches("-----BEGIN CERTIFICATE-----").count() > 50);
        assert!(pem.lines().all(|line| line.len() <= 64));
    }
}
