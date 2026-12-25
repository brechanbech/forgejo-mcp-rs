//! The forges file: the named places a server knows about.
//!
//! A **forge** is one named place: a name, a URL, the software it runs and the environment
//! variables that hold its tokens. A server entry sets `FORGE_PLATFORM` and drives every forge
//! of that platform in the file; forges of another platform are still known, as the source of a
//! migration or the target of a push mirror.
//!
//! The file holds no secrets. Each token is named by the environment variable that holds it, so
//! credentials still come only from the environment and the file can live in dotfiles.
//!
//! Without `FORGE_PLATFORM` the server runs as before, from the `FORGEJO_*` variables, as a
//! single unnamed forge; nothing here is read then.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::PathBuf;

use anyhow::Context as _;
use url::Url;

use super::client::Platform;

/// The software a forge runs. Only the first two can be driven; the others are known so that a
/// forge on them can be named as a migration source or a push-mirror target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Software {
    /// Forgejo, Codeberg included.
    Forgejo,
    /// Gitea.
    Gitea,
    /// GitHub.
    Github,
    /// GitLab.
    Gitlab,
}

impl Software {
    /// The platform a server can drive this forge as, if any.
    #[must_use]
    pub fn drivable(self) -> Option<Platform> {
        match self {
            Self::Forgejo => Some(Platform::Forgejo),
            Self::Gitea => Some(Platform::Gitea),
            Self::Github | Self::Gitlab => None,
        }
    }

    /// The lowercase name, as written in the file.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Forgejo => "forgejo",
            Self::Gitea => "gitea",
            Self::Github => "github",
            Self::Gitlab => "gitlab",
        }
    }
}

/// One `[forges.<name>]` table, as written.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RawForge {
    url: String,
    platform: Software,
    #[serde(default)]
    read_token_env: Option<String>,
    #[serde(default)]
    write_token_env: Option<String>,
    #[serde(default)]
    export_token_env: Option<String>,
    #[serde(default)]
    mirror_token_env: Option<String>,
}

/// The whole file, as written.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFile {
    #[serde(default)]
    forges: BTreeMap<String, RawForge>,
}

/// One forge from the file, checked.
#[derive(Debug, Clone)]
pub struct ForgeDecl {
    /// The local, descriptive name. Nothing on the forge itself knows it.
    pub name: String,
    /// The forge's root URL.
    pub url: Url,
    /// The software it runs.
    pub software: Software,
    /// Names the variable holding the read token.
    pub read_token_env: Option<String>,
    /// Names the variable holding the write token.
    pub write_token_env: Option<String>,
    /// Names the variable holding the token another forge reads this one with, to migrate a
    /// repository out of it.
    pub export_token_env: Option<String>,
    /// Names the variable holding the token another forge pushes to this one with, as a
    /// push-mirror target.
    pub mirror_token_env: Option<String>,
}

/// Parses and checks the text of a forges file.
///
/// # Errors
/// Fails on TOML that does not parse, an unknown key or platform, a name with characters other
/// than letters, digits, `-`, `_` and `.`, two names that differ only in case, a URL that is
/// not `http` or `https` with a host, or a token variable named by an empty string.
pub fn parse(text: &str) -> anyhow::Result<Vec<ForgeDecl>> {
    let raw: RawFile = toml::from_str(text).map_err(|e| anyhow::anyhow!("{e}"))?;
    let mut seen: BTreeMap<String, String> = BTreeMap::new();
    let mut forges = Vec::with_capacity(raw.forges.len());
    for (name, forge) in raw.forges {
        if name.is_empty()
            || !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        {
            anyhow::bail!(
                "forge name `{name}` is not usable: use letters, digits, `-`, `_` and `.` only"
            );
        }
        if let Some(other) = seen.insert(name.to_ascii_lowercase(), name.clone()) {
            anyhow::bail!("forges `{other}` and `{name}` differ only in case; rename one");
        }
        let url = Url::parse(&forge.url)
            .with_context(|| format!("forge `{name}`: `{}` is not a valid URL", forge.url))?;
        if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
            anyhow::bail!("forge `{name}`: the url must be http or https with a host");
        }
        let env_name = |key: &str, value: Option<String>| -> anyhow::Result<Option<String>> {
            match value {
                Some(v) if v.trim().is_empty() => {
                    anyhow::bail!("forge `{name}`: {key} is empty; name a variable or drop the key")
                }
                other => Ok(other),
            }
        };
        forges.push(ForgeDecl {
            read_token_env: env_name("read_token_env", forge.read_token_env)?,
            write_token_env: env_name("write_token_env", forge.write_token_env)?,
            export_token_env: env_name("export_token_env", forge.export_token_env)?,
            mirror_token_env: env_name("mirror_token_env", forge.mirror_token_env)?,
            name,
            url,
            software: forge.platform,
        });
    }
    Ok(forges)
}

