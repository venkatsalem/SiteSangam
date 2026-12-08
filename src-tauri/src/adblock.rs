//! Ad and tracker blocking using the EasyList and EasyPrivacy filter lists.
//!
//! The lists are downloaded on first run, cached in the app data directory and refreshed when
//! they are a few days old. Windows checks each request against the engine here; macOS turns the
//! same lists into WebKit content rules (see `adblock_macos`).

#![cfg_attr(target_os = "macos", allow(dead_code))]

use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use adblock::lists::{FilterSet, ParseOptions};
use adblock::request::Request;
use adblock::Engine;
use url::Url;

use crate::state::write_file_atomic;

const LISTS: [(&str, &str); 2] = [
    ("easylist.txt", "https://easylist.to/easylist/easylist.txt"),
    ("easyprivacy.txt", "https://easylist.to/easylist/easyprivacy.txt"),
];
const MAX_LIST_AGE: Duration = Duration::from_secs(4 * 24 * 60 * 60);
const CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
const MAX_LIST_BYTES: u64 = 20 * 1024 * 1024;
#[cfg(any(target_os = "macos", test))]
const WEBKIT_RULE_LIMIT: usize = 150_000;

#[derive(Default, PartialEq)]
struct Config {
    enabled: bool,
    allowed_sites: Vec<String>,
}

#[derive(Default)]
pub struct AdBlocker {
    engine: RwLock<Option<Engine>>,
    config: RwLock<Config>,
}

impl AdBlocker {
    /// Applies the user's settings. Returns whether anything changed.
    pub fn configure(&self, enabled: bool, allowed_sites: &[String]) -> bool {
        let next = Config {
            enabled,
            allowed_sites: allowed_sites.to_vec(),
        };
        let mut config = self.config.write().unwrap_or_else(|e| e.into_inner());
        let changed = *config != next;
        *config = next;
        changed
    }

    /// Loads the cached lists and keeps them fresh on a background thread.
    /// `on_update` runs each time a new set of lists is in effect.
    pub fn start(self: &Arc<Self>, dir: PathBuf, on_update: impl Fn() + Send + 'static) {
        let blocker = Arc::clone(self);
        std::thread::spawn(move || {
            if blocker.load(&dir) {
                on_update();
            }
            loop {
                if download_stale_lists(&dir) && blocker.load(&dir) {
                    on_update();
                }
                std::thread::sleep(CHECK_INTERVAL);
            }
        });
    }

    fn load(&self, dir: &Path) -> bool {
        let lists = read_lists(dir);
        if lists.is_empty() {
            return false;
        }
        // macOS hands the lists to WebKit, so it needs no engine of its own.
        if cfg!(not(target_os = "macos")) {
            self.set_lists(lists);
        }
        true
    }

    fn set_lists(&self, lists: Vec<String>) {
        let mut filters = FilterSet::new(false);
        for list in lists {
            filters.add_filter_list(list, ParseOptions::default());
        }
        let engine = Engine::new_with_filter_set(filters);
        *self.engine.write().unwrap_or_else(|e| e.into_inner()) = Some(engine);
    }

    /// Whether a request made by the page at `page_url` should be blocked.
    /// `kind` is a filter-list resource type such as `script` or `image`.
    pub fn should_block(&self, url: &str, page_url: &str, kind: &str, method: &str) -> bool {
        {
            let config = self.config.read().unwrap_or_else(|e| e.into_inner());
            if !config.enabled || is_allowed(page_url, &config.allowed_sites) {
                return false;
            }
        }
        let engine = self.engine.read().unwrap_or_else(|e| e.into_inner());
        let Some(engine) = engine.as_ref() else {
            return false;
        };
        Request::new(url, page_url, kind, method)
            .map(|request| engine.check_network_request(&request).should_block())
            .unwrap_or(false)
    }

    /// The lists as WebKit content-blocker JSON, or `None` when blocking is off or not ready.
    #[cfg(target_os = "macos")]
    pub fn content_rules(&self, dir: &Path) -> Option<String> {
        let config = self.config.read().unwrap_or_else(|e| e.into_inner());
        if !config.enabled {
            return None;
        }
        content_rules_json(read_lists(dir), &config.allowed_sites)
    }
}

