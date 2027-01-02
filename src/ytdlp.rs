//! Sites that play their videos in pieces, such as YouTube and Vimeo: yt-dlp (github.com/yt-dlp/yt-dlp, a free
//! program of its own) names the files, and Levser downloads them. It is fetched only after the user agreed, and
//! its SHA-256 digest is checked. Videos protected by DRM are left alone.
use crate::media::{Kind, MediaItem};
use serde_json::Value;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const EXE: &str = "yt-dlp.exe";
const API: &str = "https://api.github.com/repos/yt-dlp/yt-dlp/releases/latest";
const FROM: &str = "https://github.com/yt-dlp/yt-dlp/releases/download/";
const PATIENCE: Duration = Duration::from_secs(90);
const DAY: u64 = 86_400;

fn own() -> PathBuf {
    crate::store::tools_dir().join(EXE)
}

/// The copy Levser fetched, or one the user installed.
pub fn find() -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::iter::once(own()).chain(std::env::split_paths(&path).filter(|d| d.is_absolute()).map(|d| d.join(EXE))).find(|p| p.is_file())
}

/// Age of Levser's own copy in days. None when another copy is used: that one is the user's to update.
fn age() -> Option<u64> {
    let t = std::fs::metadata(own()).ok()?.modified().ok()?;
    Some(t.elapsed().map_or(0, |d| d.as_secs() / DAY))
}