/// Where the forges file is: `FORGES_FILE` if set, else
/// `$XDG_CONFIG_HOME/forgejo-mcp-rs/forges.toml`, else `$HOME/.config/forgejo-mcp-rs/forges.toml`.
/// `None` when none of the three gives an absolute path.
#[must_use]
pub fn file_path(
    explicit: Option<OsString>,
    xdg_config_home: Option<OsString>,
    home: Option<OsString>,
) -> Option<PathBuf> {
    if let Some(path) = explicit.filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(path));
    }
    // The XDG spec ignores a relative XDG_CONFIG_HOME.
    let base = xdg_config_home
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            home.map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .map(|h| h.join(".config"))
        })?;
    Some(base.join("forgejo-mcp-rs").join("forges.toml"))
}

/// Parses `FORGE_PLATFORM`: the platform whose forges this server entry drives.
///
/// # Errors
/// Returns the offending value if it is neither `forgejo` nor `gitea`.
pub fn parse_platform(raw: &str) -> Result<Platform, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "forgejo" => Ok(Platform::Forgejo),
        "gitea" => Ok(Platform::Gitea),
        other => Err(other.to_owned()),
    }
}

/// Whether two URLs name the same host and port (an omitted port is the scheme's default, so
/// `https://h` and `https://h:443` match, and `http://h` does not). A credential bound to a forge is sent only to an address that
/// passes this against the forge's own URL.
#[must_use]
pub fn same_host(a: &Url, b: &Url) -> bool {
    let host = |u: &Url| u.host_str().map(str::to_ascii_lowercase);
    host(a).is_some()
        && host(a) == host(b)
        && a.port_or_known_default() == b.port_or_known_default()
}

#[cfg(test)]
mod tests {
    use super::{Software, file_path, parse, parse_platform, same_host};
    use crate::forgejo::client::Platform;
    use url::Url;

    const SAMPLE: &str = r#"
[forges.Codeberg]
url = "https://codeberg.org"
platform = "forgejo"
read_token_env = "CODEBERG_READ"
write_token_env = "CODEBERG_WRITE"

[forges.GiteaCom]
url = "https://gitea.com"
platform = "gitea"
read_token_env = "GITEACOM_READ"
export_token_env = "GITEACOM_EXPORT"

[forges.GitHub]
url = "https://github.com"
platform = "github"
mirror_token_env = "GITHUB_MIRROR"
"#;

