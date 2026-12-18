//! The portable Windows Tectonic executable ships without fonts.conf.
//! Scope the fallback to one child, including when running as LocalService.
use anyhow::{Context, Result, bail};
use std::{fs, process::Command};

const OVERRIDES: [&str; 3] = ["FONTCONFIG_FILE", "FONTCONFIG_PATH", "FONTCONFIG_SYSROOT"];

// Keep the returned directory alive until the child has exited. Never put a
// configuration file in the manuscript directory or change the host environment.
pub(crate) fn prepare(name: &str, cmd: &mut Command) -> Result<Option<tempfile::TempDir>> {
    if !cfg!(windows) || name != "tectonic" {
        return Ok(None);
    }
    fallback(cmd, |key| {
        std::env::var_os(key).is_some_and(|v| !v.is_empty())
    })
}

fn fallback(
    cmd: &mut Command,
    configured: impl Fn(&str) -> bool,
) -> Result<Option<tempfile::TempDir>> {
    if OVERRIDES.into_iter().any(configured) {
        return Ok(None);
    }
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("fonts.conf");
    let cache = dir.path().join("cache");
    fs::create_dir(&cache)?;
    let location = cache.to_str().context("unsupported font cache path")?;
    // Fontconfig resolves WINDOWSFONTDIR using the Windows API.
    let xml = format!(
        "<fontconfig><dir>WINDOWSFONTDIR</dir><cachedir>{}</cachedir></fontconfig>",
        quick_xml::escape::escape(location)
    );
    fs::write(&path, xml)?;
    cmd.env("FONTCONFIG_FILE", path);
    Ok(Some(dir))
}

pub(crate) fn verify(stderr: &str) -> Result<()> {
    if let Some(line) = stderr
        .lines()
        .find(|s| s.contains("Fontconfig error:") || s.contains("Fontconfig warning:"))
    {
        bail!("Windows Tectonic font configuration failed: {line}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_fontconfig_is_private_to_the_child() -> Result<()> {
        let mut cmd = Command::new("tectonic");
        let dir = fallback(&mut cmd, |_| false)?.unwrap();
        let file = dir.path().join("fonts.conf");
        assert!(
            cmd.get_envs().any(|(key, value)| {
                key == "FONTCONFIG_FILE" && value == Some(file.as_os_str())
            })
        );
        let xml = fs::read_to_string(&file)?;
        let doc = roxmltree::Document::parse(&xml)?;
        let field = |name: &str| {
            doc.descendants()
                .find(|n| n.has_tag_name(name))
                .unwrap()
                .text()
        };
        assert_eq!(field("dir"), Some("WINDOWSFONTDIR"));
        assert_eq!(field("cachedir"), dir.path().join("cache").to_str());
        drop(dir);
        assert!(!file.exists());
        Ok(())
    }

    #[test]
    fn explicit_font_configuration_is_preserved() -> Result<()> {
        for key in OVERRIDES {
            let mut cmd = Command::new("tectonic");
            assert!(fallback(&mut cmd, |name| name == key)?.is_none());
            assert_eq!(cmd.get_envs().count(), 0);
        }
        Ok(())
    }

    #[test]
    fn successful_exit_cannot_hide_a_broken_font_configuration() {
        assert!(verify("note: Running TeX ...").is_ok());
        assert!(verify("Fontconfig error: Cannot load default config file: (null)").is_err());
        assert!(verify("Fontconfig warning: no <cachedir> elements found.").is_err());
    }
}
