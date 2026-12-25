//! Toolsets: the server's tools in named groups, so a client is shown the few it needs rather
//! than all of them.
//!
//! A server starts with its *floor* — `account` and `repositories`, or whatever
//! `FORGEJO_TOOLSETS` names — and a model switches further sets on (or off) as the work calls
//! for them, with `enable_toolset` / `disable_toolset`. The switches are remembered per instance
//! in a small plain-text file under the user's state directory, so the next session starts where
//! this one left off; `reset_toolsets` deletes it.
//!
//! The file records *changes from the floor* (`+issues`, `-repositories`), not the whole set,
//! so changing `FORGEJO_TOOLSETS` later composes with what was saved instead of being masked by
//! it. It holds toolset names and dates, never a credential.
//!
//! Only listing and calling are gated here. A set being on grants nothing: its write tools
//! still need a write token and write mode.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use url::Url;

/// One named group of tools.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Toolset {
    // The token's account, the server and forge versions, organizations, notifications, keys.
    Account,
    // Finding, reading, creating, editing, deleting and migrating repositories.
    Repositories,
    // A repository's tree and files, and single-commit file changes.
    Files,
    // Branches, branch protections, commits and their CI statuses.
    Branches,
    // Issues, comments, attachments, labels and milestones.
    Issues,
    // Pull requests, their files and diffs, reviews, editing and merging.
    PullRequests,
    // Actions (CI): workflow runs, jobs and logs; dispatch, cancel, rerun.
    Actions,
    // Releases and their assets.
    Releases,
    // Push mirrors to other hosts.
    PushMirrors,
}

impl Toolset {
    /// Every toolset, in the order the README presents them.
    pub const ALL: [Self; 9] = [
        Self::Account,
        Self::Repositories,
        Self::Files,
        Self::Branches,
        Self::Issues,
        Self::PullRequests,
        Self::Actions,
        Self::Releases,
        Self::PushMirrors,
    ];

    /// The name a user or model writes, as in `FORGEJO_TOOLSETS` and `enable_toolset`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Account => "account",
            Self::Repositories => "repositories",
            Self::Files => "files",
            Self::Branches => "branches",
            Self::Issues => "issues",
            Self::PullRequests => "pull_requests",
            Self::Actions => "actions",
            Self::Releases => "releases",
            Self::PushMirrors => "push_mirrors",
        }
    }

    /// Parses a toolset name (exact, lower case).
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|set| set.name() == name)
    }

    /// What the set covers, for `list_toolsets`: enough for a model to pick one without
    /// switching it on to look.
    pub fn summary(self) -> &'static str {
        match self {
            Self::Account => {
                "who the token belongs to, server and forge versions, organizations, \
                 notifications, SSH and GPG keys"
            }
            Self::Repositories => {
                "list, search and read repositories; create, edit, delete, and migrate one in \
                 from another instance"
            }
            Self::Files => "browse a repository's tree, read files, commit a single-file change",
            Self::Branches => "branches and their protections, commits and their CI statuses",
            Self::Issues => {
                "issues and their comments, labels and milestones, and attachments \
                 (download_attachment also fetches release assets)"
            }
            Self::PullRequests => {
                "pull requests, their files and diffs, reviews, editing and merging"
            }
            Self::Actions => {
                "Actions (CI): workflow runs, jobs and logs; dispatch, cancel and rerun"
            }
            Self::Releases => {
                "releases and their assets (downloading an asset is download_attachment, in \
                 issues)"
            }
            Self::PushMirrors => "push mirrors to other hosts: list, add, delete, sync",
        }
    }

    /// The tools in the set. Every tool the server registers is in exactly one set or in
    /// [`ALWAYS_LISTED`]; a test in `server` holds the two lists to the router.
    pub fn tools(self) -> &'static [&'static str] {
        match self {
            Self::Account => &[
                "get_current_user",
                "get_version",
                "list_orgs",
                "list_notifications",
                "list_keys",
            ],
            Self::Repositories => &[
                "list_my_repos",
                "search_repos",
                "get_repo",
                "create_repo",
                "edit_repo",
                "delete_repo",
                "migrate_repo",
            ],
            Self::Files => &[
                "get_repo_tree",
                "get_file_contents",
                "create_or_update_file",
                "delete_file",
            ],
            Self::Branches => &[
                "list_branches",
                "list_branch_protections",
                "create_branch",
                "delete_branch",
                "list_commits",
                "get_commit",
                "get_commit_statuses",
                "get_combined_status",
            ],
            Self::Issues => &[
                "list_issues",
                "get_issue",
                "list_issue_comments",
                "create_issue",
                "edit_issue",
                "comment_on_issue",
                "edit_issue_comment",
                "upload_issue_attachment",
                "download_attachment",
                "list_labels",
                "create_label",
                "edit_label",
                "delete_label",
                "list_milestones",
                "create_milestone",
                "edit_milestone",
                "delete_milestone",
            ],
            Self::PullRequests => &[
                "list_pull_requests",
                "get_pull_request",
                "list_pull_request_files",
                "get_pull_request_diff",
                "list_pull_request_reviews",
                "get_pull_request_review",
                "list_pull_request_review_comments",
                "create_pull_request",
                "edit_pull_request",
                "create_pull_request_review",
                "submit_pull_request_review",
                "delete_pull_request_review",
                "dismiss_pull_request_review",
                "request_pull_request_reviewers",
                "merge_pull_request",
            ],
            Self::Actions => &[
                "list_workflow_runs",
                "get_workflow_run",
                "list_workflow_jobs",
                "get_job_log",
                "dispatch_workflow",
                "cancel_workflow_run",
                "rerun_workflow",
            ],
            Self::Releases => &[
                "list_releases",
                "get_release",
                "list_release_assets",
                "create_release",
                "edit_release",
                "upload_release_asset",
                "delete_release_asset",
            ],
            Self::PushMirrors => &[
                "list_push_mirrors",
                "add_push_mirror",
                "delete_push_mirror",
                "sync_push_mirrors",
            ],
        }
    }

    /// The set a tool belongs to, or `None` for an always-listed tool (or an unknown name).
    pub fn of(tool: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|set| set.tools().contains(&tool))
    }
}

