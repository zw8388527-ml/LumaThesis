//! HTTPS is an explicit import action. Do not pass a URL to the TeX toolchain.
use super::LIMIT;
use anyhow::{Context, Result, ensure};
use std::{
    io::Read,
    net::{IpAddr, Ipv4Addr, ToSocketAddrs},
    path::PathBuf,
    process::{Command, Stdio},
    sync::mpsc,
    time::Duration,
};

// Restrict the URL grammar to the literal subset accepted by both curl and
// biblatex. No alternate authorities, credentials, escapes or signed queries.
pub(super) fn host(url: &str) -> Result<&str> {
    let (host, path) = url
        .strip_prefix("https://")
        .and_then(|s| s.split_once('/'))
        .context("expected an explicit HTTPS bibliography URL")?;
    let tld = host.rsplit_once('.').context("expected a DNS name")?.1;
    ensure!(
        url.len() <= 2048
            && host.len() <= 253
            && host.split('.').all(|label| (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-'))
            && tld.len() >= 2
            && tld.bytes().all(|b| b.is_ascii_lowercase())
            && !matches!(
                tld,
                "localhost" | "local" | "internal" | "home" | "lan" | "arpa" | "onion"
            )
            && path.split('/').all(|s| !matches!(s, "" | "." | "..")
                && s.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_~.+".contains(&c))),
        "expected a public lowercase DNS name and a literal HTTPS path without query or credentials"
    );
    Ok(host)
}

fn public(ip: Ipv4Addr) -> bool {
    !matches!(
        ip.octets(),
        [0 | 10 | 127 | 224..=255, ..]
            | [100, 64..=127, ..]
            | [169, 254, ..]
            | [172, 16..=31, ..]
            | [192, 0, 0 | 2, _]
            | [192, 88, 99, _]
            | [192, 168, ..]
            | [198, 18 | 19, ..]
            | [198, 51, 100, _]
            | [203, 0, 113, _]
    )
}

// Some user-managed DNS proxies synthesize benchmarking addresses. This
// explicit exception never applies to arbitrary URLs or other reserved blocks.
fn permitted(ip: Ipv4Addr, url: &str, github_fake_ip: bool) -> bool {
    if public(ip) {
        return true;
    }
    if !github_fake_ip || !matches!(ip.octets(), [198, 18 | 19, ..]) {
        return false;
    }
    static GITHUB_BIB: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"^https://raw\.githubusercontent\.com/[A-Za-z0-9][A-Za-z0-9-]{0,38}/[A-Za-z0-9_.-]{1,100}/[a-f0-9]{40}/(?:[a-zA-Z0-9_.-]+/)*[a-zA-Z0-9_.-]+\.bib$").unwrap()
    });
    host(url).is_ok() && GITHUB_BIB.is_match(url)
}

fn resolve(host: &str, url: &str, github_fake_ip: bool) -> Result<Ipv4Addr> {
    // An absolute DNS name avoids appending local DNS search suffixes.
    let name = format!("{host}.");
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::Builder::new().spawn(move || {
        let addresses = (name.as_str(), 443).to_socket_addrs();
        let _ = tx.send(addresses);
    })?;
    let mut selected = None;
    for addr in rx
        .recv_timeout(Duration::from_secs(8))
        .context("DNS timed out")??
    {
        if let IpAddr::V4(ip) = addr.ip() {
            ensure!(
                permitted(ip, url, github_fake_ip),
                "refusing a non-public IPv4 destination"
            );
            selected.get_or_insert(ip);
        }
    }
    selected.context("no public IPv4 address for bibliography host")
}

fn response(mut bytes: Vec<u8>, ip: Ipv4Addr) -> Result<Vec<u8>> {
    let footer = format!("\n200 {ip}");
    ensure!(
        bytes.ends_with(footer.as_bytes()),
        "expected HTTP 200 from the approved IP without redirection"
    );
    bytes.truncate(bytes.len() - footer.len());
    ensure!(bytes.len() <= LIMIT, "bibliography too large");
    Ok(bytes)
}

