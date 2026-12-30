//! Brave `adblock-rust` integration for Levser Browser.
//!
//! Uses `adblock::Engine` (from https://github.com/brave/adblock-rust) with:
//! - Full official EasyList + EasyPrivacy + uBlock Origin (Filters, Quick Fixes, Privacy, Unbreak) + Peter Lowe
//!   rule bundle compressed in `assets/filters.gz` (`154,000+` rules)
//! - Optional user filter lists placed in `<data_dir>/adblock/*.txt`
//! - Fast binary `.dat` engine caching in `<data_dir>/adblock/` for near-instant startup
//! - Zero-lag background initialization so the browser window opens immediately.

use adblock::lists::{FilterSet, ParseOptions};
use adblock::request::Request;
use adblock::Engine;
use flate2::read::GzDecoder;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{OnceLock, RwLock};

static BUILTIN_FILTERS_GZ: &[u8] = include_bytes!("../assets/filters.gz");
static ENGINE: OnceLock<RwLock<Engine>> = OnceLock::new();
static RULE_COUNT: AtomicUsize = AtomicUsize::new(0);

fn decompress_builtin_filters() -> String {
    let mut dec = GzDecoder::new(BUILTIN_FILTERS_GZ);
    let mut text = String::with_capacity(4_500_000);
    let _ = dec.read_to_string(&mut text);
    text
}

fn build_engine(extra_dir: Option<&Path>) -> (Engine, usize) {
    let mut filter_set = FilterSet::new(false);
    let mut count = 0usize;

    let count_lines = |text: &str| {
        text.lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('!') && !l.starts_with('['))
            .count()
    };
    let builtin = decompress_builtin_filters();
    count += count_lines(&builtin);
    filter_set.add_filter_list(builtin, ParseOptions::default());

    // Load any additional user-supplied EasyList/EasyPrivacy/uBlock `.txt` lists from `<data_dir>/adblock/`.
    if let Some(dir) = extra_dir {
        if let Ok(entries) = std::fs::read_dir(dir) {
            let mut files: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.is_file()
                        && p.extension()
                            .and_then(|e| e.to_str())
                            .is_some_and(|e| e.eq_ignore_ascii_case("txt"))
                })
                .collect();
            files.sort();
            for file in files {
                if let Ok(content) = std::fs::read_to_string(&file) {
                    count += count_lines(&content);
                    filter_set.add_filter_list(content, ParseOptions::default());
                }
            }
        }
    }

    (Engine::new_with_filter_set(filter_set), count)
}

fn cache_signature(extra_dir: &Path) -> String {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};

    let mut h = DefaultHasher::new();
    env!("CARGO_PKG_VERSION").hash(&mut h);
    BUILTIN_FILTERS_GZ.len().hash(&mut h);
    if BUILTIN_FILTERS_GZ.len() >= 64 {
        BUILTIN_FILTERS_GZ[..32].hash(&mut h);
        BUILTIN_FILTERS_GZ[BUILTIN_FILTERS_GZ.len() - 32..].hash(&mut h);
    }
    if let Ok(entries) = std::fs::read_dir(extra_dir) {
        let mut items: Vec<(String, u64, u64)> = entries
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                if !p.is_file()
                    || !p
                        .extension()
                        .and_then(|x| x.to_str())
                        .is_some_and(|x| x.eq_ignore_ascii_case("txt"))
                {
                    return None;
                }
                let meta = e.metadata().ok()?;
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_secs());
                Some((e.file_name().to_string_lossy().into_owned(), meta.len(), mtime))
            })
            .collect();
        items.sort();
        items.hash(&mut h);
    }
    format!("v2-{:016x}", h.finish())
}

fn load_or_build(data_dir: &Path) -> (Engine, usize) {
    let adblock_dir = data_dir.join("adblock");
    let _ = std::fs::create_dir_all(&adblock_dir);
    let sig = cache_signature(&adblock_dir);
    let dat_path = adblock_dir.join("engine.dat");
    let meta_path = adblock_dir.join("engine.sig");

    if let (Ok(saved_sig), Ok(bytes)) = (std::fs::read_to_string(&meta_path), std::fs::read(&dat_path)) {
        if let Some((s, cnt)) = saved_sig.trim().split_once(':') {
            if s == sig {
                let mut eng = Engine::default();
                if eng.deserialize(&bytes).is_ok() {
                    return (eng, cnt.parse().unwrap_or(0));
                }
            }
        }
    }

    let (eng, count) = build_engine(Some(&adblock_dir));
    let bytes = eng.serialize();
    let tmp = adblock_dir.join("engine.dat.tmp");
    if std::fs::write(&tmp, bytes).is_ok() && std::fs::rename(&tmp, &dat_path).is_ok() {
        let _ = std::fs::write(&meta_path, format!("{sig}:{count}"));
    }
    (eng, count)
}

fn get_engine() -> &'static RwLock<Engine> {
    ENGINE.get_or_init(|| {
        let (eng, count) = build_engine(None);
        RULE_COUNT.store(count, Ordering::Relaxed);
        RwLock::new(eng)
    })
}

/// Warm up the Brave `adblock-rust` engine in the background so window startup stays instant.
pub fn init_async(data_dir: PathBuf) {
    std::thread::spawn(move || {
        let (eng, count) = load_or_build(&data_dir);
        RULE_COUNT.store(count, Ordering::Relaxed);
        if let Some(lock) = ENGINE.get() {
            if let Ok(mut guard) = lock.write() {
                *guard = eng;
            }
        } else {
            let _ = ENGINE.set(RwLock::new(eng));
        }
    });
}

