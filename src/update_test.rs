use super::*;
use std::io::{Read, Write};

#[test]
fn banding_versi() {
    assert!(newer("v1.0.1", "1.0.0") && newer("1.10", "1.9.9") && newer("2", "1.99.99"));
    assert!(!newer("1.0.0", "1.0.0") && !newer("0.9", "1.0.0") && !newer("beta", "1.0.0") && !newer("1.0.0.1", "1.0.0"));
}

#[test]
fn sumber_rilis() {
    let (api, trusted) = source().unwrap();
    assert_eq!(api, "https://api.github.com/repos/LevXDev/levser-browser/releases/latest");
    assert_eq!(trusted, "https://github.com/LevXDev/levser-browser/releases/download/");
}

/// A fake server replaces GitHub: a matching digest is accepted, a wrong digest or foreign address is rejected.
#[test]
fn unduh_dan_cocokkan_sidik() {
    let srv = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/", srv.local_addr().unwrap());
    let good: String = sha256(b"ISI INSTALLER").iter().map(|b| format!("{b:02X}")).collect();
    let json = |sha: &str, host: &str| {
        format!(r#"{{"tag_name":"v9.1.0","assets":[{{"name":"LevserBrowserSetup.exe","browser_download_url":"{host}setup","digest":"sha256:{sha}"}}]}}"#)
    };
    let pages = [json(&good, &base), json(&"0".repeat(64), &base), json(&good, "http://lain.test/")];
    std::thread::spawn(move || {
        for c in srv.incoming() {
            let mut c = c.unwrap();
            let mut b = [0u8; 2048];
            let n = c.read(&mut b).unwrap();
            let req = String::from_utf8_lossy(&b[..n]).into_owned();
            let body = match req.split(' ').nth(1).unwrap() {
                "/setup" => "ISI INSTALLER",
                p => &pages[p[1..].parse::<usize>().unwrap()],
            };
            write!(c, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        }
    });
    let dir = std::env::temp_dir().join(format!("madify-uji-update-{}", std::process::id()));
    let n = check(&format!("{base}0"), &base).unwrap();
    assert_eq!(n.version, "9.1.0");
    let mut seen = 0;
    let f = fetch(&n, &dir, &mut |p| seen = p).unwrap();
    assert_eq!(seen, 100);
    assert_eq!(std::fs::read(&f).unwrap(), b"ISI INSTALLER");
    std::fs::remove_file(&f).unwrap();
    assert!(fetch(&check(&format!("{base}1"), &base).unwrap(), &dir, &mut |_| ()).is_err());
    assert!(!f.exists());
    assert!(check(&format!("{base}2"), &base).is_none());
    let _ = std::fs::remove_dir(&dir);
}

/// The release files were replaced after the check, and the server breaks off once: both used to end in "update failed".
#[test]
fn unduh_lagi_setelah_rilis_diganti() {
    let srv = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/", srv.local_addr().unwrap());
    let sha = |b: &[u8]| sha256(b).iter().map(|b| format!("{b:02x}")).collect::<String>();
    let json = format!(
        r#"{{"tag_name":"v9.1.0","assets":[{{"name":"LevserBrowserSetup.exe","browser_download_url":"{base}setup","digest":"sha256:{}"}}]}}"#,
        sha(b"BARU")
    );
    let old = News { version: "9.1.0".into(), url: format!("{base}setup"), sha: sha(b"LAMA") };
    std::thread::spawn(move || {
        let mut n = 0;
        for c in srv.incoming() {
            let mut c = c.unwrap();
            let mut b = [0u8; 2048];
            let got = c.read(&mut b).unwrap();
            let req = String::from_utf8_lossy(&b[..got]).into_owned();
            match req.split(' ').nth(1).unwrap() {
                "/setup" => {
                    n += 1;
                    // The first download stops halfway.
                    let body = if n == 1 { "BA" } else { "BARU" };
                    write!(c, "HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\n{body}").unwrap();
                }
                "/latest" => write!(c, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}", json.len()).unwrap(),
                _ => write!(c, "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap(),
            }
        }
    });
    let dir = std::env::temp_dir().join(format!("levser-uji-ulang-{}", std::process::id()));
    let quick = [Duration::from_millis(10); 2];
    let Msg::Ready(f) = get(&format!("{base}latest"), &base, &old, &dir, &quick, |_| ()) else { panic!("tidak terunduh") };
    assert_eq!(std::fs::read(&f).unwrap(), b"BARU");
    std::fs::remove_file(&f).unwrap();
    // GitHub does not answer: the known digest still decides, and a wrong file is never written.
    assert!(matches!(get(&format!("{base}limit"), &base, &old, &dir, &quick, |_| ()), Msg::Failed(e) if e.starts_with("SHA-256")));
    assert!(!f.exists());
    let _ = std::fs::remove_dir(&dir);
}

#[test]
fn manual_check_statuses() {
    let srv = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/", srv.local_addr().unwrap());
    let good: String = sha256(b"SETUP").iter().map(|b| format!("{b:02X}")).collect();
    let newer_json = format!(
        r#"{{"tag_name":"v9.9.9","assets":[{{"name":"LevserBrowserSetup.exe","browser_download_url":"{base}setup","digest":"sha256:{good}"}}]}}"#
    );
    let current_json = format!(
        r#"{{"tag_name":"v{}","assets":[{{"name":"LevserBrowserSetup.exe","browser_download_url":"{base}setup","digest":"sha256:{good}"}}]}}"#,
        env!("CARGO_PKG_VERSION")
    );
    std::thread::spawn(move || {
        for c in srv.incoming().take(3) {
            let mut c = c.unwrap();
            let mut b = [0u8; 2048];
            let n = c.read(&mut b).unwrap();
            let req = String::from_utf8_lossy(&b[..n]).into_owned();
            let path = req.split(' ').nth(1).unwrap_or("/");
            let (status, body) = match path {
                "/newer" => ("200 OK", newer_json.as_str()),
                "/same" => ("200 OK", current_json.as_str()),
                _ => ("500 Error", "error"),
            };
            write!(c, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        }
    });
    assert!(matches!(check_manual(&format!("{base}newer"), &base), Msg::News(n) if n.version == "9.9.9"));
    assert!(matches!(check_manual(&format!("{base}same"), &base), Msg::UpToDate(v) if v == env!("CARGO_PKG_VERSION")));
    assert!(matches!(check_manual(&format!("{base}fail"), &base), Msg::CheckFailed(_)));
}