    #[test]
    fn a_file_lists_its_forges_with_the_variables_that_hold_their_tokens() {
        let forges = parse(SAMPLE).unwrap();
        let names: Vec<_> = forges.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["Codeberg", "GitHub", "GiteaCom"]);
        let codeberg = &forges[0];
        assert_eq!(codeberg.url.as_str(), "https://codeberg.org/");
        assert_eq!(codeberg.software, Software::Forgejo);
        assert_eq!(codeberg.read_token_env.as_deref(), Some("CODEBERG_READ"));
        assert_eq!(codeberg.write_token_env.as_deref(), Some("CODEBERG_WRITE"));
        assert_eq!(codeberg.export_token_env, None);
        assert_eq!(forges[1].mirror_token_env.as_deref(), Some("GITHUB_MIRROR"));
    }

    #[test]
    fn only_forgejo_and_gitea_can_be_driven() {
        assert_eq!(Software::Forgejo.drivable(), Some(Platform::Forgejo));
        assert_eq!(Software::Gitea.drivable(), Some(Platform::Gitea));
        assert_eq!(Software::Github.drivable(), None);
        assert_eq!(Software::Gitlab.drivable(), None);
    }

    #[test]
    fn a_misspelt_key_or_platform_is_refused_rather_than_ignored() {
        let typo =
            "[forges.A]\nurl = \"https://a.example\"\nplatform = \"forgejo\"\nread_token = \"X\"\n";
        assert!(parse(typo).is_err(), "unknown key");
        let platform = "[forges.A]\nurl = \"https://a.example\"\nplatform = \"auto\"\n";
        assert!(parse(platform).is_err(), "there is no auto");
        let missing = "[forges.A]\nurl = \"https://a.example\"\n";
        assert!(parse(missing).is_err(), "platform is required");
    }

    #[test]
    fn names_and_urls_are_checked() {
        let spaced = "[forges.\"Man Cave\"]\nurl = \"https://a.example\"\nplatform = \"forgejo\"\n";
        assert!(parse(spaced).is_err());
        let twins = "[forges.Shed]\nurl = \"https://a.example\"\nplatform = \"gitea\"\n\
                     [forges.shed]\nurl = \"https://b.example\"\nplatform = \"gitea\"\n";
        let err = parse(twins).unwrap_err().to_string();
        assert!(err.contains("differ only in case"), "{err}");
        let ssh = "[forges.A]\nurl = \"ssh://git@a.example\"\nplatform = \"forgejo\"\n";
        assert!(parse(ssh).is_err());
        let empty = "[forges.A]\nurl = \"https://a.example\"\nplatform = \"forgejo\"\nread_token_env = \"\"\n";
        assert!(parse(empty).is_err());
    }

    #[test]
    fn an_empty_file_has_no_forges() {
        assert!(parse("").unwrap().is_empty());
    }

    #[test]
    fn the_file_is_found_by_variable_then_xdg_then_home() {
        let explicit = file_path(
            Some("/etc/forges.toml".into()),
            None,
            Some("/home/u".into()),
        );
        assert_eq!(explicit.unwrap().to_str().unwrap(), "/etc/forges.toml");
        let xdg = file_path(None, Some("/cfg".into()), Some("/home/u".into()));
        assert_eq!(
            xdg.unwrap().to_str().unwrap(),
            "/cfg/forgejo-mcp-rs/forges.toml"
        );
        let home = file_path(None, Some("relative".into()), Some("/home/u".into()));
        assert_eq!(
            home.unwrap().to_str().unwrap(),
            "/home/u/.config/forgejo-mcp-rs/forges.toml"
        );
        assert!(file_path(None, None, None).is_none());
    }

    #[test]
    fn the_platform_variable_takes_the_two_drivable_names() {
        assert_eq!(parse_platform(" Forgejo "), Ok(Platform::Forgejo));
        assert_eq!(parse_platform("gitea"), Ok(Platform::Gitea));
        assert_eq!(parse_platform("github"), Err("github".to_owned()));
        assert_eq!(parse_platform("auto"), Err("auto".to_owned()));
    }

    #[test]
    fn a_host_matches_by_name_and_effective_port() {
        let u = |s: &str| Url::parse(s).unwrap();
        assert!(same_host(
            &u("https://Codeberg.org"),
            &u("https://codeberg.org/o/r.git")
        ));
        assert!(same_host(
            &u("https://codeberg.org:443"),
            &u("https://codeberg.org/x")
        ));
        assert!(!same_host(
            &u("https://codeberg.org"),
            &u("https://codeberg.org.evil.example")
        ));
        assert!(!same_host(
            &u("https://forge.lan:3000"),
            &u("https://forge.lan")
        ));
        assert!(!same_host(&u("https://a.example"), &u("https://b.example")));
    }
}