/// Fetch the latest yt-dlp from its own releases.
pub fn install() -> Result<(), String> {
    let raw = crate::google::http("GET", API, "Accept: application/vnd.github+json", &[])?;
    let v: Value = serde_json::from_slice(&raw).map_err(|e| e.to_string())?;
    let a = v["assets"].as_array().and_then(|a| a.iter().find(|a| a["name"] == EXE)).ok_or("yt-dlp: ?")?;
    let url = a["browser_download_url"].as_str().filter(|u| u.starts_with(FROM)).ok_or("yt-dlp: URL?")?;
    let sha = a["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).ok_or("yt-dlp: SHA-256?")?;
    let file = crate::google::download(url, 100_000_000, |_, _| ())?;
    let got: String = crate::google::sha256(&file).iter().map(|b| format!("{b:02x}")).collect();
    if !got.eq_ignore_ascii_case(sha) {
        return Err("yt-dlp: SHA-256 ≠".into());
    }
    let to = own();
    let part = to.with_extension(format!("{}.part", std::process::id()));
    std::fs::create_dir_all(crate::store::tools_dir()).map_err(|e| e.to_string())?;
    std::fs::write(&part, &file).and_then(|_| std::fs::rename(&part, &to)).map_err(|e| {
        let _ = std::fs::remove_file(&part);
        e.to_string()
    })
}

fn run(url: &str) -> Result<Value, String> {
    let exe = find().ok_or("yt-dlp: ?")?;
    let mut child = Command::new(exe)
        .args(["--ignore-config", "--no-cache-dir", "--no-warnings", "--no-playlist", "--playlist-items", "1", "--socket-timeout", "15", "--retries", "2"])
        // yt-dlp needs a JavaScript runtime for every quality of YouTube. It looks for Deno by itself.
        .args(["--js-runtimes", "node", "--encoding", "utf-8", "-J", "--", url])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .spawn()
        .map_err(|e| e.to_string())?;
    let drain = |r: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut b = Vec::new();
            if let Some(r) = r {
                let _ = r.take(64 << 20).read_to_end(&mut b);
            }
            b
        })
    };
    let out = drain(child.stdout.take().map(|r| Box::new(r) as _));
    let err = drain(child.stderr.take().map(|r| Box::new(r) as _));
    let start = Instant::now();
    while child.try_wait().map_err(|e| e.to_string())?.is_none() {
        if start.elapsed() > PATIENCE {
            let _ = child.kill();
            return Err("yt-dlp: timeout".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    match serde_json::from_slice::<Value>(&out.join().unwrap_or_default()) {
        Ok(v) if v.is_object() => Ok(v),
        _ => Err(reason(&String::from_utf8_lossy(&err.join().unwrap_or_default()))),
    }
}

/// What yt-dlp says went wrong, without its advice about the command line.
fn reason(err: &str) -> String {
    let line = err.lines().rev().find_map(|l| l.trim().strip_prefix("ERROR:")).or_else(|| err.lines().last()).unwrap_or("yt-dlp: ?");
    let line = line.split("; please report").next().unwrap_or(line).split(" Use --").next().unwrap_or(line);
    line.trim().chars().take(220).collect()
}

/// Everything that can be downloaded at this address, best first.
pub fn read(url: &str) -> Result<Vec<MediaItem>, String> {
    // Sites change all the time, and an old yt-dlp stops working.
    if age().is_some_and(|d| d >= 14) {
        let _ = install();
    }
    let v = match run(url) {
        Err(_) if age().is_some_and(|d| d >= 1) && install().is_ok() => run(url)?,
        r => r?,
    };
    parse(&v, url).map_err(|e| crate::lang::tr(e).to_string())
}

pub fn parse(v: &Value, page: &str) -> Result<Vec<MediaItem>, &'static str> {
    let v = v["entries"].get(0).filter(|e| e.is_object()).unwrap_or(v);
    if v["is_live"] == true {
        return Err("Siaran langsung belum bisa diunduh");
    }
    let text = |v: &Value| v.as_str().unwrap_or("").to_string();
    let title: String = text(&v["title"]).trim().chars().take(72).collect();
    // A site with a single file has no list of formats.
    let one = std::slice::from_ref(v);
    let all = v["formats"].as_array().map_or(one, |f| f);
    let has = |f: &Value, k: &str| f[k] != "none";
    let usable = |f: &&Value| {
        let to = f["url"].as_str().unwrap_or("");
        to.starts_with("http") && f["has_drm"] != true && matches!(f["protocol"].as_str(), None | Some("https" | "http" | "m3u8_native" | "m3u8")) && f["ext"] != "mhtml"
    };
    let hls = |f: &Value| f["protocol"].as_str().is_some_and(|p| p.starts_with("m3u8"));
    let size = |f: &Value| f["filesize"].as_i64().or_else(|| f["filesize_approx"].as_f64().map(|n| n as i64)).unwrap_or(0);
    let rate = |f: &Value| f["tbr"].as_f64().or_else(|| f["abr"].as_f64()).unwrap_or(0.0);
    let best = |hl: bool| {
        all.iter().filter(usable).filter(|f| f["vcodec"] == "none" && has(f, "acodec") && hls(f) == hl && (hl || f["ext"] == "m4a"))
            // The original language, when the site offers translated voices.
            .max_by(|a, b| {
                let key = |f: &Value| (f["language_preference"].as_i64().unwrap_or(-1), rate(f));
                key(a).partial_cmp(&key(b)).unwrap_or(std::cmp::Ordering::Equal)
            })
    };
    let (voice, voice_hls) = (best(false), best(true));
    let item = |f: &Value, kind: Kind, ext: &str| MediaItem {
        url: text(&f["url"]),
        canonical: text(&f["url"]),
        kind,
        ext: ext.into(),
        title: title.clone(),
        quality: String::new(),
        size: size(f),
        duration: v["duration"].as_f64().unwrap_or(0.0),
        referer: f["http_headers"]["Referer"].as_str().unwrap_or(page).into(),
        origin: String::new(),
        ua: text(&f["http_headers"]["User-Agent"]),
        playing: false,
        probed: true,
        audio_url: None,
    };
    let mut found: Vec<(u64, u64, u32, MediaItem)> = Vec::new();
    for f in all.iter().filter(usable).filter(|f| has(f, "vcodec")) {
        let (w, h) = (f["width"].as_u64().unwrap_or(0), f["height"].as_u64().unwrap_or(0));
        let p = if w > 0 && h > 0 { w.min(h) } else { h };
        let codec = f["vcodec"].as_str().unwrap_or("");
        // AVC plays everywhere; newer codecs are taken only for sizes it is not offered in.
        let plain = codec.is_empty() || codec.starts_with("avc") || codec.starts_with("h264");
        let (way, m) = match (hls(f), has(f, "acodec")) {
            (false, true) => (3, item(f, Kind::Video, f["ext"].as_str().unwrap_or("mp4"))),
            (false, false) if f["ext"] == "mp4" => {
                let Some(a) = voice else { continue };
                let m = item(f, Kind::Video, "mp4");
                let size = if m.size > 0 && size(a) > 0 { m.size + size(a) } else { 0 };
                (2, MediaItem { size, audio_url: a["url"].as_str().map(String::from), ..m })
            }
            (false, false) => continue,
            (true, sound) => {
                let a = if sound { None } else { voice_hls };
                // Its size is a guess, and the real one follows from the pieces.
                (1, MediaItem { size: 0, audio_url: a.and_then(|a| a["url"].as_str()).map(String::from), ..item(f, Kind::Hls, "ts") })
            }
        };
        let fps = f["fps"].as_f64().unwrap_or(0.0).round() as u64;
        let fast = if fps > 31 { fps } else { 0 };
        let quality = match (p, fast) {
            (0, _) => String::new(),
            (p, 0) => format!("{p}p"),
            (p, n) => format!("{p}p{n}"),
        };
        let rank = plain as u32 * 10 + way;
        let m = MediaItem { quality, ..m };
        match found.iter_mut().find(|x| x.0 == p) {
            Some(x) if (rank, fast, m.size) > (x.2, x.1, x.3.size) => *x = (p, fast, rank, m),
            Some(_) => {}
            None => found.push((p, fast, rank, m)),
        }
    }
    found.sort_by_key(|x| std::cmp::Reverse(x.0));
    let mut out: Vec<MediaItem> = found.into_iter().take(9).map(|x| x.3).collect();
    let sound = voice.or_else(|| all.iter().filter(usable).filter(|f| f["vcodec"] == "none" && has(f, "acodec") && !hls(f)).max_by(|a, b| rate(a).total_cmp(&rate(b))));
    match (sound, voice_hls) {
        (Some(a), _) => out.push(item(a, Kind::Audio, a["ext"].as_str().unwrap_or("m4a"))),
        (None, Some(a)) if out.is_empty() => out.push(MediaItem { size: 0, ..item(a, Kind::Hls, "ts") }),
        _ => {}
    }
    match out.is_empty() {
        true if all.iter().any(|f| f["has_drm"] == true) => Err("Media ini terenkripsi atau dilindungi DRM"),
        true => Err("Tidak ada media yang terdeteksi di halaman ini."),
        false => Ok(out),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn qualities_from_formats() {
        let f = |id: &str, ext: &str, h: u64, v: &str, a: &str, proto: &str, n: i64| json!({ "url": format!("https://r1.test/{id}"), "ext": ext, "width": h * 16 / 9, "height": h, "vcodec": v, "acodec": a, "protocol": proto, "filesize": n, "fps": if id == "60" { 60 } else { 25 }, "tbr": n });
        let v = json!({ "title": "A film", "duration": 61.5, "formats": [
            { "url": "https://r1.test/sb", "ext": "mhtml", "vcodec": "none", "acodec": "none", "protocol": "mhtml" },
            f("low", "m4a", 0, "none", "mp4a", "https", 10), f("voice", "m4a", 0, "none", "mp4a", "https", 20), f("opus", "webm", 0, "none", "opus", "https", 30),
            f("18", "mp4", 360, "avc1", "mp4a", "https", 100), f("v360", "mp4", 360, "avc1", "none", "https", 90),
            f("av1080", "mp4", 1080, "av01", "none", "https", 300), f("avc1080", "mp4", 1080, "avc1", "none", "https", 500), f("vp1080", "webm", 1080, "vp9", "none", "https", 400),
            f("av2160", "mp4", 2160, "av01", "none", "https", 900), f("60", "mp4", 720, "avc1", "none", "https", 200),
            f("h480", "mp4", 480, "avc1", "mp4a", "m3u8_native", 0), f("dash", "mp4", 1440, "avc1", "none", "http_dash_segments", 0),
        ] });
        let got = parse(&v, "https://site.test/1").unwrap();
        let short: Vec<_> = got.iter().map(|m| (m.quality.as_str(), m.url.rsplit('/').next().unwrap(), m.size, m.audio_url.is_some())).collect();
        assert_eq!(short, [("2160p", "av2160", 920, true), ("1080p", "avc1080", 520, true), ("720p60", "60", 220, true), ("480p", "h480", 0, false), ("360p", "18", 100, false), ("", "voice", 20, false)]);
        assert_eq!((got[3].kind, got[5].kind, got[0].audio_url.as_deref()), (Kind::Hls, Kind::Audio, Some("https://r1.test/voice")));
        assert_eq!((got[0].title.as_str(), got[0].referer.as_str()), ("A film", "https://site.test/1"));
    }

    #[test]
    fn locked_live_and_single_files() {
        let locked = json!({ "formats": [{ "url": "https://a.test/1", "ext": "mp4", "has_drm": true }] });
        assert_eq!(parse(&locked, "").unwrap_err(), "Media ini terenkripsi atau dilindungi DRM");
        assert!(parse(&json!({ "is_live": true, "url": "https://a.test/1" }), "").is_err());
        assert!(parse(&json!({ "url": "file:///c:/x.mp4", "ext": "mp4" }), "").is_err());
        let one = parse(&json!({ "entries": [{ "url": "https://a.test/1", "ext": "webm", "title": "T" }] }), "").unwrap();
        assert_eq!((one.len(), one[0].ext.as_str(), one[0].kind), (1, "webm", Kind::Video));
    }

    #[test]
    fn errors_are_short() {
        assert_eq!(reason("WARNING: x\nERROR: [youtube] abc: Private video. Sign in; please report this\n"), "[youtube] abc: Private video. Sign in");
        assert_eq!(reason(""), "yt-dlp: ?");
    }
}
