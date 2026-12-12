use crate::domain::config::{Config, MihomoChannel};
use crate::infrastructure::download::{retry_strategy, DETAIL_PREFIX, MAX_RETRIES};

use anyhow::{bail, Context, Result};
use colored::Colorize;
use reqwest::{Client, Url};
use serde::Deserialize;
use tokio_retry::Retry;

const RELEASE_API: &str = "https://api.github.com/repos/MetaCubeX/mihomo/releases";
const RELEASE_DOWNLOAD: &str = "https://github.com/MetaCubeX/mihomo/releases/download";
const ALPHA_TAG: &str = "Prerelease-Alpha";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedBinary {
    pub url: String,
    pub version: Option<String>,
    pub sha256: String,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<ReleaseAsset>,
}

#[derive(Deserialize)]
struct ReleaseAsset {
    name: String,
    digest: Option<String>,
}

async fn fetch_release(client: &Client, url: &Url) -> Result<Release> {
    let mut attempt = 0;
    Retry::spawn(retry_strategy(), || {
        if attempt > 0 {
            println!(
                "{} Retrying release lookup (attempt {}/{})...",
                DETAIL_PREFIX.yellow(),
                attempt,
                MAX_RETRIES
            );
        }
        attempt += 1;
        fetch_release_once(client, url)
    })
    .await
}

async fn fetch_release_once(client: &Client, url: &Url) -> Result<Release> {
    // Release metadata goes directly to GitHub even when downloads use a mirror.
    let response = client.get(url.clone()).send().await?.error_for_status()?;
    anyhow::ensure!(
        response.url().origin() == url.origin(),
        "Mihomo release metadata was redirected to another origin"
    );
    response
        .json()
        .await
        .context("invalid Mihomo release metadata")
}

fn validate_sha256(raw: &str) -> Result<String> {
    anyhow::ensure!(
        raw.len() == 64 && raw.bytes().all(|byte| byte.is_ascii_hexdigit()),
        "expected a 64-digit hexadecimal SHA-256 digest"
    );
    Ok(raw.to_ascii_lowercase())
}

fn resolve_release_asset(
    release: &Release,
    arch: &str,
    channel: &MihomoChannel,
) -> Result<ResolvedBinary> {
    let alpha = matches!(channel, MihomoChannel::Alpha);
    let tag = release.tag_name.as_str();
    if alpha {
        anyhow::ensure!(tag == ALPHA_TAG, "unexpected Mihomo alpha release tag");
    } else {
        let version = tag
            .strip_prefix('v')
            .and_then(|value| semver::Version::parse(value).ok())
            .context("invalid stable Mihomo release tag")?;
        anyhow::ensure!(version.pre.is_empty(), "unexpected Mihomo prerelease");
    }

    let stable_name = format!("mihomo-linux-{arch}-{tag}.gz");
    let alpha_prefix = format!("mihomo-linux-{arch}-alpha-");
    let mut candidates = release.assets.iter().filter_map(|asset| {
        if alpha {
            let revision = asset
                .name
                .strip_prefix(&alpha_prefix)?
                .strip_suffix(".gz")?;
            if (7..=40).contains(&revision.len())
                && revision.bytes().all(|byte| byte.is_ascii_hexdigit())
            {
                return Some((asset, format!("alpha-{revision}")));
            }
            None
        } else {
            (asset.name == stable_name).then(|| (asset, tag.to_owned()))
        }
    });
    let (asset, version) = candidates
        .next()
        .with_context(|| format!("Mihomo release {tag} has no gzip asset for {arch}"))?;
    anyhow::ensure!(
        candidates.next().is_none(),
        "Mihomo release {tag} has multiple gzip assets for {arch}"
    );
    let sha256 = asset
        .digest
        .as_deref()
        .and_then(|value| value.strip_prefix("sha256:"))
        .with_context(|| format!("Mihomo release asset {} has no SHA-256 digest", asset.name))?;
    Ok(ResolvedBinary {
        url: format!("{RELEASE_DOWNLOAD}/{tag}/{}", asset.name),
        version: Some(version),
        sha256: validate_sha256(sha256).context("invalid Mihomo release asset digest")?,
    })
}