pub(super) fn fetch(url: &str, github_fake_ip: bool) -> Result<Vec<u8>> {
    let host = host(url)?;
    let ip = resolve(host, url, github_fake_ip)?;
    #[cfg(windows)]
    let curl =
        PathBuf::from(std::env::var_os("SystemRoot").context("missing Windows system directory")?)
            .join("System32")
            .join("curl.exe");
    #[cfg(not(windows))]
    let curl = PathBuf::from("/usr/bin/curl");
    ensure!(
        curl.is_absolute() && curl.is_file(),
        "system curl unavailable"
    );
    let mut cmd = Command::new(curl);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW for detached watchers
    }
    for var in [
        "CURL_CA_BUNDLE",
        "SSL_CERT_FILE",
        "SSL_CERT_DIR",
        "SSLKEYLOGFILE",
    ] {
        cmd.env_remove(var);
    }
    // -q must come first. --resolve fixes the checked endpoint without
    // changing the original DNS name used for TLS verification and SNI.
    let mut child = cmd
        .args([
            "-q",
            "--silent",
            "--fail",
            "--globoff",
            "--proto",
            "=https",
            "--ipv4",
            "--noproxy",
            "*",
            "--max-redirs",
            "0",
            "--resolve",
            &format!("{host}:443:{ip}"),
            "--connect-timeout",
            "6",
            "--max-time",
            "25",
            "--max-filesize",
            &LIMIT.to_string(),
            "--write-out",
            r"\n%{http_code} %{remote_ip}",
            "--",
            url,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut bytes = Vec::new();
    let result = child
        .stdout
        .take()
        .context("missing curl pipe")?
        .take((LIMIT + 32) as u64)
        .read_to_end(&mut bytes);
    if result.is_err() || bytes.len() >= LIMIT + 32 {
        let _ = child.kill();
    }
    let status = child.wait()?;
    result?;
    ensure!(
        status.success(),
        "bibliography HTTPS request failed ({status})"
    );
    response(bytes, ip)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fake_ip_requires_explicit_grant_and_immutable_github_bibliography() {
        let commit = "b3769ed0407bb1d91c44ec6fdfb4a7b90067d71b";
        let url = format!(
            "https://raw.githubusercontent.com/zw8388527-ml/QuillTrace/{commit}/examples/journal/refs.bib"
        );
        let fake = Ipv4Addr::new(198, 18, 0, 1);
        assert!(!permitted(fake, &url, false));
        assert!(permitted(fake, &url, true));
        assert!(permitted(Ipv4Addr::new(198, 19, 255, 254), &url, true));
        assert!(!permitted(Ipv4Addr::LOCALHOST, &url, true));
        assert!(!permitted(Ipv4Addr::new(192, 168, 0, 1), &url, true));
        for invalid in [
            url.replace(commit, "main"),
            url.replace(commit, "b3769ed"),
            url.replace("githubusercontent.com", "githubusercontent.com.other.test"),
            url.replace("examples", ".."),
            url.replace(".bib", ".pdf"),
            url.replace(commit, &commit.to_uppercase()),
        ] {
            assert!(!permitted(fake, &invalid, true));
        }
    }

    #[test]
    fn only_public_ipv4_and_matching_direct_responses() {
        for addr in [
            "127.1.2.3",
            "100.115.4.3",
            "0.0.0.0",
            "169.254.169.254",
            "10.0.0.1",
            "172.18.0.6",
            "192.168.12.3",
            "192.0.2.1",
            "198.19.0.5",
            "198.51.100.3",
            "203.0.113.1",
            "224.0.0.3",
            "255.255.255.255",
        ] {
            assert!(!public(addr.parse().unwrap()));
        }
        let ip = Ipv4Addr::new(1, 1, 1, 1);
        assert!(public(ip));
        assert!(response(b"data\n302 1.1.1.1".to_vec(), ip).is_err());
        assert!(response(b"data\n200 1.1.1.2".to_vec(), ip).is_err());
        assert_eq!(
            response(b"data\n200 1.1.1.1".to_vec(), ip).unwrap(),
            b"data"
        );
    }
}
