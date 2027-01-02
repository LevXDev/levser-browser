//! "Search in what you read": the text of pages the user has read, searched by a sentence that is remembered roughly.
//!
//! Every page is one record in `bacaan.bin`, compressed and then encrypted with DPAPI, so only the same Windows account
//! can open it. Records are appended, and a search reads them one at a time: nothing stays in memory. Nothing here
//! ever leaves the computer; the file is not part of the Drive sync either.
use crate::store;
use flate2::{read::DeflateDecoder, write::DeflateEncoder, Compression};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::Mutex;

const FILE: &str = "bacaan.bin";
/// The oldest quarter is dropped above this size (about ten thousand pages).
const FILE_MAX: usize = 24 << 20;
/// Characters kept per page, and the least that is worth keeping.
const TEXT_MAX: usize = 16_000;
const TEXT_MIN: usize = 160;
/// Results shown for one search.
pub const FOUND_MAX: usize = 60;

/// Reads and writes happen on background threads, one at a time.
static LOCK: Mutex<()> = Mutex::new(());

#[derive(Clone, Serialize, Deserialize)]
pub struct Page {
    pub url: String,
    pub title: String,
    pub time: u64,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub url: String,
    pub title: String,
    pub time: u64,
    /// The part of the page that matches.
    pub snip: String,
    /// Its first words, for jumping there when the page opens.
    pub jump: String,
    score: u32,
}

/// Runs in the page. Pages that ask for a password, and fields the user types in, are never read.
pub const JS: &str = r#"(()=>{try{
if([...document.querySelectorAll('input[type=password],input[autocomplete^=cc-]')].some(e=>e.offsetParent))return null;
const len=e=>e?(e.innerText||'').length:0;
let m=document.querySelector('article')||document.querySelector('main,[role=main]');
if(len(m)<400)m=document.body;
return {u:location.href,t:(m.innerText||'').slice(0,48000)};
}catch(e){return null}})()"#;

/// Whether this address may be remembered: result pages of search engines only repeat other pages.
pub fn wanted(url: &str) -> bool {
    let path = url.split_once("://").map_or("", |x| x.1).split_once('/').map_or("", |x| x.1);
    url.starts_with("http") && !path.starts_with("search?") && !path.starts_with("search/") && !path.starts_with("?q=")
}

/// Tidy up the text of a page: trimmed lines, no repeats of the line before. None when there is too little of it.
pub fn clean(raw: &str) -> Option<String> {
    let mut out = String::new();
    let mut last = String::new();
    let mut n = 0;
    for l in raw.lines().filter(|l| l.chars().any(char::is_alphanumeric)) {
        let l = l.split_whitespace().collect::<Vec<_>>().join(" ");
        if l == last {
            continue;
        }
        out.extend(l.chars().take(TEXT_MAX - n));
        out.push('\n');
        n += l.chars().count() + 1;
        last = l;
        if n >= TEXT_MAX {
            break;
        }
    }
    (n >= TEXT_MIN).then_some(out)
}

fn seal(p: &Page) -> Option<Vec<u8>> {
    let mut z = DeflateEncoder::new(Vec::new(), Compression::default());
    z.write_all(&serde_json::to_vec(p).ok()?).ok()?;
    store::protect(&z.finish().ok()?)
}

fn open(raw: &[u8]) -> Option<Page> {
    let mut out = Vec::new();
    DeflateDecoder::new(&store::unprotect(raw)?[..]).take(1 << 20).read_to_end(&mut out).ok()?;
    serde_json::from_slice(&out).ok()
}

/// Every record in the file, oldest first. A record cut short by a power loss ends the list.
fn records(raw: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut rest = raw;
    while let Some((n, r)) = rest.split_first_chunk::<4>() {
        let n = u32::from_le_bytes(*n) as usize;
        let Some((one, r)) = r.split_at_checked(n) else { break };
        out.push(one);
        rest = r;
    }
    out
}