/// Number of active ad/tracker filter rules loaded into the Brave engine.
pub fn rule_count() -> usize {
    let n = RULE_COUNT.load(Ordering::Relaxed);
    if n > 0 {
        n
    } else {
        let _ = get_engine();
        RULE_COUNT.load(Ordering::Relaxed)
    }
}

/// Evaluate a network request with Brave's `adblock-rust` engine.
pub fn should_block(url: &str, source_url: &str, resource_type: &str, method: &str) -> bool {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return false;
    }
    let src = if source_url.starts_with("http://") || source_url.starts_with("https://") {
        source_url
    } else {
        url
    };
    let m = if method.is_empty() { "get" } else { method };
    let Ok(req) = Request::new(url, src, resource_type, m) else {
        return false;
    };
    let Ok(guard) = get_engine().read() else {
        return false;
    };
    guard.check_network_request(&req).should_block()
}

/// Site-specific cosmetic CSS rules from Brave's `adblock-rust` engine.
pub fn cosmetic_css(page_url: &str) -> Option<String> {
    if !(page_url.starts_with("http://") || page_url.starts_with("https://")) {
        return None;
    }
    let guard = get_engine().read().ok()?;
    let res = guard.url_cosmetic_resources(page_url);
    if res.hide_selectors.is_empty() {
        return None;
    }
    let selectors: Vec<&str> = res
        .hide_selectors
        .iter()
        .map(String::as_str)
        .filter(|s| !s.is_empty() && !s.contains(":style(") && !s.contains(":remove(") && !s.contains(":has-text(") && !s.contains(":xpath(") && !s.contains(":upward(") && !s.contains(":matches-"))
        .collect();
    if selectors.is_empty() {
        return None;
    }
    Some(format!("{}{{display:none!important}}", selectors.join(",")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brave_engine_blocks_ads_and_trackers() {
        // Contextual ads (AdSense, DoubleClick, Yandex Direct)
        assert!(should_block(
            "https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js",
            "https://example.com/",
            "script",
            "get"
        ));
        assert!(should_block(
            "https://ad.doubleclick.net/ddm/ad.js",
            "https://news.example.com/article",
            "script",
            "get"
        ));
        assert!(should_block(
            "https://yandex.ru/ads/system/context.js",
            "https://adblock-tester.com/",
            "script",
            "get"
        ));
        // Analytics & Error monitoring (GA, Yandex Metrica, Hotjar, Sentry, Bugsnag)
        assert!(should_block(
            "https://www.google-analytics.com/analytics.js",
            "https://adblock-tester.com/",
            "script",
            "get"
        ));
        assert!(should_block(
            "https://mc.yandex.ru/metrika/tag.js",
            "https://adblock-tester.com/",
            "script",
            "get"
        ));
        assert!(should_block(
            "https://static.hotjar.com/c/hotjar-12345.js",
            "https://adblock-tester.com/",
            "script",
            "get"
        ));
        assert!(should_block(
            "https://browser.sentry-cdn.com/7.0.0/bundle.min.js",
            "https://adblock-tester.com/",
            "script",
            "get"
        ));
        assert!(should_block(
            "https://d2wy8f7a9ursnm.cloudfront.net/v7/bugsnag.min.js",
            "https://adblock-tester.com/",
            "script",
            "get"
        ));
        // First-party banners on adblock-tester.com (Static + GIF)
        assert!(should_block(
            "https://adblock-tester.com/banners/static_banner.jpg",
            "https://adblock-tester.com/",
            "image",
            "get"
        ));
        assert!(should_block(
            "https://adblock-tester.com/banners/gif_banner.gif",
            "https://adblock-tester.com/",
            "image",
            "get"
        ));
        // YouTube ad endpoints & subdocuments
        assert!(should_block(
            "https://www.youtube.com/api/stats/ads?v=123",
            "https://www.youtube.com/watch?v=123",
            "xmlhttprequest",
            "get"
        ));
        assert!(should_block(
            "https://googleads.g.doubleclick.net/pagead/html/r2026/ad.html",
            "https://example.com/",
            "subdocument",
            "get"
        ));
    }

    #[test]
    fn brave_engine_preserves_normal_sites_and_exceptions() {
        assert!(!should_block(
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://www.youtube.com/",
            "document",
            "get"
        ));
        assert!(!should_block(
            "https://www.youtube.com/youtubei/v1/player?prettyPrint=false",
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "xmlhttprequest",
            "post"
        ));
        assert!(!should_block(
            "https://accounts.google.com/v3/signin/identifier",
            "https://accounts.google.com/",
            "script",
            "get"
        ));
        assert!(!should_block(
            "https://clients2.google.com/service/update2/crx?response=redirect&x=id%3Dabc",
            "https://chromewebstore.google.com/",
            "other",
            "get"
        ));
        assert!(!should_block(
            "https://github.com/LevXDev/levser-browser",
            "https://github.com/",
            "document",
            "get"
        ));
        assert!(rule_count() > 140_000, "expected full EasyList+EasyPrivacy+uBO rules, got {}", rule_count());
    }

    #[test]
    fn brave_engine_cosmetic_rules() {
        let yt_css = cosmetic_css("https://www.youtube.com/watch?v=123").unwrap_or_default();
        assert!(yt_css.contains("#masthead-ad") || yt_css.contains("ytd-ad-slot-renderer"));
        let tester_css = cosmetic_css("https://adblock-tester.com/").unwrap_or_default();
        assert!(tester_css.contains("embed[width=\"240\"]"));
        assert!(tester_css.contains("object[width=\"240\"]"));
    }
}
