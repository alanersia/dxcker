use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    path::{Path, PathBuf},
};
use thiserror::Error;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub log_lines: usize,
    pub log_level: String,
    pub refresh_ms: u64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            log_lines: 10_000,
            log_level: "info".into(),
            refresh_ms: 250,
        }
    }
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("cannot read config {path}: {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("invalid config {path}: {source}")]
    Parse {
        path: PathBuf,
        source: toml::de::Error,
    },
    #[error("log_lines must be greater than zero")]
    InvalidLogLines,
    #[error("refresh_ms must be between 50 and 5000")]
    InvalidRefresh,
}

pub fn default_path() -> Option<PathBuf> {
    env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .map(|root| root.join("dxcker/config.toml"))
}

pub fn load(path: Option<&Path>) -> Result<Config, ConfigError> {
    let explicit = path.is_some();
    let path = path.map(Path::to_path_buf).or_else(default_path);
    let mut config = Config::default();
    if let Some(path) = path {
        match fs::read_to_string(&path) {
            Ok(contents) => {
                config = toml::from_str(&contents).map_err(|source| ConfigError::Parse {
                    path: path.clone(),
                    source,
                })?
            }
            Err(source) if !explicit && source.kind() == std::io::ErrorKind::NotFound => {}
            Err(source) => return Err(ConfigError::Read { path, source }),
        }
    }
    if config.log_lines == 0 {
        return Err(ConfigError::InvalidLogLines);
    }
    if !(50..=5_000).contains(&config.refresh_ms) {
        return Err(ConfigError::InvalidRefresh);
    }
    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_validates() {
        let parsed: Config =
            toml::from_str("log_lines = 42\nlog_level = \"debug\"\nrefresh_ms = 500").unwrap();
        assert_eq!(parsed.log_lines, 42);
        assert_eq!(parsed.refresh_ms, 500);
        assert!(toml::from_str::<Config>("log_lines = 1\nunknown = true").is_err());
    }
}
