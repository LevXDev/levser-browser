//! What each site costs: data received and trackers blocked since Levser was opened. Only kept in memory.
use std::cell::RefCell;
use std::collections::HashMap;

/// Sites remembered at once. Beyond this, the ones that used the least data are dropped.
const SITES: usize = 400;

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Bill {
    pub bytes: u64,
    pub blocked: u64,
}

thread_local! {
    static ALL: RefCell<HashMap<String, Bill>> = RefCell::new(HashMap::new());
}

/// The name a site is counted under, or empty when the address is not a web page.
pub fn site(url: &str) -> &str {
    if !url.starts_with("http") {
        return "";
    }
    let h = crate::store::host_of(url);
    h.strip_prefix("www.").unwrap_or(h)
}

fn change(url: &str, f: impl FnOnce(&mut Bill)) {
    let s = site(url);
    if s.is_empty() {
        return;
    }
    ALL.with_borrow_mut(|a| {
        if let Some(b) = a.get_mut(s) {
            return f(b);
        }
        if a.len() >= SITES {
            let mut v: Vec<u64> = a.values().map(|b| b.bytes).collect();
            v.sort_unstable();
            let mid = v[v.len() / 2];
            a.retain(|_, b| b.bytes > mid);
        }
        f(a.entry(s.into()).or_default());
    });
}

pub fn received(url: &str, n: u64) {
    change(url, |b| b.bytes += n);
}

pub fn blocked(url: &str) {
    change(url, |b| b.blocked += 1);
}

pub fn of(url: &str) -> Bill {
    ALL.with_borrow(|a| a.get(site(url)).copied()).unwrap_or_default()
}

pub fn forget() {
    ALL.with_borrow_mut(HashMap::clear);
}

/// Size for reading: "730 KB", "12.4 MB", "1.25 GB".
pub fn size(n: u64) -> String {
    let f = n as f64;
    match n {
        0..=1_048_575 => format!("{} KB", n.div_ceil(1024)),
        1_048_576..=1_073_741_823 if n < 100 << 20 => format!("{:.1} MB", f / 1_048_576.0),
        1_048_576..=1_073_741_823 => format!("{:.0} MB", f / 1_048_576.0),
        _ => format!("{:.2} GB", f / 1_073_741_824.0),
    }
}

/// Divide the memory of each process over the tabs that have frames in it. `procs`: bytes, and the main frame that
/// each of its frames belongs to.
pub fn split(procs: &[(u64, Vec<u32>)]) -> HashMap<u32, u64> {
    let mut out: HashMap<u32, u64> = HashMap::new();
    for (bytes, roots) in procs {
        for r in roots {
            *out.entry(*r).or_default() += bytes / roots.len() as u64;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dihitung_per_situs() {
        forget();
        received("https://www.a.example/x", 1000);
        received("https://a.example/y?z", 24);
        blocked("https://a.example/");
        received("levser://home", 5);
        assert_eq!(of("https://a.example/lain"), Bill { bytes: 1024, blocked: 1 });
        assert_eq!(of("https://b.example/"), Bill::default());
        for i in 0..2000u64 {
            received(&format!("https://s{i}.example/"), i);
        }
        assert!(ALL.with_borrow(|a| a.len()) <= SITES);
        assert_eq!(of("https://s1999.example/").bytes, 1999);
        forget();
        assert_eq!(of("https://a.example/"), Bill::default());
    }

    #[test]
    fn ukuran() {
        assert_eq!([0, 1, 1536, 1 << 20, 250 << 20, 5 << 28].map(size), ["0 KB", "1 KB", "2 KB", "1.0 MB", "250 MB", "1.25 GB"]);
    }

    #[test]
    fn memori_dibagi() {
        // Tab 1 shares a process with tab 2 and has a frame of its own elsewhere.
        let m = split(&[(300, vec![1, 1, 2]), (50, vec![1]), (70, vec![])]);
        assert_eq!((m[&1], m[&2], m.len()), (250, 100, 2));
    }
}