fn write(dir: &Path, all: &[&[u8]]) -> bool {
    let raw: Vec<u8> = all.iter().flat_map(|r| (r.len() as u32).to_le_bytes().into_iter().chain(r.iter().copied())).collect();
    let tmp = dir.join(format!("{FILE}.tmp"));
    std::fs::write(&tmp, raw).is_ok() && std::fs::rename(&tmp, dir.join(FILE)).is_ok()
}

pub fn add(dir: &Path, p: &Page) -> bool {
    let _one = LOCK.lock();
    let Some(rec) = seal(p) else { return false };
    let path = dir.join(FILE);
    let raw = std::fs::read(&path).unwrap_or_default();
    let old = records(&raw);
    let whole: usize = old.iter().map(|r| r.len() + 4).sum();
    if whole != raw.len() || raw.len() + rec.len() > FILE_MAX {
        // Damaged at the end, or full: write it again without the oldest part.
        let mut size = whole;
        let mut from = 0;
        while from < old.len() && size + rec.len() > FILE_MAX / 4 * 3 && raw.len() + rec.len() > FILE_MAX {
            size -= old[from].len() + 4;
            from += 1;
        }
        let mut keep = old[from..].to_vec();
        keep.push(&rec);
        return write(dir, &keep);
    }
    let one = [&(rec.len() as u32).to_le_bytes()[..], &rec].concat();
    std::fs::OpenOptions::new().create(true).append(true).open(path).and_then(|mut f| f.write_all(&one)).is_ok()
}

/// Remove every record of these addresses, or everything when the list is None.
pub fn forget(dir: &Path, urls: Option<&[String]>) -> bool {
    let _one = LOCK.lock();
    let path = dir.join(FILE);
    let Some(urls) = urls else { return !path.exists() || std::fs::remove_file(path).is_ok() };
    let raw = std::fs::read(&path).unwrap_or_default();
    let all = records(&raw);
    let keep: Vec<&[u8]> = all.iter().copied().filter(|r| open(r).is_some_and(|p| !urls.contains(&p.url))).collect();
    keep.len() == all.len() || write(dir, &keep)
}

pub fn any(dir: &Path) -> bool {
    std::fs::metadata(dir.join(FILE)).is_ok_and(|m| m.len() > 0)
}

/// The best matches first. An address read several times counts once, in its latest version.
pub fn search(dir: &Path, q: &str) -> Vec<Found> {
    let raw = {
        let _one = LOCK.lock();
        std::fs::read(dir.join(FILE)).unwrap_or_default()
    };
    let words = query(q);
    let mut seen = HashSet::new();
    let mut out: Vec<Found> = records(&raw)
        .into_iter()
        .rev()
        .filter_map(open)
        .filter(|p| seen.insert(p.url.clone()))
        .filter_map(|p| look(&p, &words))
        .collect();
    out.sort_by(|a, b| b.score.cmp(&a.score).then(b.time.cmp(&a.time)));
    out.truncate(FOUND_MAX);
    out
}

/// One letter in the form used for comparing: no upper case, accents, or Arabic vowel marks.
fn fold(c: char) -> Option<char> {
    Some(match c {
        '\u{64b}'..='\u{65f}' | '\u{670}' | '\u{640}' | '\u{300}'..='\u{36f}' => return None,
        'أ' | 'إ' | 'آ' | 'ٱ' => 'ا',
        'ى' => 'ي',
        'ة' => 'ه',
        _ => match c.to_lowercase().next().unwrap_or(c) {
            'à'..='å' => 'a',
            'ç' => 'c',
            'è'..='ë' => 'e',
            'ì'..='ï' => 'i',
            'ñ' => 'n',
            'ò'..='ö' => 'o',
            'ù'..='ü' => 'u',
            'ý' | 'ÿ' => 'y',
            l => l,
        },
    })
}

fn folded(s: &str) -> String {
    s.chars().filter_map(fold).collect()
}