/// Parameters for `enable_toolset` and `disable_toolset`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct ToolsetParams {
    /// The toolset to switch, by name (see `list_toolsets`).
    pub toolset: Toolset,
}

/// Tools listed whatever the sets: the write-mode switches and the toolset switches themselves,
/// so a model can always see where it stands and widen the list.
pub const ALWAYS_LISTED: [&str; 8] = [
    "list_forges",
    "get_write_status",
    "enable_write_mode",
    "disable_write_mode",
    "list_toolsets",
    "enable_toolset",
    "disable_toolset",
    "reset_toolsets",
];

/// The floor when `FORGEJO_TOOLSETS` is unset: enough to orient (whose token, which forge,
/// which repositories) and nothing that a task has not asked for yet.
pub const BARE_DEFAULT: [Toolset; 2] = [Toolset::Account, Toolset::Repositories];

/// Parses `FORGEJO_TOOLSETS`: comma-separated names, or `all`.
///
/// # Errors
/// An unknown name, or a value naming no set, with the valid names — a typo here should stop
/// the server at startup rather than quietly list fewer tools than intended.
pub fn parse_floor(raw: &str) -> Result<BTreeSet<Toolset>, String> {
    let valid = || {
        Toolset::ALL
            .iter()
            .map(|set| set.name())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut floor = BTreeSet::new();
    for item in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        if item == "all" {
            floor.extend(Toolset::ALL);
        } else {
            let set = Toolset::parse(item).ok_or_else(|| {
                format!(
                    "FORGEJO_TOOLSETS names an unknown toolset `{item}`; the toolsets are {}, \
                     or `all`",
                    valid()
                )
            })?;
            floor.insert(set);
        }
    }
    if floor.is_empty() {
        return Err(format!(
            "FORGEJO_TOOLSETS is set but names no toolset; give some of {}, or `all`, or unset \
             it for the default (account, repositories)",
            valid()
        ));
    }
    Ok(floor)
}

/// Where an instance's saved toolsets live: `$XDG_STATE_HOME/forgejo-mcp-rs/toolsets-<host>`,
/// else `$HOME/.local/state/forgejo-mcp-rs/toolsets-<host>`; `None` when neither is set, and
/// then switches last only for the session.
///
/// Keyed by instance (host, port and path), because that is what one server entry drives: the
/// Codeberg and gitea.com servers keep separate sets. Two entries for the same instance share
/// one.
pub fn state_path(
    instance: &Url,
    xdg_state_home: Option<OsString>,
    home: Option<OsString>,
) -> Option<PathBuf> {
    state_path_for(&instance_key(instance), xdg_state_home, home)
}

