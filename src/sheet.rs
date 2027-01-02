//! Cards that stay on screen until they are closed: what a site costs, and the code that opens a page on a phone.
use super::*;

pub(super) enum What {
    /// The tab the numbers belong to. They are read again on every paint.
    Bill(u64),
    /// Modules of the code, row by row, and how many there are in a row.
    Phone(Vec<bool>, usize),
}

pub(super) struct Sheet {
    pub what: What,
    pub url: String,
    title: String,
    /// The left button was used.
    pub done: bool,
}

const FOOT: i32 = 66;
/// The most the code may hold: beyond this it gets too fine for a phone camera to read from a screen.
const CODE_MAX: usize = 900;

/// The code for an address, or None when the address is too long.
fn code(url: &str) -> Option<(Vec<bool>, usize)> {
    if url.len() > CODE_MAX {
        return None;
    }
    // Less spare data for long addresses, so that the squares stay large.
    let level = if url.len() > 200 { qrcode::EcLevel::L } else { qrcode::EcLevel::M };
    let q = qrcode::QrCode::with_error_correction_level(url, level).ok()?;
    let n = q.width();
    Some((q.to_colors().into_iter().map(|c| c == qrcode::Color::Dark).collect(), n))
}

impl App {
    pub(super) fn open_sheet(&mut self, phone: bool) {
        let t = &self.tabs[self.active];
        let (id, url, title) = (t.id, t.url.clone(), t.label().to_string());
        let what = if phone {
            match code(&url) {
                Some((m, n)) => What::Phone(m, n),
                None => return self.open_ask("Alamat halaman ini terlalu panjang untuk dijadikan kode.".into(), "Oke", None, false),
            }
        } else {
            What::Bill(id)
        };
        let (w, h) = if phone { (self.s(340), self.s(440 + FOOT)) } else { (self.s(440), self.s(250 + FOOT)) };
        let mut r = RECT::default();
        let _ = unsafe { GetWindowRect(self.hwnd, &mut r) };
        let p = POINT { x: (r.left + r.right - w) / 2, y: (r.top + r.bottom - h) / 2 };
        self.show_pop(Pop { kind: Kind::Sheet(Sheet { what, url, title, done: false }), sel: 1, tag: 0, w, h }, p);
    }

    pub(in crate::app) fn bill_open(&self) -> bool {
        matches!(&self.pop, Some(Pop { kind: Kind::Sheet(Sheet { what: What::Bill(_), .. }), .. }))
    }

    pub(in crate::app) fn repaint_bill(&self) {
        if self.bill_open() {
            let _ = unsafe { InvalidateRect(Some(self.menu), None, false) };
        }
    }

    pub(super) fn sheet_buttons(&self, p: &Pop) -> [RECT; 2] {
        let s = |v: i32| self.s(v);
        let w = (p.w - s(50)) / 2;
        [rect(s(20), p.h - s(56), w, s(38)), rect(s(30) + w, p.h - s(56), w, s(38))]
    }

    /// The left button: copy the card as a picture, or the address as text.
    pub(super) fn sheet_copy(&mut self) {
        let Some(Pop { kind: Kind::Sheet(sh), w, h, .. }) = &self.pop else { return };
        let done = match sh.what {
            What::Phone(..) => crate::set_clip(self.hwnd, &sh.url),
            What::Bill(_) => {
                let dc = unsafe { GetDC(Some(self.menu)) };
                let pic = Surface::new(dc, *w, *h - self.s(FOOT));
                unsafe { ReleaseDC(Some(self.menu), dc) };
                self.paint_sheet(&Canvas::new(&pic), sh, *w, pic.h);
                crate::set_clip_image(self.hwnd, &pic)
            }
        };
        if let Some(Pop { kind: Kind::Sheet(sh), .. }) = &mut self.pop {
            sh.done = done;
        }
        let _ = unsafe { InvalidateRect(Some(self.menu), None, false) };
    }

