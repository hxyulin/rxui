//! Optional system packaging tools. Only the staged application enters the package.
use super::Failure;
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

pub(super) fn create(
    stage: &Path,
    app: &Path,
    stem: &str,
    package: &Value,
    host: &str,
) -> Result<PathBuf, Failure> {
    let name = package["name"].as_str().ok_or("missing name")?;
    let version = package["version"].as_str().ok_or("missing version")?;
    let settings = &package["metadata"]["rxui"];
    let (mut command, extension) = if cfg!(target_os = "macos") {
        let volume = stage.join("volume");
        fs::create_dir(&volume)?;
        fs::rename(app, volume.join(format!("{name}.app")))?;
        #[cfg(target_os = "macos")]
        std::os::unix::fs::symlink("/Applications", volume.join("Applications"))?;
        let mut tool = Command::new("hdiutil");
        tool.args([
            "create",
            "-quiet",
            "-format",
            "UDZO",
            "-volname",
            name,
            "-srcfolder",
        ])
        .arg(volume);
        (tool, "dmg")
    } else if cfg!(target_os = "linux") {
        let root = stage.join("deb");
        fs::create_dir(&root)?;
        fs::rename(app, root.join("usr"))?;
        let control = root.join("DEBIAN");
        fs::create_dir(&control)?;
        let arch = match host.split('-').next() {
            Some("x86_64") => "amd64",
            Some("aarch64") => "arm64",
            _ => return Err(format!("unsupported Debian target {host}").into()),
        };
        let maintainer = package["authors"][0]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .ok_or("set package.authors to a maintainer name and email for the Debian package")?;
        let description = package["description"].as_str().unwrap_or(name);
        let mut fields = format!(
            "Package: {}\nVersion: {}\nArchitecture: {arch}\nMaintainer: {maintainer}\nDescription: {description}\n",
            name.to_ascii_lowercase().replace('_', "-"),
            version.replacen('-', "~", 1)
        );
        if description.contains(['\n', '\r']) || maintainer.contains(['\n', '\r']) {
            return Err("Debian description and maintainer must each fit on one line".into());
        }
        if let Some(deps) = settings.get("deb_depends") {
            let deps = deps
                .as_str()
                .filter(|s| !s.is_empty() && !s.contains(['\n', '\r']))
                .ok_or("deb_depends must be a single line of Debian dependencies")?;
            fields.push_str(&format!("Depends: {deps}\n"));
        }
        fs::write(control.join("control"), fields)?;
        #[cfg(unix)]
        deb_permissions(&root, &root.join("usr/bin").join(name))?;
        let mut tool = Command::new("dpkg-deb");
        tool.args(["--root-owner-group", "--build"]).arg(root);
        (tool, "deb")
    } else if cfg!(windows) {
        let arch = match host.split('-').next() {
            Some("x86_64") => "x64",
            Some("aarch64") => "arm64",
            _ => return Err(format!("unsupported MSI target {host}").into()),
        };
        let guid = settings["msi_upgrade_code"]
            .as_str()
            .filter(|s| is_guid(s))
            .ok_or(
                "set package.metadata.rxui.msi_upgrade_code to a stable GUID for this application",
            )?;
        let version = version.split('+').next().unwrap_or(version);
        if version.contains('-') {
            return Err("MSI requires a numeric major.minor.patch package version".into());
        }
        let payload = stage.join("payload");
        if app.is_dir() {
            fs::rename(app, &payload)?;
        } else {
            fs::create_dir(&payload)?;
            fs::copy(app, payload.join(format!("{name}.exe")))?;
        }
        let publisher = settings["id"].as_str().ok_or("missing app ID")?;
        // The name and ID have already been validated by the bundler.
        let xml = format!(
            r#"<Wix xmlns="http://wixtoolset.org/schemas/v4/wxs">
  <Package Name="{name}" Manufacturer="{publisher}" Version="{version}" UpgradeCode="{guid}" Scope="perMachine">
    <MajorUpgrade DowngradeErrorMessage="A newer version of {name} is installed." />
    <MediaTemplate EmbedCab="yes" />
    <StandardDirectory Id="ProgramFiles6432Folder">
      <Directory Id="INSTALLFOLDER" Name="{name}" />
    </StandardDirectory>
    <Feature Id="Main">
      <Files Directory="INSTALLFOLDER" Include="payload\**" />
    </Feature>
  </Package>
</Wix>"#
        );
        fs::write(stage.join("app.wxs"), xml)?;
        let mut tool = Command::new("wix");
        tool.current_dir(stage)
            .args(["build", "app.wxs", "-arch", arch, "-o"]);
        (tool, "msi")
    } else {
        return Err("no installer for this system".into());
    };
    let file = stage.join(format!("{stem}.{extension}"));
    let tool = command.get_program().to_string_lossy().into_owned();
    let output = command
        .arg(&file)
        .output()
        .map_err(|e| format!("cannot run {tool}: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "{tool} failed: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    Ok(file)
}

/// dpkg-deb assigns root ownership. Private source modes and a restrictive
/// build umask must not prevent users from opening the installed files.
#[cfg(unix)]
fn deb_permissions(path: &Path, executable: &Path) -> Result<(), Failure> {
    use std::os::unix::fs::PermissionsExt;
    let kind = fs::symlink_metadata(path)?.file_type();
    let mode = if kind.is_dir() {
        for entry in fs::read_dir(path)? {
            deb_permissions(&entry?.path(), executable)?;
        }
        0o755
    } else if !kind.is_file() {
        return Err(format!("unexpected file in Debian package: {}", path.display()).into());
    } else if path == executable {
        0o755
    } else {
        0o644
    };
    fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    Ok(())
}

#[cfg(unix)]
#[test]
fn debian_payload_is_readable_outside_the_build_account() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let share = dir.path().join("share");
    let asset = share.join("file");
    let exe = dir.path().join("app");
    fs::create_dir(&share).unwrap();
    fs::set_permissions(&share, fs::Permissions::from_mode(0o700)).unwrap();
    for file in [&asset, &exe] {
        fs::write(file, "sample").unwrap();
        fs::set_permissions(file, fs::Permissions::from_mode(0o600)).unwrap();
    }
    deb_permissions(dir.path(), &exe).unwrap();
    for (path, mode) in [(share, 0o755), (asset, 0o644), (exe, 0o755)] {
        assert_eq!(
            fs::metadata(path).unwrap().permissions().mode() & 0o7777,
            mode
        );
    }
}

fn is_guid(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}
