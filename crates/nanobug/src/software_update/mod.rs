//! Windows release discovery and verified staging. Never download from a project-supplied URL.
#[cfg(any(test, windows))]
mod portable;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::{ready, report, run_helper};
#[cfg(test)]
mod tests;
#[cfg(all(test, windows, target_arch = "x86_64"))]
pub(crate) use tests::{staged_offer, unpackaged_offer};

use anyhow::{Context, Result, ensure};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    time::Duration,
};

const REPO: &str = "Nanobug-Editor/nanobug-v2";
const MAX_PACKAGE: u64 = 512 * 1024 * 1024;
const PREFIX: &str = ".nanobug-update-";
const HELPER: &str = "nanobug-update-helper.exe";
const EDITOR: &str = "Nanobug.exe";
const RUNTIME: &str = "nanobug-plugin-runtime.exe";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Distribution {
    Portable,
    Installed,
}

impl Distribution {
    fn detect(root: &Path) -> Result<Self> {
        Ok(if root.join("nanobug.installed").try_exists()? {
            Self::Installed
        } else {
            Self::Portable
        })
    }

    fn package(self) -> &'static str {
        match self {
            Self::Portable => "Nanobug-Windows-Preview.zip",
            Self::Installed => "Nanobug-Windows-Setup-x64.exe",
        }
    }

    fn staging_parent(self, root: &Path) -> PathBuf {
        match self {
            Self::Portable => root.to_owned(),
            Self::Installed => std::env::temp_dir(),
        }
    }
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    prerelease: bool,
    draft: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
}

/// New strategies can select a base-specific asset and materialize the same full
/// payload in staging. Only the installer/swap step can change the live tree.
trait PackageStrategy {
    fn asset_name(&self, kind: Distribution, from: &Version) -> String;
    #[cfg(any(test, windows))]
    fn prepare(
        &self,
        kind: Distribution,
        root: &Path,
        package: &mut File,
        stage: &Path,
    ) -> Result<()>;
}

struct FullPackage;
impl PackageStrategy for FullPackage {
    fn asset_name(&self, kind: Distribution, _: &Version) -> String {
        kind.package().into()
    }

    #[cfg(any(test, windows))]
    fn prepare(
        &self,
        kind: Distribution,
        _root: &Path,
        package: &mut File,
        stage: &Path,
    ) -> Result<()> {
        match kind {
            Distribution::Portable => portable::extract(package, stage),
            // The verified download already is the complete Inno installer.
            Distribution::Installed => Ok(()),
        }
    }
}

#[derive(Debug)]
pub(crate) struct Offer {
    pub version: Version,
    kind: Distribution,
    url: String,
    size: u64,
    sha256: String,
}

pub(crate) enum Check {
    NoRelease,
    Current,
    Available(Offer),
}

fn select(
    release: Release,
    kind: Distribution,
    current: &Version,
    strategy: &impl PackageStrategy,
) -> Result<Check> {
    let tag = release.tag_name;
    let version = Version::parse(tag.strip_prefix('v').unwrap_or(&tag))?;
    ensure!(
        !release.draft && !release.prerelease && version.pre.is_empty(),
        "Not a stable release"
    );
    if !version.cmp_precedence(current).is_gt() {
        return Ok(Check::Current);
    }
    let name = strategy.asset_name(kind, current);
    let mut assets = release
        .assets
        .into_iter()
        .filter(|asset| asset.name == name);
    let asset = assets.next().with_context(|| format!("Missing {name}"))?;
    ensure!(
        assets.next().is_none() && (1..=MAX_PACKAGE).contains(&asset.size),
        "Invalid release asset"
    );
    let digest = asset
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .context("Missing GitHub SHA-256")?;
    ensure!(
        digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit()),
        "Invalid SHA-256"
    );
    Ok(Check::Available(Offer {
        version,
        kind,
        size: asset.size,
        sha256: digest.to_ascii_lowercase(),
        url: format!("https://github.com/{REPO}/releases/download/{tag}/{name}"),
    }))
}

fn agent(seconds: u64) -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_global(Some(Duration::from_secs(seconds)))
        .user_agent(concat!("Nanobug/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

pub(crate) fn check() -> Result<Check> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let mut response = match agent(20).get(url.as_str()).call() {
        Err(ureq::Error::StatusCode(404)) => return Ok(Check::NoRelease),
        result => result?,
    };
    let body = response
        .body_mut()
        .with_config()
        .limit(2 * 1024 * 1024)
        .read_to_vec()?;
    let editor = std::env::current_exe()?;
    let kind = Distribution::detect(editor.parent().context("Missing program directory")?)?;
    select(
        serde_json::from_slice(&body)?,
        kind,
        &Version::parse(env!("CARGO_PKG_VERSION"))?,
        &FullPackage,
    )
}

pub(crate) struct Prepared {
    pub version: Version,
    #[cfg(windows)]
    dir: tempfile::TempDir,
    #[cfg(windows)]
    sha256: String,
    // Keep staged files alive until the offer is abandoned, even without a Windows handoff.
    #[cfg(not(windows))]
    _staging: tempfile::TempDir,
}

fn verify(file: &mut File, expected: &str) -> Result<()> {
    let mut hash = Sha256::new();
    io::copy(file, &mut hash)?;
    ensure!(
        format!("{:x}", hash.finalize()) == expected,
        "SHA-256 mismatch"
    );
    Ok(())
}

impl Offer {
    pub(crate) fn download(self) -> Result<Prepared> {
        let editor = std::env::current_exe()?;
        let root = editor.parent().context("Missing program directory")?;
        ensure!(
            editor
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case(EDITOR))
                && root.join(RUNTIME).is_file()
                && self.kind == Distribution::detect(root)?,
            "Not a packaged Nanobug installation"
        );
        let dir = tempfile::Builder::new()
            .prefix(PREFIX)
            .rand_bytes(16)
            .tempdir_in(self.kind.staging_parent(root))?;
        let mut response = agent(600).get(self.url.as_str()).call()?;
        self.stage(&mut response.body_mut().as_reader(), &editor, dir)
    }

    fn stage(
        self,
        reader: &mut impl Read,
        editor: &Path,
        dir: tempfile::TempDir,
    ) -> Result<Prepared> {
        let package = dir.path().join(self.kind.package());
        let mut file = File::create_new(&package)?;
        let count = io::copy(&mut reader.take(self.size + 1), &mut file)?;
        ensure!(count == self.size, "Unexpected download length");
        file.sync_all()?;
        drop(file);
        verify(&mut File::open(&package)?, &self.sha256)?;
        // A private copy runs only after the normal save/quit path approves the restart.
        fs::copy(editor, dir.path().join(HELPER))?;
        Ok(Prepared {
            version: self.version,
            #[cfg(windows)]
            dir,
            #[cfg(windows)]
            sha256: self.sha256,
            #[cfg(not(windows))]
            _staging: dir,
        })
    }
}