/// Detects the current system architecture and maps it to Mihomo's asset naming convention.
///
/// Maps Rust's std::env::consts::ARCH to Mihomo's default variant for each architecture.
/// For more specific variants (e.g., amd64-v3, armv5), use the --arch flag or mihomo_arch config.
///
/// Supported Mihomo architectures:
/// - x86: 386, 386-go120, 386-go123, 386-softfloat
/// - x86_64: amd64, amd64-compatible, amd64-v1, amd64-v2, amd64-v3 (with go120/go123 variants)
/// - ARM: arm64, armv5, armv6, armv7
/// - MIPS: mips-hardfloat, mips-softfloat, mips64, mips64le, mipsle-hardfloat, mipsle-softfloat
/// - Others: loong64-abi1, loong64-abi2, ppc64le, riscv64, s390x
pub fn detect_arch() -> Result<String> {
    let arch = std::env::consts::ARCH;
    match arch {
        // x86_64: Default to amd64-compatible for maximum compatibility
        "x86_64" => Ok("amd64-compatible".to_string()),
        // ARM 64-bit
        "aarch64" => Ok("arm64".to_string()),
        // ARM 32-bit: Default to armv7 (most common)
        "arm" => Ok("armv7".to_string()),
        // x86 32-bit
        "x86" => Ok("386".to_string()),
        // MIPS 64-bit little-endian
        "mips64" => Ok("mips64".to_string()),
        // MIPS 64-bit little-endian
        "mips64el" => Ok("mips64le".to_string()),
        // MIPS 32-bit
        "mips" => Ok("mips-softfloat".to_string()),
        // MIPS 32-bit little-endian
        "mipsel" => Ok("mipsle-softfloat".to_string()),
        // PowerPC 64-bit little-endian
        "powerpc64le" | "ppc64le" => Ok("ppc64le".to_string()),
        // RISC-V 64-bit
        "riscv64" => Ok("riscv64".to_string()),
        // s390x (IBM Z)
        "s390x" => Ok("s390x".to_string()),
        // LoongArch 64-bit
        "loongarch64" => Ok("loong64-abi2".to_string()),
        _ => bail!("unsupported architecture: {arch} (use --arch to specify manually)"),
    }
}

/// List of all supported Mihomo architectures.
const SUPPORTED_ARCHS: &[&str] = &[
    "386",
    "386-go120",
    "386-go123",
    "386-softfloat",
    "amd64",
    "amd64-compatible",
    "amd64-v1",
    "amd64-v1-go120",
    "amd64-v1-go123",
    "amd64-v2",
    "amd64-v2-go120",
    "amd64-v2-go123",
    "amd64-v3",
    "amd64-v3-go120",
    "amd64-v3-go123",
    "arm64",
    "armv5",
    "armv6",
    "armv7",
    "loong64-abi1",
    "loong64-abi2",
    "mips-hardfloat",
    "mips-softfloat",
    "mips64",
    "mips64le",
    "mipsle-hardfloat",
    "mipsle-softfloat",
    "ppc64le",
    "riscv64",
    "s390x",
];

/// Validates that the architecture is supported by Mihomo.
///
/// Returns the architecture if valid, or an error with suggestions if invalid.
pub fn validate_arch(arch: &str) -> Result<String> {
    if SUPPORTED_ARCHS.contains(&arch) {
        return Ok(arch.to_string());
    }

    // Find similar architectures for helpful error message
    let suggestions: Vec<&str> = SUPPORTED_ARCHS
        .iter()
        .filter(|a| a.starts_with(&arch[..arch.len().min(3)]))
        .copied()
        .collect();

    if suggestions.is_empty() {
        bail!(
            "unsupported architecture: '{}'\nSupported: {}",
            arch,
            SUPPORTED_ARCHS.join(", ")
        );
    } else {
        bail!(
            "unsupported architecture: '{}'\nDid you mean: {}",
            arch,
            suggestions.join(", ")
        );
    }
}

