use super::discovery::DiscoveryOptions;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LaunchRequest {
    pub directory: Option<PathBuf>,
    pub children: bool,
    pub discovery: DiscoveryOptions,
    pub profile: Option<String>,
}
#[derive(Default, Debug)]
pub struct Arguments {
    pub launch: LaunchRequest,
    pub profiles: Option<PathBuf>,
    pub data_dir: Option<PathBuf>,
    pub no_persistence: bool,
    pub private: bool,
}
impl Arguments {
    pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Self> {
        let mut result = Self::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--cmd" => result.launch.profile = Some("CMD".into()),
                "--profile" => {
                    result.launch.profile = Some(args.next().context("--profile needs a name")?)
                }
                "--profiles" => {
                    result.profiles = Some(args.next().context("--profiles needs a path")?.into())
                }
                "--data-dir" => {
                    result.data_dir = Some(args.next().context("--data-dir needs a path")?.into())
                }
                "--directory" | "--open-children" => {
                    ensure!(result.launch.directory.is_none(), "Specify one directory");
                    result.launch.children = arg == "--open-children";
                    result.launch.directory = Some(
                        args.next()
                            .context("Directory argument needs a path")?
                            .into(),
                    );
                }
                "--recursive" => {
                    result.launch.discovery.depth = args
                        .next()
                        .context("--recursive needs a depth")?
                        .parse()
                        .context("Invalid depth")?
                }
                "--exclude" => result.launch.discovery.excluded.extend(
                    args.next()
                        .context("--exclude needs comma-separated names")?
                        .split(',')
                        .filter(|s| !s.trim().is_empty())
                        .map(|s| s.trim().to_owned()),
                ),
                "--no-persistence" => result.no_persistence = true,
                "--private" => {
                    result.private = true;
                    result.no_persistence = true;
                }
                _ => anyhow::bail!("Unknown argument: {arg}"),
            }
        }
        ensure!(
            (1..=32).contains(&result.launch.discovery.depth),
            "Depth must be between 1 and 32"
        );
        ensure!(
            result.launch.children || result.launch.discovery.depth == 1,
            "--recursive requires --open-children"
        );
        Ok(result)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cli_validation_and_quoted_paths() {
        let parse = |a: &[&str]| Arguments::parse(a.iter().map(|s| s.to_string()));
        let a = parse(&[
            "--open-children",
            "C:\\My Projects",
            "--recursive",
            "3",
            "--exclude",
            "cache,tmp",
            "--profile",
            "CMD",
        ])
        .unwrap();
        assert!(a.launch.children);
        assert_eq!(
            a.launch.directory.unwrap(),
            PathBuf::from("C:\\My Projects")
        );
        assert_eq!(a.launch.discovery.depth, 3);
        assert!(a.launch.discovery.excluded.contains(&"cache".into()));
        for args in [
            vec!["--directory"],
            vec!["--recursive", "2"],
            vec!["--open-children", "x", "--recursive", "0"],
            vec!["--bogus"],
        ] {
            assert!(parse(&args).is_err());
        }
        assert!(parse(&["--private"]).unwrap().no_persistence);
    }
}
