//! Opt-in layout persistence. All I/O occurs before or after the window loop.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

use flux_workspace::{Workspace, persist};

pub(crate) const USAGE: &str = "Usage: flux-app-light [--layout PATH] [--config PATH]\n\n--layout PATH   Restore a trusted JSON layout and save on window close.\n--config PATH   Load startup settings from an explicit TOML file.";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Args {
    Run {
        layout: Option<PathBuf>,
        config: Option<PathBuf>,
    },
    Help,
}

pub(crate) fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Args, &'static str> {
    let (mut layout, mut config) = (None, None);
    while let Some(flag) = args.next() {
        let slot = if flag == "--layout" {
            &mut layout
        } else if flag == "--config" {
            &mut config
        } else if flag == "--help" && layout.is_none() && config.is_none() && args.next().is_none()
        {
            return Ok(Args::Help);
        } else {
            return Err(USAGE);
        };
        if slot.is_some() {
            return Err(USAGE);
        }
        let path = args
            .next()
            .filter(|path| !path.is_empty() && !path.as_encoded_bytes().starts_with(b"--"))
            .ok_or(USAGE)?;
        *slot = Some(path.into());
    }
    Ok(Args::Run { layout, config })
}

/// `None` means no existing file. Any invalid layout is an error so the
/// caller can start safely without ever overwriting that file.
pub(crate) fn open(path: &Path) -> Result<Option<Workspace>, String> {
    match path.symlink_metadata() {
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.to_string()),
        Ok(_) => {}
    }
    let ws = persist::load(path).map_err(|err| format!("{err:?}"))?;
    for session in ws.tabs().iter().flat_map(|tab| tab.sessions()) {
        if !valid_cwd(&session.cwd) {
            return Err(format!(
                "session {} has an unavailable cwd",
                session.id.as_u64()
            ));
        }
    }
    Ok(Some(ws))
}

fn valid_cwd(path: &Path) -> bool {
    path.is_absolute()
        && !path.as_os_str().as_encoded_bytes().contains(&0)
        && path.metadata().is_ok_and(|meta| meta.is_dir())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_are_explicit() {
        let parse = |args: &[&str]| super::parse(args.iter().map(OsString::from));
        assert_eq!(
            parse(&[]),
            Ok(Args::Run {
                layout: None,
                config: None
            })
        );
        assert_eq!(parse(&["--help"]), Ok(Args::Help));
        assert_eq!(
            parse(&["--layout", "a b.json"]),
            Ok(Args::Run {
                layout: Some("a b.json".into()),
                config: None
            })
        );
        assert_eq!(
            parse(&["--config", "c.toml"]),
            Ok(Args::Run {
                layout: None,
                config: Some("c.toml".into())
            })
        );
        for args in [
            ["--layout", "a b.json", "--config", "c.toml"],
            ["--config", "c.toml", "--layout", "a b.json"],
        ] {
            assert_eq!(
                parse(&args),
                Ok(Args::Run {
                    layout: Some("a b.json".into()),
                    config: Some("c.toml".into())
                })
            );
        }
        for flag in ["--layout", "--config"] {
            assert!(parse(&[flag]).is_err());
            assert!(parse(&[flag, ""]).is_err());
            assert!(parse(&[flag, "--help"]).is_err());
            assert!(parse(&[flag, "a", flag, "b"]).is_err());
        }
        assert!(parse(&["--layout", "a.json", "b.json"]).is_err());
        assert!(parse(&["--config", "c.toml", "--help"]).is_err());
    }

    #[test]
    fn only_existing_absolute_directories() {
        assert!(valid_cwd(Path::new("/")));
        assert!(!valid_cwd(Path::new(".")));
        assert!(!valid_cwd(Path::new("/inexistent\0")));
        assert!(!valid_cwd(&std::env::current_exe().unwrap()));
    }
}