/// Resolve an archive and the checksum that must be verified before using it.
pub async fn resolve_binary(
    client: &Client,
    config: &Config,
    arch_override: Option<&str>,
    prefix: &str,
) -> Result<ResolvedBinary> {
    if let Some(url) = config
        .remote_mihomo_binary_url
        .as_ref()
        .filter(|url| !url.is_empty())
    {
        let sha256 = config
            .remote_mihomo_binary_sha256
            .as_deref()
            .context("`remote_mihomo_binary_sha256` is required for a custom Mihomo core URL")?;
        println!("{} Using configured Mihomo core URL", prefix.cyan());
        return Ok(ResolvedBinary {
            url: url.clone(),
            version: None,
            sha256: validate_sha256(sha256).context("invalid `remote_mihomo_binary_sha256`")?,
        });
    }

    let arch = arch_override
        .or(config.mihomo_arch.as_deref())
        .map_or_else(detect_arch, validate_arch)?;
    let channel = &config.mihomo_channel;
    let endpoint = match channel {
        MihomoChannel::Stable => "latest",
        MihomoChannel::Alpha => "tags/Prerelease-Alpha",
    };
    let url = Url::parse(&format!("{RELEASE_API}/{endpoint}"))?;

    println!(
        "{} Fetching Mihomo release metadata for linux-{arch}...",
        prefix.cyan()
    );
    let release = fetch_release(client, &url).await?;
    resolve_release_asset(&release, &arch, channel)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::{
        matchers::{header, method, path},
        Mock, MockServer, ResponseTemplate,
    };

    #[test]
    fn test_detect_arch_returns_valid_value() {
        // This test verifies that detect_arch() returns a valid architecture on the current system
        let result = detect_arch();
        assert!(result.is_ok());
        let arch = result.unwrap();
        // Updated to include amd64-compatible as the new default for x86_64
        assert!(SUPPORTED_ARCHS.contains(&arch.as_str()));
    }

    #[test]
    fn test_validate_arch_accepts_valid_archs() {
        assert!(validate_arch("amd64").is_ok());
        assert!(validate_arch("amd64-compatible").is_ok());
        assert!(validate_arch("amd64-v3").is_ok());
        assert!(validate_arch("arm64").is_ok());
        assert!(validate_arch("armv7").is_ok());
        assert!(validate_arch("riscv64").is_ok());
        assert!(validate_arch("loong64-abi2").is_ok());
    }

    #[test]
    fn test_validate_arch_rejects_invalid_archs() {
        assert!(validate_arch("invalid").is_err());
        assert!(validate_arch("x86_64").is_err());
        assert!(validate_arch("aarch64").is_err());
    }

    #[test]
    fn test_validate_arch_provides_suggestions() {
        let result = validate_arch("amd");
        assert!(result.is_err());
        let error = result.unwrap_err().to_string();
        assert!(error.contains("Did you mean"));
        assert!(error.contains("amd64"));
    }

    #[tokio::test]
    async fn release_metadata_selects_the_matching_asset_and_digest() {
        let server = MockServer::start().await;
        let digest = "ab".repeat(32);
        Mock::given(method("GET"))
            .and(path("/release"))
            .and(header("user-agent", "mihomo/v1.2.3"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(
                format!(
                    r#"{{
                "tag_name": "Prerelease-Alpha",
                "assets": [
                    {{"name": "mihomo-linux-amd64-v2-alpha-abcdef0.gz", "digest": null}},
                    {{"name": "mihomo-linux-amd64-alpha-abcdef0.gz", "digest": "sha256:{digest}"}}
                ]
            }}"#
                ),
                "application/json",
            ))
            .expect(1)
            .mount(&server)
            .await;
        let client = Client::builder()
            .user_agent("mihomo/v1.2.3")
            .build()
            .unwrap();
        let release = fetch_release_once(
            &client,
            &Url::parse(&format!("{}/release", server.uri())).unwrap(),
        )
        .await
        .unwrap();
        let resolved = resolve_release_asset(&release, "amd64", &MihomoChannel::Alpha).unwrap();
        assert_eq!(resolved.version.as_deref(), Some("alpha-abcdef0"));
        assert!(resolved
            .url
            .ends_with("/Prerelease-Alpha/mihomo-linux-amd64-alpha-abcdef0.gz"));
        assert_eq!(resolved.sha256, digest);
        assert!(resolve_release_asset(&release, "amd64-v2", &MihomoChannel::Alpha).is_err());
    }

    #[test]
    fn stable_release_asset_requires_one_valid_digest() {
        let mut release = Release {
            tag_name: "v1.19.34".into(),
            assets: vec![ReleaseAsset {
                name: "mihomo-linux-arm64-v1.19.34.gz".into(),
                digest: None,
            }],
        };
        assert!(resolve_release_asset(&release, "arm64", &MihomoChannel::Stable).is_err());
        let digest = format!("sha256:{}", "ab".repeat(32));
        release.assets[0].digest = Some(digest.clone());
        assert!(
            resolve_release_asset(&release, "arm64", &MihomoChannel::Stable)
                .unwrap()
                .url
                .ends_with("/v1.19.34/mihomo-linux-arm64-v1.19.34.gz")
        );
        release.assets.push(ReleaseAsset {
            name: release.assets[0].name.clone(),
            digest: Some(digest),
        });
        assert!(resolve_release_asset(&release, "arm64", &MihomoChannel::Stable).is_err());
    }

    #[tokio::test]
    async fn custom_binary_requires_a_pinned_digest() {
        let mut config = Config {
            remote_mihomo_binary_url: Some("https://example.com/mihomo.gz".to_string()),
            ..Config::default()
        };
        let client = Client::new();
        for digest in [None, Some("invalid".into())] {
            config.remote_mihomo_binary_sha256 = digest;
            assert!(resolve_binary(&client, &config, Some("invalid"), "test")
                .await
                .is_err());
        }
        config.remote_mihomo_binary_sha256 = Some("AB".repeat(32));
        let resolved = resolve_binary(&client, &config, Some("invalid"), "test")
            .await
            .unwrap();
        assert_eq!(resolved.url, "https://example.com/mihomo.gz");
        assert_eq!(resolved.version, None);
        assert_eq!(resolved.sha256, "ab".repeat(32));
    }
}