    pub(super) fn sheet_label(sh: &Sheet) -> &'static str {
        match (sh.done, &sh.what) {
            (true, _) => "Tersalin",
            (_, What::Bill(_)) => "Salin sebagai gambar",
            _ => "Salin alamat",
        }
    }

    /// Everything except the buttons, so that it can be copied as a picture too.
    pub(super) fn paint_sheet(&self, c: &Canvas, sh: &Sheet, w: i32, h: i32) {
        let s = |v: i32| self.s(v);
        let k = self.col();
        let (ga, gb) = self.grad();
        c.fill(&rect(0, 0, w, h), lerp(k.field, k.bar, 0.35));
        c.round2(&rect(-s(4), -s(6), w + s(8), s(10)), s(2), ga, gb);
        match &sh.what {
            What::Phone(m, n) => {
                c.text(tr("Kirim halaman ke HP"), &rect(s(20), s(16), w - s(40), s(28)), &self.fonts.title, k.text, CENTER);
                c.text(&sh.title, &rect(s(20), s(44), w - s(40), s(20)), &self.fonts.small, k.dim, CENTER);
                // Always black on white, with the empty edge that cameras need.
                let side = s(300);
                let one = side / (*n as i32 + 8);
                let card = rect((w - side) / 2, s(76), side, side);
                c.round(&card, s(12), 0xffff_ffff);
                let all = one * *n as i32;
                let (x0, y0) = (card.left + (side - all) / 2, card.top + (side - all) / 2);
                for (i, _) in m.iter().enumerate().filter(|m| *m.1) {
                    // The layout is mirrored for right-to-left languages, but the code must not be.
                    let x = if lang::rtl() { n - 1 - i % n } else { i % n };
                    c.fill(&rect(x0 + x as i32 * one, y0 + (i / n) as i32 * one, one, one), 0);
                }
                c.para(tr("Buka kamera HP, lalu arahkan ke kode ini. Alamatnya tidak dikirim ke server mana pun."), &rect(s(24), s(388), w - s(48), s(44)), &self.fonts.small, k.dim);
            }
            What::Bill(id) => {
                let site = crate::bill::site(&sh.url);
                let bill = crate::bill::of(&sh.url);
                // The page may have been closed or changed since.
                let ram = self.index(*id).and_then(|i| self.tabs[i].view.as_ref()).map_or(0, |v| v.memory_used());
                self.badge(c, &sh.url, site, s(22), s(24), s(40), self.icons.get(host_of(&sh.url)));
                c.text(site, &rect(s(76), s(18), w - s(96), s(30)), &self.fonts.title, k.text, LEFT);
                c.text(tr("Tagihan situs"), &rect(s(76), s(46), w - s(96), s(20)), &self.fonts.small, k.dim, LEFT);
                let gap = s(10);
                let tw = (w - s(40) - 2 * gap) / 3;
                let ram = if ram == 0 { "–".into() } else { crate::bill::size(ram) };
                let rows = [("\u{EC4A}", ram, "Memori dipakai"), ("\u{E896}", crate::bill::size(bill.bytes), "Data diterima"), ("\u{EA18}", bill.blocked.to_string(), "Pelacak diblokir")];
                for (i, (glyph, value, name)) in rows.into_iter().enumerate() {
                    let r = rect(s(20) + i as i32 * (tw + gap), s(84), tw, s(120));
                    self.card(c, &r, 0.0);
                    self.chip(c, r.left + s(12), r.top + s(28), s(32), glyph);
                    c.text(&value, &rect(r.left + s(12), r.top + s(50), tw - s(16), s(34)), &self.fonts.title, k.text, LEFT);
                    c.text(tr(name), &rect(r.left + s(12), r.top + s(84), tw - s(16), s(22)), &self.fonts.small, k.dim, LEFT);
                }
                c.logo(s(20), s(216), s(20));
                c.text(&format!("Levser Browser  ·  {}", tr("sejak Levser dibuka")), &rect(s(48), s(216), w - s(68), s(20)), &self.fonts.small, k.dim, LEFT);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn kode_untuk_hp() {
        let (m, n) = super::code("https://github.com/LevXDev/levser-browser").unwrap();
        assert_eq!(m.len(), n * n);
        // The three corner marks.
        assert!(m[0] && m[n - 1] && m[(n - 1) * n]);
        assert!(super::code(&format!("https://a.example/{}", "x".repeat(800))).is_some());
        assert!(super::code(&"x".repeat(901)).is_none());
    }
}