/// As [`state_path`], for a server that drives a platform's forges from the forges file:
/// `toolsets-forgejo` or `toolsets-gitea`. Keyed by platform because the listing is per server,
/// and one server drives all of its platform's forges through the same tools.
pub fn state_path_for(
    key: &str,
    xdg_state_home: Option<OsString>,
    home: Option<OsString>,
) -> Option<PathBuf> {
    // The XDG spec ignores a relative XDG_STATE_HOME.
    let base = xdg_state_home
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            home.map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .map(|h| h.join(".local").join("state"))
        })?;
    Some(base.join("forgejo-mcp-rs").join(format!("toolsets-{key}")))
}

/// A file-name-safe key for an instance: `codeberg.org`, `forge.lan_3000`, `example.com_git`.
fn instance_key(instance: &Url) -> String {
    let mut key = instance.host_str().unwrap_or("instance").to_owned();
    if let Some(port) = instance.port() {
        key.push('_');
        key.push_str(&port.to_string());
    }
    let path = instance.path().trim_matches('/');
    if !path.is_empty() {
        key.push('_');
        key.push_str(path);
    }
    key.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Today's UTC date, `YYYY-MM-DD`, for recording when a set was switched.
pub fn today() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    date_from_unix_days(secs / 86_400)
}

/// The civil date `days` after 1970-01-01 (Howard Hinnant's `civil_from_days`, unsigned since
/// no date here precedes the epoch).
fn date_from_unix_days(days: u64) -> String {
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// A saved departure from the floor, with the date it was made.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Change {
    On(String),
    Off(String),
}

/// The toolsets a server lists: its floor, the changes made since, and where they are saved.
///
/// Shared behind an `Arc` by every clone of the server, so a switch made through one is seen by
/// all.
#[derive(Debug)]
pub struct ToolsetState {
    floor: BTreeSet<Toolset>,
    path: Option<PathBuf>,
    changes: Mutex<BTreeMap<Toolset, Change>>,
}

/// What a switch did, as `enable_toolset` / `disable_toolset` report it.
#[derive(Debug, Serialize)]
pub struct Switched {
    pub toolset: &'static str,
    pub on: bool,
    /// False when the set was already in the state asked for.
    pub changed: bool,
    pub tools: &'static [&'static str],
    /// The file the new state was saved to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saved_to: Option<String>,
    /// Why it could not be saved, so it holds for this session only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub not_saved: Option<String>,
}

/// What `reset_toolsets` did.
#[derive(Debug, Serialize)]
pub struct Reset {
    pub on: Vec<&'static str>,
    /// Sets the reset switched off or on again.
    pub switched_off: Vec<&'static str>,
    pub switched_on: Vec<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub not_saved: Option<String>,
}

/// One set as `list_toolsets` shows it.
#[derive(Debug, Serialize)]
pub struct SetView {
    pub name: &'static str,
    pub on: bool,
    /// `default` (on as part of the floor), `enabled` / `disabled` (switched since, on
    /// `changed_on`), or `available` (off, as by default).
    pub status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changed_on: Option<String>,
    pub covers: &'static str,
    pub tools: &'static [&'static str],
}

impl ToolsetState {
    /// The floor plus whatever is saved at `path`. A missing file is the floor alone; an
    /// unreadable file or a line naming no toolset is logged and skipped, never fatal: the file
    /// is meant to be editable by hand, and a server that will not start over it helps no one.
    pub fn load(floor: BTreeSet<Toolset>, path: Option<PathBuf>) -> Self {
        let changes = path.as_deref().map(read_changes).unwrap_or_default();
        Self {
            floor,
            path,
            changes: Mutex::new(changes),
        }
    }

    fn changes(&self) -> std::sync::MutexGuard<'_, BTreeMap<Toolset, Change>> {
        self.changes.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The sets on now.
    pub fn live(&self) -> BTreeSet<Toolset> {
        live_from(&self.floor, &self.changes())
    }

    /// Whether `tool` is listed and callable now. A name in no set is let through, so the
    /// router answers it as it would any unknown tool.
    pub fn is_listed(&self, tool: &str) -> bool {
        match Toolset::of(tool) {
            Some(set) => self.live().contains(&set),
            None => true,
        }
    }

    /// The floor's names, `account and repositories`, for the notes.
    pub fn floor_phrase(&self) -> String {
        let names: Vec<&str> = self.floor.iter().map(|set| set.name()).collect();
        match names.as_slice() {
            [] => "none".to_owned(),
            [one] => (*one).to_owned(),
            [init @ .., last] => format!("{} and {last}", init.join(", ")),
        }
    }

