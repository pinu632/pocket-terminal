//! Bounded directory discovery. Call from a worker, never the render loop.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct DiscoveryOptions {
    /// One means immediate children; zero and values above 32 are rejected.
    pub depth: usize,
    pub excluded: Vec<String>,
}
impl Default for DiscoveryOptions {
    fn default() -> Self {
        Self {
            depth: 1,
            excluded: [".git", "node_modules", "target", "build", "dist", ".gradle"]
                .map(str::to_owned)
                .to_vec(),
        }
    }
}
#[derive(Clone, Debug)]
pub struct Directory {
    pub path: PathBuf,
    pub name: String,
    pub projects: Vec<String>,
}
#[derive(Clone, Debug, Default)]
pub struct Discovery {
    pub directories: Vec<Directory>,
    pub warnings: Vec<String>,
}
fn hidden(metadata: &std::fs::Metadata, name: &str) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & (0x2 | 0x4 | 0x400) != 0 {
            return true;
        }
    }
    let _ = metadata;
    name.starts_with('.')
}
pub fn project_types(path: &Path) -> Result<Vec<String>> {
    let files: HashSet<_> = std::fs::read_dir(path)?
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| e.file_name().to_string_lossy().to_lowercase())
        .collect();
    let mut types = Vec::new();
    for (file, label) in [
        ("pom.xml", "Java / Maven"),
        ("package.json", "Node.js"),
        ("angular.json", "Angular"),
        ("cargo.toml", "Rust"),
        ("build.gradle", "Gradle / Android"),
        ("build.gradle.kts", "Gradle / Android"),
        ("pubspec.yaml", "Flutter"),
        ("go.mod", "Go"),
        ("pyproject.toml", "Python"),
        ("dockerfile", "Docker"),
        ("compose.yaml", "Docker Compose"),
    ] {
        if files.contains(file) && !types.iter().any(|s| s == label) {
            types.push(label.to_owned());
        }
    }
    if files.contains("pom.xml") {
        use std::io::Read;
        if let Ok(file) = std::fs::File::open(path.join("pom.xml")) {
            let mut content = String::new();
            if file.take(512 * 1024).read_to_string(&mut content).is_ok()
                && content.contains("spring-boot")
            {
                types.push("Spring Boot".into());
            }
        }
    }
    if files
        .iter()
        .any(|f| f.ends_with(".csproj") || f.ends_with(".sln"))
    {
        types.push(".NET".into());
    }
    Ok(types)
}
pub fn discover(
    parent: &Path,
    options: &DiscoveryOptions,
    cancel: &AtomicBool,
) -> Result<Discovery> {
    ensure!(
        (1..=32).contains(&options.depth),
        "Discovery depth must be between 1 and 32"
    );
    let parent = parent.canonicalize().context("Opening parent directory")?;
    ensure!(parent.is_dir(), "Select a directory");
    let excluded: HashSet<_> = options.excluded.iter().map(|s| s.to_lowercase()).collect();
    let mut result = Discovery::default();
    let mut pending = vec![(parent, 1)];
    while let Some((path, depth)) = pending.pop() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let entries = match std::fs::read_dir(&path) {
            Ok(entries) => entries,
            Err(e) => {
                result.warnings.push(format!("{}: {e}", path.display()));
                continue;
            }
        };
        for entry in entries {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let entry = match entry {
                Ok(e) => e,
                Err(e) => {
                    result.warnings.push(e.to_string());
                    continue;
                }
            };
            let name = entry.file_name().to_string_lossy().into_owned();
            if excluded.contains(&name.to_lowercase()) {
                continue;
            }
            let metadata = match entry.metadata() {
                Ok(m) => m,
                Err(e) => {
                    result.warnings.push(e.to_string());
                    continue;
                }
            };
            if !metadata.is_dir()
                || entry.file_type().map_or(true, |t| t.is_symlink())
                || hidden(&metadata, &name)
            {
                continue;
            }
            let path = entry.path();
            let projects = match project_types(&path) {
                Ok(p) => p,
                Err(e) => {
                    result.warnings.push(format!("{}: {e}", path.display()));
                    Vec::new()
                }
            };
            result.directories.push(Directory {
                path: path.clone(),
                name,
                projects,
            });
            ensure!(
                result.directories.len() <= 20_000,
                "More than 20,000 directories; reduce discovery depth"
            );
            if depth < options.depth {
                pending.push((path, depth + 1));
            }
        }
    }
    result
        .directories
        .sort_by_key(|d| d.path.to_string_lossy().to_lowercase());
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn detects_all_supported_project_markers_and_spring_boot() {
        let root = std::env::current_dir()
            .unwrap()
            .join("target")
            .join(format!("project-markers-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        for file in [
            "pom.xml",
            "package.json",
            "angular.json",
            "Cargo.toml",
            "build.gradle",
            "build.gradle.kts",
            "pubspec.yaml",
            "go.mod",
            "pyproject.toml",
            "Dockerfile",
            "compose.yaml",
            "API.csproj",
            "App.sln",
        ] {
            std::fs::write(
                root.join(file),
                if file == "pom.xml" {
                    "spring-boot-starter-parent"
                } else {
                    ""
                },
            )
            .unwrap();
        }
        let types = project_types(&root).unwrap();
        for label in [
            "Java / Maven",
            "Spring Boot",
            "Node.js",
            "Angular",
            "Rust",
            "Gradle / Android",
            "Flutter",
            "Go",
            "Python",
            "Docker",
            "Docker Compose",
            ".NET",
        ] {
            assert!(types.contains(&label.to_owned()), "{label}");
        }
        assert_eq!(
            types
                .iter()
                .filter(|label| label.as_str() == "Gradle / Android")
                .count(),
            1
        );
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn depth_exclusions_projects_and_cancellation() {
        let root = std::env::temp_dir().join(format!("pocket-discovery-{}", uuid::Uuid::new_v4()));
        for path in ["api/nested", "node_modules/pkg", ".hidden", "web", "plain"] {
            std::fs::create_dir_all(root.join(path)).unwrap();
        }
        std::fs::write(root.join("api/Cargo.toml"), "").unwrap();
        std::fs::write(root.join("web/angular.json"), "").unwrap();
        std::fs::write(root.join("web/package.json"), "").unwrap();
        let cancel = AtomicBool::new(false);
        let mut opts = DiscoveryOptions::default();
        let first = discover(&root, &opts, &cancel).unwrap();
        assert_eq!(first.directories.len(), 3);
        assert_eq!(first.directories[0].projects, ["Rust"]);
        assert_eq!(first.directories[2].projects, ["Node.js", "Angular"]);
        opts.depth = 2;
        assert_eq!(
            discover(&root, &opts, &cancel).unwrap().directories.len(),
            4
        );
        opts.excluded.push("api".into());
        assert_eq!(
            discover(&root, &opts, &cancel).unwrap().directories.len(),
            2
        );
        cancel.store(true, Ordering::Relaxed);
        assert!(
            discover(&root, &opts, &cancel)
                .unwrap()
                .directories
                .is_empty()
        );
        opts.depth = 0;
        assert!(discover(&root, &opts, &cancel).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }
}
