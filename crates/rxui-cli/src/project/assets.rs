//! Resources selected explicitly by the application, relative to its manifest.
use super::Failure;
use image::{DynamicImage, ImageFormat};
use serde_json::Value;
use std::{
    fs,
    path::{Component, Path, PathBuf},
    process::Command,
};

pub(super) struct Assets {
    source: Option<PathBuf>,
    icon: Option<DynamicImage>,
}

impl Assets {
    pub fn read(root: &Path, settings: &Value) -> Result<Self, Failure> {
        let path = |key: &str| -> Result<Option<PathBuf>, Failure> {
            let Some(value) = settings.get(key) else {
                return Ok(None);
            };
            let invalid =
                || format!("package.metadata.rxui.{key} must be a path inside the package");
            let mut path = root.to_owned();
            for part in Path::new(value.as_str().ok_or_else(invalid)?).components() {
                match part {
                    Component::Normal(name) => path.push(name),
                    Component::CurDir => continue,
                    _ => return Err(invalid().into()),
                }
                if path.is_symlink() {
                    return Err(format!("cannot bundle symlink {}", path.display()).into());
                }
            }
            if path == root {
                return Err(invalid().into());
            }
            Ok(Some(path))
        };
        let source = path("assets")?;
        if let Some(dir) = &source
            && !dir.is_dir()
        {
            return Err(format!("missing asset directory {}", dir.display()).into());
        }
        let icon = if let Some(file) = path("icon")? {
            if !file.is_file() {
                return Err(format!("missing icon {}", file.display()).into());
            }
            let image = image::load_from_memory_with_format(&fs::read(file)?, ImageFormat::Png)?;
            if image.width() != image.height() {
                return Err("the application icon must be a square PNG".into());
            }
            Some(image)
        } else {
            None
        };
        Ok(Self { source, icon })
    }

    pub fn has_files(&self) -> bool {
        self.source.is_some()
    }

    pub fn install(&self, root: &Path) -> Result<(), Failure> {
        if let Some(source) = &self.source {
            fs::create_dir_all(root)?;
            let destination = root.join("assets");
            if root.canonicalize()?.starts_with(source.canonicalize()?) {
                return Err("asset directory contains the build output".into());
            }
            copy_tree(source, &destination)?;
        }
        Ok(())
    }

    pub fn mac_icon(&self, resources: &Path) -> Result<&'static str, Failure> {
        let Some(icon) = &self.icon else {
            return Ok("");
        };
        fs::create_dir_all(resources)?;
        let temp = tempfile::tempdir()?;
        let dir = temp.path().join("App.iconset");
        fs::create_dir(&dir)?;
        for size in [16, 32, 128, 256, 512] {
            for (scale, suffix) in [(1, ""), (2, "@2x")] {
                let pixels = size * scale;
                icon.thumbnail(pixels, pixels)
                    .save(dir.join(format!("icon_{size}x{size}{suffix}.png")))?;
            }
        }
        let status = Command::new("iconutil")
            .args(["-c", "icns", "-o"])
            .arg(resources.join("App.icns"))
            .arg(dir)
            .status()?;
        if !status.success() {
            return Err("iconutil could not create App.icns".into());
        }
        Ok("<key>CFBundleIconFile</key><string>App.icns</string>")
    }

    pub fn linux_icon(&self, root: &Path, id: &str) -> Result<String, Failure> {
        let Some(icon) = &self.icon else {
            return Ok(String::new());
        };
        let dir = root.join("share/icons/hicolor/256x256/apps");
        fs::create_dir_all(&dir)?;
        icon.thumbnail(256, 256)
            .save(dir.join(format!("{id}.png")))?;
        Ok(format!("Icon={id}\n"))
    }

    // Link the icon into the executable so Explorer and the running window agree.
    pub fn windows_icon(&self) -> Result<Option<tempfile::TempDir>, Failure> {
        let Some(icon) = &self.icon else {
            return Ok(None);
        };
        if !cfg!(windows) {
            return Ok(None);
        }
        if !cfg!(target_env = "msvc") {
            return Err("Windows application icons require an MSVC toolchain".into());
        }
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        icon.thumbnail(256, 256).save(dir.join("app.ico"))?;
        fs::write(dir.join("app.rc"), "1 ICON \"app.ico\"\n")?;
        let mut rc = PathBuf::from("rc.exe");
        if let Some(base) = std::env::var_os("ProgramFiles(x86)") {
            let bin = PathBuf::from(base).join("Windows Kits/10/bin");
            let arch = if cfg!(target_arch = "aarch64") {
                "arm64"
            } else {
                "x64"
            };
            if let Some(tool) = fs::read_dir(bin)
                .into_iter()
                .flatten()
                .flatten()
                .map(|entry| entry.path().join(arch).join("rc.exe"))
                .filter(|path| path.is_file())
                .max()
            {
                rc = tool;
            }
        }
        let output = Command::new(rc)
            .current_dir(dir)
            .args(["/nologo", "app.rc"])
            .output()
            .map_err(|e| {
                format!("the Windows SDK resource compiler rc.exe is required for icons: {e}")
            })?;
        if !output.status.success() {
            return Err(
                format!("rc.exe failed: {}", String::from_utf8_lossy(&output.stdout)).into(),
            );
        }
        Ok(Some(temp))
    }
}

fn copy_tree(source: &Path, destination: &Path) -> Result<(), Failure> {
    if destination.is_symlink() {
        return Err(format!("cannot replace symlink {}", destination.display()).into());
    }
    fs::create_dir_all(destination)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let path = entry.path();
        let to = destination.join(entry.file_name());
        if kind.is_dir() {
            copy_tree(&path, &to)?;
        } else if kind.is_file() && !to.is_symlink() {
            fs::copy(path, to)?;
        } else {
            return Err(format!("cannot bundle symlink or special file {}", path.display()).into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn inputs_stay_inside_the_package() {
        let package = tempfile::tempdir().unwrap();
        let root = package.path();
        for path in ["", ".", "..", "../secret", "missing"] {
            assert!(Assets::read(root, &json!({"assets":path})).is_err());
        }
        let data = root.join("data");
        fs::create_dir(&data).unwrap();
        fs::write(data.join("file"), "text").unwrap();
        assert!(Assets::read(root, &json!({"icon":"data/file"})).is_err());
        let assets = Assets::read(root, &json!({"assets":"./data"})).unwrap();
        assert!(assets.install(&data).is_err());
        let output = root.join("bundle");
        assets.install(&output).unwrap();
        assert_eq!(
            fs::read_to_string(output.join("assets/file")).unwrap(),
            "text"
        );
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root, data.join("loop")).unwrap();
            assert!(assets.install(&output).is_err());
        }
    }
}