    /// The file the switches are saved in, if there is anywhere to save them.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Switches `set` on or off and saves the result.
    pub fn switch(&self, set: Toolset, on: bool, today: &str) -> Switched {
        let mut changes = self.changes();
        let was_on = live_from(&self.floor, &changes).contains(&set);
        let mut switched = Switched {
            toolset: set.name(),
            on,
            changed: was_on != on,
            tools: set.tools(),
            saved_to: None,
            not_saved: None,
        };
        if !switched.changed {
            return switched;
        }
        // Record only a departure from the floor: switching a floor set back on, or a set
        // outside it back off, removes the line instead of adding its opposite.
        if self.floor.contains(&set) == on {
            changes.remove(&set);
        } else if on {
            changes.insert(set, Change::On(today.to_owned()));
        } else {
            changes.insert(set, Change::Off(today.to_owned()));
        }
        match self.save(&changes) {
            Ok(path) => switched.saved_to = path.map(|p| p.display().to_string()),
            Err(why) => switched.not_saved = Some(why),
        }
        switched
    }

    /// Drops every change and deletes the saved file.
    pub fn reset(&self) -> Reset {
        let mut changes = self.changes();
        let before = live_from(&self.floor, &changes);
        changes.clear();
        let not_saved = self.save(&changes).err();
        Reset {
            on: self.floor.iter().map(|set| set.name()).collect(),
            switched_off: before.difference(&self.floor).map(|s| s.name()).collect(),
            switched_on: self.floor.difference(&before).map(|s| s.name()).collect(),
            not_saved,
        }
    }

    /// Every set, for `list_toolsets`.
    pub fn overview(&self) -> Vec<SetView> {
        let changes = self.changes();
        Toolset::ALL
            .into_iter()
            .map(|set| {
                let (on, status, changed_on) = match changes.get(&set) {
                    Some(Change::On(date)) => (true, "enabled", Some(date.clone())),
                    Some(Change::Off(date)) => (false, "disabled", Some(date.clone())),
                    None if self.floor.contains(&set) => (true, "default", None),
                    None => (false, "available", None),
                };
                SetView {
                    name: set.name(),
                    on,
                    status,
                    changed_on,
                    covers: set.summary(),
                    tools: set.tools(),
                }
            })
            .collect()
    }

    /// Writes `changes` to the file, or deletes it when there are none. Atomic: a temporary file
    /// beside it is renamed over it. Returns the file written, `None` when it was deleted.
    fn save(&self, changes: &BTreeMap<Toolset, Change>) -> Result<Option<PathBuf>, String> {
        let Some(path) = &self.path else {
            return Err(
                "there is nowhere to save it: neither XDG_STATE_HOME nor HOME is set".to_owned(),
            );
        };
        if changes.is_empty() {
            return match std::fs::remove_file(path) {
                Ok(()) => Ok(None),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(format!("deleting {}: {e}", path.display())),
            };
        }
        let mut text = String::from(
            "# forgejo-mcp-rs toolsets: changes from the default, one per line.\n\
             # +name switches a toolset on, -name switches it off; the date is when.\n\
             # Delete this file, or call reset_toolsets, to go back to the default.\n",
        );
        for (set, change) in changes {
            let (sign, date) = match change {
                Change::On(date) => ('+', date),
                Change::Off(date) => ('-', date),
            };
            // Writing to a String cannot fail.
            let _ = writeln!(text, "{sign}{} {date}", set.name());
        }
        let write = || -> std::io::Result<()> {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let tmp = path.with_extension("tmp");
            std::fs::write(&tmp, &text)?;
            std::fs::rename(&tmp, path)
        };
        write().map_err(|e| format!("writing {}: {e}", path.display()))?;
        Ok(Some(path.clone()))
    }
}

fn live_from(floor: &BTreeSet<Toolset>, changes: &BTreeMap<Toolset, Change>) -> BTreeSet<Toolset> {
    let mut live = floor.clone();
    for (set, change) in changes {
        match change {
            Change::On(_) => live.insert(*set),
            Change::Off(_) => live.remove(set),
        };
    }
    live
}

/// Reads a saved file. Unknown lines are skipped with a warning.
fn read_changes(path: &Path) -> BTreeMap<Toolset, Change> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return BTreeMap::new(),
        Err(e) => {
            tracing::warn!(target: "forgejo_mcp.toolsets", path = %path.display(), error = %e, "saved toolsets unreadable; using the default");
            return BTreeMap::new();
        }
    };
    parse_changes(&text, |line| {
        tracing::warn!(target: "forgejo_mcp.toolsets", path = %path.display(), line, "skipping a line that names no toolset");
    })
}