/// The words of a text with their place in it. Chinese and Japanese have no spaces: every sign is a word.
fn words(s: &str) -> Vec<(String, usize, usize)> {
    let mut out: Vec<(String, usize, usize)> = Vec::new();
    let mut open = false;
    for (i, c) in s.char_indices() {
        let end = i + c.len_utf8();
        let Some(f) = fold(c) else {
            if let (true, Some(w)) = (open, out.last_mut()) {
                w.2 = end;
            }
            continue;
        };
        if !f.is_alphanumeric() {
            open = false;
            continue;
        }
        let alone = matches!(f, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}');
        match out.last_mut() {
            Some(w) if open && !alone => {
                w.0.push(f);
                w.2 = end;
            }
            _ => out.push((f.to_string(), i, end)),
        }
        open = !alone;
    }
    out
}

fn query(q: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (w, ..) in words(q) {
        if !out.contains(&w) && out.len() < 24 {
            out.push(w);
        }
    }
    out
}

/// Long words say more about a sentence than short ones.
fn weight(w: &str) -> u32 {
    w.chars().count().clamp(1, 8) as u32
}

fn same(doc: &str, q: &str) -> bool {
    let near = |d: &str| d == q || q.chars().count() >= 4 && d.starts_with(q);
    // Arabic writes "and", "with", "for" as one letter in front of the word.
    near(doc) || q.chars().count() >= 3 && doc.strip_prefix(['و', 'ف', 'ب', 'ل', 'ك']).is_some_and(near)
}

fn look(p: &Page, q: &[String]) -> Option<Found> {
    let total: u32 = q.iter().map(|w| weight(w)).sum();
    if total == 0 {
        return None;
    }
    let enough = |n: u32| n * 10 >= total * 6;
    // Quick check first: most pages contain too few of the words.
    let (title, body) = (folded(&p.title), folded(&p.text));
    if !enough(q.iter().filter(|w| body.contains(w.as_str()) || title.contains(w.as_str())).map(|w| weight(w)).sum()) {
        return None;
    }
    let doc = words(&p.text);
    let hits: Vec<(usize, usize)> =
        doc.iter().enumerate().filter_map(|(i, d)| q.iter().position(|w| same(&d.0, w)).map(|k| (i, k))).collect();
    // The stretch of text that holds most of the sentence; words in the remembered order count extra.
    let reach = (q.len() * 3).max(12);
    let mut best = (0u32, 0u32, 0usize);
    for (n, &(at, _)) in hits.iter().enumerate() {
        let (mut seen, mut got, mut row) = (0u32, 0u32, 0u32);
        let mut before: Option<(usize, usize)> = None;
        for &(i, k) in hits[n..].iter().take_while(|h| h.0 < at + reach) {
            if seen & 1 << k == 0 {
                seen |= 1 << k;
                got += weight(&q[k]);
            }
            if before.is_some_and(|(a, b)| a + 1 == i && b + 1 == k) {
                row += 1;
            }
            before = Some((i, k));
        }
        if (got, row) > (best.0, best.1) {
            best = (got, row, at);
        }
    }
    let named = words(&p.title);
    let head: u32 = q.iter().filter(|w| named.iter().any(|d| same(&d.0, w))).map(|w| weight(w)).sum();
    if !enough(best.0.max(head)) {
        return None;
    }
    let score = best.0 * 100 / total + best.1.min(8) * 6 + head * 25 / total;
    let (mut snip, mut jump) = (String::new(), String::new());
    if let Some(first) = doc.get(best.2) {
        let from = doc[best.2.saturating_sub(4)].1;
        let end = p.text[from..].char_indices().nth(220).map_or(p.text.len(), |c| from + c.0);
        snip = p.text[from..end].split_whitespace().collect::<Vec<_>>().join(" ");
        // Text that spans two paragraphs is not found by the engine, so stay on one line.
        let line = p.text[first.1..].lines().next().unwrap_or("");
        jump = line.split_whitespace().take(6).collect::<Vec<_>>().join(" ");
    }
    Some(Found { url: p.url.clone(), title: p.title.clone(), time: p.time, snip, jump, score })
}

