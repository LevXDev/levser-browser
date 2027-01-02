//! Keyboard-native TUI Command Palette (`Ctrl+K`) fuzzy matching engine.
//!
//! Inspired by keyboard-first terminal UIs (fuzzy filtering, category tags, shortcut chips,
//! instant arrow navigation, and zero web-engine memory overhead).

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaletteAction {
    Cmd(crate::app::Cmd),
    SwitchTab(usize),
    OpenUrl(String),
    ReopenClosed(usize),
    ToggleAdblock,
    ToggleDarkWeb,
    ToggleSideSlim,
    Douse,
    SavePage,
    DetachTab,
    CheckUpdate,
    OpenDesk(String),
    /// Set the memory limit, in MB.
    Ram(u64),
    /// Search the pages that were read.
    FindRead(String),
    Companion(usize),
}

/// "RAM 800", "ram 1.5 gb", or "ram off": a memory limit in MB, where 0 means none.
pub fn ram_limit(q: &str) -> Option<u64> {
    let q = q.trim().to_lowercase();
    let rest = ["ram", "memory", "mem", "الرام", "رام", "ذاكرة"].iter().find_map(|w| q.strip_prefix(w))?.trim_start_matches([':', '=', ' ']);
    if ["off", "0", "mati"].contains(&rest) {
        return Some(0);
    }
    let end = rest.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(rest.len());
    let n: f64 = rest[..end].parse().ok()?;
    let mb = match rest[end..].trim() {
        "gb" | "g" => n * 1024.0,
        "" | "mb" | "m" => n,
        _ => return None,
    };
    (200.0..=65536.0).contains(&mb).then_some(mb as u64)
}

#[derive(Clone, Debug)]
pub struct PaletteEntry {
    pub kind: &'static str,
    pub title: String,
    pub detail: String,
    pub key: &'static str,
    pub active: bool,
    pub action: PaletteAction,
}

/// Score `query` as a fuzzy subsequence against `text`.
/// Higher scores indicate tighter, earlier, word-boundary-aligned matches.
pub fn fuzzy_score(query: &str, text: &str) -> Option<i32> {
    let q: Vec<char> = query.trim().to_lowercase().chars().collect();
    if q.is_empty() {
        return Some(0);
    }
    let t: Vec<char> = text.to_lowercase().chars().collect();
    if t.is_empty() {
        return None;
    }

    // Fast exact / prefix / substring bonuses before subsequence scan
    let q_str: String = q.iter().collect();
    let t_str: String = t.iter().collect();
    if t_str == q_str {
        return Some(1000);
    }
    if t_str.starts_with(&q_str) {
        return Some(850 - (t.len() as i32).min(200));
    }

    let mut qi = 0usize;
    let mut score = 0i32;
    let mut prev_match: Option<usize> = None;

    for (ti, &tc) in t.iter().enumerate() {
        if tc == q[qi] {
            score += 20;
            // Word boundary or start-of-string bonus
            let at_boundary = ti == 0
                || matches!(
                    t[ti - 1],
                    ' ' | '-' | '_' | '/' | '.' | ':' | '(' | '['
                );
            if at_boundary {
                score += 28;
            }
            // Consecutive characters bonus
            if let Some(pm) = prev_match {
                if ti == pm + 1 {
                    score += 22;
                } else {
                    score -= ((ti - pm - 1) as i32).min(15);
                }
            } else {
                // Earlier first match wins
                score -= (ti as i32).min(30);
            }
            prev_match = Some(ti);
            qi += 1;
            if qi == q.len() {
                break;
            }
        }
    }

    if qi == q.len() {
        if t_str.contains(&q_str) {
            score += 90;
        }
        Some(score.max(1))
    } else {
        None
    }
}

/// Filter and rank palette entries by fuzzy score against title, detail, kind, and shortcut.
pub fn filter_entries(entries: &[PaletteEntry], query: &str, limit: usize) -> Vec<PaletteEntry> {
    let q = query.trim();
    if q.is_empty() {
        return entries.iter().take(limit).cloned().collect();
    }
    let mut scored: Vec<(i32, usize, &PaletteEntry)> = entries
        .iter()
        .enumerate()
        .filter_map(|(idx, e)| {
            let best_title = fuzzy_score(q, &e.title).map(|s| s + 40);
            let best_detail = fuzzy_score(q, &e.detail);
            let best_kind = fuzzy_score(q, e.kind).map(|s| s - 10);
            let best_key = if !e.key.is_empty() {
                fuzzy_score(q, e.key).map(|s| s - 15)
            } else {
                None
            };
            let best = [best_title, best_detail, best_kind, best_key]
                .into_iter()
                .flatten()
                .max()?;
            Some((best, idx, e))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    scored.into_iter().take(limit).map(|(_, _, e)| e.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuzzy_ranks_prefix_and_word_boundaries_highest() {
        let s_exact = fuzzy_score("dark", "Dark").unwrap();
        let s_prefix = fuzzy_score("dark", "Dark Website Mode").unwrap();
        let s_word = fuzzy_score("dwm", "Dark Website Mode").unwrap();
        let s_miss = fuzzy_score("zzz", "Dark Website Mode");
        assert!(s_exact > s_prefix);
        assert!(s_prefix > 0 && s_word > 0);
        assert!(s_miss.is_none());
    }

    #[test]
    fn ram_limit_reads_what_people_type() {
        assert_eq!(ram_limit("RAM 800"), Some(800));
        assert_eq!(ram_limit("ram 1.5 GB"), Some(1536));
        assert_eq!(ram_limit("رام 700"), Some(700));
        assert_eq!(ram_limit("ram off"), Some(0));
        for bad in ["ram", "ram 5", "ram prices 2024", "800", "rambo", "ram 800 eur"] {
            assert_eq!(ram_limit(bad), None, "{bad}");
        }
    }

    #[test]
    fn filter_entries_returns_best_matches_first() {
        let items = vec![
            PaletteEntry {
                kind: "CMD",
                title: "Save Web Page as HTML".into(),
                detail: "Download current page HTML".into(),
                key: "Ctrl+S",
                active: false,
                action: PaletteAction::SavePage,
            },
            PaletteEntry {
                kind: "CMD",
                title: "Smart Website Dark Mode".into(),
                detail: "Darken bright websites automatically".into(),
                key: "Ctrl+Shift+M",
                active: false,
                action: PaletteAction::ToggleDarkWeb,
            },
            PaletteEntry {
                kind: "TAB",
                title: "GitHub - LevXDev/levser-browser".into(),
                detail: "https://github.com/LevXDev/levser-browser".into(),
                key: "",
                active: false,
                action: PaletteAction::SwitchTab(0),
            },
        ];
        let res = filter_entries(&items, "dark", 8);
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].title, "Smart Website Dark Mode");

        let tab_res = filter_entries(&items, "levser", 8);
        assert_eq!(tab_res.len(), 1);
        assert_eq!(tab_res[0].kind, "TAB");
    }
}