fn is_allowed(page_url: &str, allowed_sites: &[String]) -> bool {
    let Some(host) = Url::parse(page_url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
    else {
        return false;
    };
    allowed_sites.iter().any(|site| {
        host == *site
            || host
                .strip_suffix(site.as_str())
                .is_some_and(|rest| rest.ends_with('.'))
    })
}

fn read_lists(dir: &Path) -> Vec<String> {
    LISTS
        .iter()
        .filter_map(|(name, _)| std::fs::read_to_string(dir.join(name)).ok())
        .collect()
}

/// Downloads any list that is missing or old. Returns whether something new was saved.
fn download_stale_lists(dir: &Path) -> bool {
    let mut updated = false;
    for (name, url) in LISTS {
        let path = dir.join(name);
        let fresh = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age < MAX_LIST_AGE);
        if fresh {
            continue;
        }
        match download(url).and_then(|text| write_file_atomic(&path, text.as_bytes())) {
            Ok(()) => updated = true,
            Err(err) => eprintln!("Warning: could not update filter list {}: {}", name, err),
        }
    }
    updated
}

fn download(url: &str) -> Result<String, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(60)))
        .build()
        .into();
    let text = agent
        .get(url)
        .call()
        .map_err(|e| e.to_string())?
        .into_body()
        .into_with_config()
        .limit(MAX_LIST_BYTES)
        .read_to_string()
        .map_err(|e| e.to_string())?;
    // A captive portal or error page must not replace a good list.
    if !text.starts_with("[Adblock") {
        return Err("the response is not a filter list".to_owned());
    }
    Ok(text)
}

#[cfg(any(target_os = "macos", test))]
fn content_rules_json(lists: Vec<String>, allowed_sites: &[String]) -> Option<String> {
    // The conversion requires a filter set in debug mode.
    let mut filters = FilterSet::new(true);
    for list in lists {
        filters.add_filter_list(list, ParseOptions::default());
    }
    let (rules, _) = filters.into_content_blocking().ok()?;
    if rules.is_empty() {
        return None;
    }
    let mut rules = serde_json::to_value(rules).ok()?;
    let rules_array = rules.as_array_mut()?;
    // WebKit rejects the whole list past its limit. Element hiding is the part we can lose.
    if rules_array.len() + allowed_sites.len() > WEBKIT_RULE_LIMIT {
        rules_array.retain(|rule| rule["action"]["type"] != "css-display-none");
    }
    for site in allowed_sites {
        let host = site.replace('.', "\\.");
        // Must come last: it cancels every rule above it for pages on this site.
        rules_array.push(serde_json::json!({
            "trigger": {
                "url-filter": ".*",
                "if-top-url": [format!("^https?://([^/]*\\.)?{}[:/]", host)],
            },
            "action": { "type": "ignore-previous-rules" },
        }));
    }
    serde_json::to_string(&rules).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blocker(allowed_sites: &[&str]) -> AdBlocker {
        let blocker = AdBlocker::default();
        let allowed: Vec<String> = allowed_sites.iter().map(|s| s.to_string()).collect();
        blocker.configure(true, &allowed);
        blocker.set_lists(vec!["||ads.example.net^$third-party\n".to_owned()]);
        blocker
    }

    #[test]
    fn blocks_listed_requests_unless_the_site_is_allowed() {
        let ad = "https://ads.example.net/banner.js";
        let page = "https://www.news.example/story";

        assert!(blocker(&[]).should_block(ad, page, "script", "get"));
        assert!(!blocker(&[]).should_block("https://cdn.example.org/app.js", page, "script", "get"));
        assert!(!blocker(&["news.example"]).should_block(ad, page, "script", "get"));
        assert!(blocker(&["other.example"]).should_block(ad, page, "script", "get"));

        let off = blocker(&[]);
        off.configure(false, &[]);
        assert!(!off.should_block(ad, page, "script", "get"));
    }

    #[test]
    fn allowed_site_covers_subdomains_but_not_lookalikes() {
        let sites = vec!["news.example".to_owned()];
        assert!(is_allowed("https://news.example/", &sites));
        assert!(is_allowed("https://m.news.example/a", &sites));
        assert!(!is_allowed("https://fakenews.example/", &sites));
    }

    #[test]
    fn content_rules_end_with_site_exceptions() {
        let json = content_rules_json(
            vec!["||ads.example.net^\n".to_owned()],
            &["news.example".to_owned()],
        )
        .expect("rules");
        let rules: Vec<serde_json::Value> = serde_json::from_str(&json).expect("json");
        let last = rules.last().expect("at least one rule");
        assert_eq!(last["action"]["type"], "ignore-previous-rules");
        assert_eq!(
            last["trigger"]["if-top-url"][0],
            "^https?://([^/]*\\.)?news\\.example[:/]"
        );
    }
}