/// The address that opens the page at the sentence that was found.
pub fn address(f: &Found) -> String {
    if f.jump.is_empty() || f.url.contains('#') {
        return f.url.clone();
    }
    let enc: String = f
        .jump
        .bytes()
        .map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect();
    format!("{}#:~:text={enc}", f.url)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(url: &str, title: &str, text: &str) -> Page {
        Page { url: url.into(), title: title.into(), time: 1, text: text.into() }
    }

    fn fake(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("levser-recall-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn kalimat_yang_diingat_kira_kira() {
        let a = page("https://a.example/", "Coffee", "Intro line here\nThe best temperature for brewing coffee is around 93 degrees\nMore text");
        let b = page("https://b.example/", "Tea", "Green tea wants cooler water than coffee does, with a short brewing time");
        let q = query("best brewing temperature coffee");
        let f = look(&a, &q).unwrap();
        assert!(f.snip.contains("93 degrees") && f.jump.starts_with("best temperature"), "{f:?}");
        assert!(look(&b, &q).is_none());
        assert!(look(&a, &query("quantum physics lecture")).is_none());
        assert!(look(&a, &query("  ,. ")).is_none());
    }

    #[test]
    fn aksen_dan_arab() {
        let p = page("https://c.example/", "", "Un café très agréable\nالطَّقْسُ جميلٌ اليومَ في الرِّباط والقهوة لذيذة");
        assert!(look(&p, &query("CAFE tres agreable")).is_some());
        let f = look(&p, &query("الطقس جميل الرباط")).unwrap();
        assert!(f.jump.starts_with("الطَّقْسُ"));
        assert!(look(&p, &query("القهوه لذيذه")).is_some());
    }

    #[test]
    fn urutan_kata_dihargai() {
        let q = query("rust memory safety rules");
        let a = look(&page("https://x/", "", "the rust memory safety rules explained"), &q).unwrap();
        let b = look(&page("https://y/", "", "rules of safety, memory in rust explained"), &q).unwrap();
        assert!(a.score > b.score);
    }

    #[test]
    fn simpan_cari_lupa() {
        let d = fake("simpan");
        let long = "Whales sleep vertically in the ocean for short periods of time";
        assert!(add(&d, &page("https://w.example/1", "Whales", "old version of the page")));
        assert!(add(&d, &page("https://w.example/1", "Whales", long)));
        assert!(add(&d, &page("https://w.example/2", "Cats", "Cats sleep most of the day on a warm sofa")));
        let raw = std::fs::read(d.join(FILE)).unwrap();
        assert!(!raw.windows(6).any(|w| w == b"Whales" || w == b"exampl"), "the file must be encrypted");
        let f = search(&d, "whales sleep vertically");
        assert_eq!((f.len(), f[0].url.as_str()), (1, "https://w.example/1"));
        // A record cut off at the end does not take the others with it.
        std::fs::write(d.join(FILE), &raw[..raw.len() - 5]).unwrap();
        assert_eq!(search(&d, "whales vertically").len(), 1);
        assert!(add(&d, &page("https://w.example/3", "Dogs", "Dogs sleep near the door")));
        assert_eq!(search(&d, "dogs near door").len(), 1);
        assert!(forget(&d, Some(&["https://w.example/1".into()])));
        assert!(search(&d, "whales vertically").is_empty() && any(&d));
        assert!(forget(&d, None) && !any(&d) && forget(&d, None));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn alamat_ke_kalimat() {
        let mut f = look(&page("https://a/", "", "hello big world, again"), &query("hello big world")).unwrap();
        assert_eq!(address(&f), "https://a/#:~:text=hello%20big%20world%2C%20again");
        f.url = "https://a/#x".into();
        assert_eq!(address(&f), "https://a/#x");
    }

    #[test]
    fn halaman_yang_diingat() {
        assert!(wanted("https://en.wikipedia.org/wiki/Search?x=1") && wanted("https://a.example/"));
        assert!(!wanted("https://www.google.com/search?q=x") && !wanted("https://duckduckgo.com/?q=x") && !wanted("levser://home"));
        assert!(clean("short").is_none());
        let t = clean(&"  word   word \n\n word word\n---\n".repeat(30));
        assert!(t.is_none(), "one repeated line is not a page");
        assert!(clean(&(0..60).map(|i| format!("line {i}\n")).collect::<String>()).unwrap().starts_with("line 0\nline 1\n"));
        assert!(clean(&(0..90_000).map(|i| format!("w{i} ")).collect::<String>()).is_some());
    }
}