fn parse_changes(text: &str, mut skipped: impl FnMut(&str)) -> BTreeMap<Toolset, Change> {
    let mut changes = BTreeMap::new();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut words = line.split_whitespace();
        let first = words.next().unwrap_or_default();
        let date = words.next().unwrap_or("").to_owned();
        let parsed = match first.split_at_checked(1) {
            Some(("+", name)) => Toolset::parse(name).map(|set| (set, Change::On(date))),
            Some(("-", name)) => Toolset::parse(name).map(|set| (set, Change::Off(date))),
            _ => None,
        };
        match parsed {
            Some((set, change)) => {
                changes.insert(set, change);
            }
            None => skipped(line),
        }
    }
    changes
}

#[cfg(test)]
mod tests {
    use super::{
        BARE_DEFAULT, Change, Toolset, ToolsetState, date_from_unix_days, instance_key,
        parse_changes, parse_floor, state_path,
    };
    use std::collections::BTreeSet;
    use std::path::PathBuf;
    use url::Url;

    fn bare() -> BTreeSet<Toolset> {
        BARE_DEFAULT.into_iter().collect()
    }

    /// A fresh state file path under the system temp dir, removed when dropped.
    struct TempFile(PathBuf);

    impl TempFile {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "forgejo-mcp-toolsets-{tag}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            Self(dir.join("toolsets-codeberg.org"))
        }
    }

    impl Drop for TempFile {
        fn drop(&mut self) {
            if let Some(dir) = self.0.parent() {
                let _ = std::fs::remove_dir_all(dir);
            }
        }
    }

    #[test]
    fn names_round_trip_and_tools_are_in_one_set_each() {
        let mut seen = BTreeSet::new();
        for set in Toolset::ALL {
            assert_eq!(Toolset::parse(set.name()), Some(set));
            for tool in set.tools() {
                assert!(seen.insert(*tool), "{tool} is in two sets");
                assert_eq!(Toolset::of(tool), Some(set));
            }
        }
        assert_eq!(Toolset::parse("Issues"), None, "names are exact");
    }

    #[test]
    fn the_floor_parses_names_and_all() {
        assert_eq!(
            parse_floor(" issues, pull_requests ,").unwrap(),
            [Toolset::Issues, Toolset::PullRequests]
                .into_iter()
                .collect()
        );
        assert_eq!(parse_floor("all").unwrap().len(), 9);
        let err = parse_floor("issues,prs").unwrap_err();
        assert!(
            err.contains("`prs`") && err.contains("pull_requests"),
            "{err}"
        );
        assert!(parse_floor(" , ").unwrap_err().contains("names no toolset"));
    }

    #[test]
    fn dates_are_civil_utc() {
        assert_eq!(date_from_unix_days(0), "1970-01-01");
        assert_eq!(date_from_unix_days(11_016), "2000-02-29");
        assert_eq!(date_from_unix_days(19_723), "2024-01-01");
        assert_eq!(date_from_unix_days(20_793), "2026-12-06");
    }

    #[test]
    fn the_state_file_is_keyed_by_instance_under_the_state_dir() {
        let codeberg = Url::parse("https://codeberg.org").unwrap();
        let base = std::env::current_dir().unwrap();
        let state = base.join("state");
        let home = base.join("home");
        let suffix = PathBuf::from("forgejo-mcp-rs").join("toolsets-codeberg.org");
        assert_eq!(instance_key(&codeberg), "codeberg.org");
        assert_eq!(
            instance_key(&Url::parse("http://forge.lan:3000/git/").unwrap()),
            "forge.lan_3000_git"
        );
        assert_eq!(
            state_path(
                &codeberg,
                Some(state.clone().into_os_string()),
                Some(home.clone().into_os_string()),
            ),
            Some(state.join(&suffix))
        );
        // A relative XDG_STATE_HOME is ignored, as the XDG spec says.
        assert_eq!(
            state_path(
                &codeberg,
                Some("rel".into()),
                Some(home.clone().into_os_string())
            ),
            Some(home.join(".local").join("state").join(suffix))
        );
        assert_eq!(state_path(&codeberg, None, None), None);
    }

    #[test]
    fn the_saved_file_tolerates_comments_and_junk() {
        let mut skipped = Vec::new();
        let changes = parse_changes(
            "# header\n\n+issues 2026-12-06\n-repositories 2026-12-05\n+nonsense\nissues\n",
            |line| skipped.push(line.to_owned()),
        );
        assert_eq!(changes.len(), 2);
        assert_eq!(
            changes.get(&Toolset::Issues),
            Some(&Change::On("2026-12-06".into()))
        );
        assert_eq!(
            changes.get(&Toolset::Repositories),
            Some(&Change::Off("2026-12-05".into()))
        );
        assert_eq!(skipped, ["+nonsense", "issues"]);
    }

    #[test]
    fn switches_are_saved_as_changes_from_the_floor_and_reload() {
        let file = TempFile::new("switch");
        let state = ToolsetState::load(bare(), Some(file.0.clone()));
        assert_eq!(state.live(), bare());
        assert!(state.is_listed("get_current_user") && state.is_listed("enable_toolset"));
        assert!(!state.is_listed("get_issue"));

        let on = state.switch(Toolset::Issues, true, "2026-12-06");
        assert!(on.changed && on.not_saved.is_none());
        assert!(state.is_listed("get_issue"));
        let off = state.switch(Toolset::Repositories, false, "2026-12-06");
        assert!(off.changed);
        assert!(!state.is_listed("get_repo"));
        assert_eq!(
            std::fs::read_to_string(&file.0)
                .unwrap()
                .lines()
                .filter(|l| !l.starts_with('#'))
                .collect::<Vec<_>>(),
            ["-repositories 2026-12-06", "+issues 2026-12-06"]
        );

        // A new process picks the saved set up.
        let again = ToolsetState::load(bare(), Some(file.0.clone()));
        assert_eq!(
            again.live(),
            [Toolset::Account, Toolset::Issues].into_iter().collect()
        );
        // And applies it to a different floor, rather than being masked by it.
        let all = ToolsetState::load(Toolset::ALL.into_iter().collect(), Some(file.0.clone()));
        assert_eq!(all.live().len(), 8);
        assert!(!all.live().contains(&Toolset::Repositories));
    }

    #[test]
    fn switching_back_removes_the_line_and_repeats_change_nothing() {
        let file = TempFile::new("back");
        let state = ToolsetState::load(bare(), Some(file.0.clone()));
        assert!(!state.switch(Toolset::Account, true, "d").changed);
        state.switch(Toolset::Actions, true, "d");
        assert!(!state.switch(Toolset::Actions, true, "d").changed);
        let off = state.switch(Toolset::Actions, false, "d");
        assert!(off.changed && off.saved_to.is_none() && off.not_saved.is_none());
        assert!(!file.0.exists(), "no changes left, so no file");
    }

    #[test]
    fn reset_deletes_the_file_and_reports_what_moved() {
        let file = TempFile::new("reset");
        let state = ToolsetState::load(bare(), Some(file.0.clone()));
        state.switch(Toolset::Releases, true, "d");
        state.switch(Toolset::Account, false, "d");
        let reset = state.reset();
        assert_eq!(reset.switched_off, ["releases"]);
        assert_eq!(reset.switched_on, ["account"]);
        assert_eq!(state.live(), bare());
        assert!(!file.0.exists());
        assert!(reset.not_saved.is_none());
    }

    #[test]
    fn without_a_state_dir_switches_hold_for_the_session() {
        let state = ToolsetState::load(bare(), None);
        let on = state.switch(Toolset::Files, true, "d");
        assert!(on.changed && on.saved_to.is_none());
        assert!(on.not_saved.unwrap().contains("nowhere to save"));
        assert!(state.is_listed("get_file_contents"));
    }

    #[test]
    fn the_overview_says_where_each_set_stands() {
        let state = ToolsetState::load(bare(), None);
        state.switch(Toolset::Issues, true, "2026-12-06");
        state.switch(Toolset::Account, false, "2026-12-06");
        let view = state.overview();
        let status = |name: &str| {
            let v = view.iter().find(|v| v.name == name).unwrap();
            (v.on, v.status, v.changed_on.clone())
        };
        assert_eq!(status("repositories"), (true, "default", None));
        assert_eq!(
            status("issues"),
            (true, "enabled", Some("2026-12-06".into()))
        );
        assert_eq!(
            status("account"),
            (false, "disabled", Some("2026-12-06".into()))
        );
        assert_eq!(status("actions"), (false, "available", None));
        assert_eq!(state.floor_phrase(), "account and repositories");
    }
}
