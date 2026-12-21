//! Deterministic documents and write batches: everything is a function of a
//! seed, so an expected state is replayed instead of stored.
use serde_json::json;
use siftwake::{Document, Guard, Key, Mutation};
use std::collections::BTreeMap;

pub const SEED: u64 = 20261221;

pub struct Rng(u64);
impl Rng {
    pub fn new(a: u64, b: u64) -> Self {
        let mut r = Self(SEED ^ a.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ b.rotate_left(32));
        r.next();
        r
    }
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    pub fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    /// Zipf-like rank in 0..n: rank r has a weight close to 1/(r+1).
    pub fn zipf(&mut self, n: usize) -> usize {
        (((n as f64 + 1.0).powf(self.unit())) as usize - 1).min(n - 1)
    }
}

const TR: &str = "ve bir bu için ile olarak daha çok olduğu gibi sonra kadar en ne ışık IŞIK İstanbul istanbul İZMİR satınalma çalışıyor çalışma şğüöçıİ Türkiye Ankara'nın İstanbul'da büyük küçük şirket rapor bilanço yatırım öğrenci öğretmen üniversite ağaç çiçek güneş yağmur kitap kitaplarımız kalem kapı pencere yönetim müşteri sipariş fatura ödeme gümrük ihracat ithalat sözleşme bütçe gelir gider vergi muhasebe denetim üretim kalite güvenlik eğitim sağlık hastane doktor ilaç tedavi araştırma geliştirme yazılım donanım sunucu veritabanı arama dizin sorgu sonuç kullanıcı şifre oturum izin kayıt silme güncelleme ekleme yedek kurtarma onay red açık kapalı beklemede tamamlandı iptal edildi gönderildi alındı teslim depo ürün stok fiyat indirim kampanya pazarlama satış reklam";
const EN: &str = "the of and to in is report invoice customer order search index engine storage commit recovery backup server client network protocol request response error warning timeout retry cache memory thread process queue worker schedule deploy release version build test benchmark latency throughput database document record field value filter sort page cursor snapshot segment merge compact dictionary posting token word prefix suffix phrase boolean numeric range";
const UNI: &str = "naïve café Größe Straße ẞ Ελλάδα Σίσυφος Москва ёлка 東京 日本語 中文 한국어 العربية עברית 🦀 🇹🇷 ﬁnans ① Ⅷ x² ½ Çağrı s\u{327}ehir i\u{307}stanbul u\u{308}ru\u{308}n é e\u{301} DŽ ǅ İİ ıı Iİ iI";
const EXT: [&str; 8] = ["pdf", "docx", "xlsx", "txt", "log", "json", "pptx", "md"];

fn word(r: &mut Rng, list: &[&str], out: &mut String) {
    out.push_str(list[r.zipf(list.len())]);
}

/// About `bytes` bytes of text. The kind of text depends on the generator:
/// Turkish, English, Unicode, log lines, JSON, repeated words, or words that
/// occur in few documents.
pub fn text(r: &mut Rng, bytes: usize) -> String {
    let tr: Vec<&str> = TR.split(' ').collect();
    let en: Vec<&str> = EN.split(' ').collect();
    let uni: Vec<&str> = UNI.split(' ').collect();
    let kind = r.below(16);
    let mut s = String::with_capacity(bytes + 64);
    while s.len() < bytes {
        match kind {
            0..7 => {
                word(r, &tr, &mut s);
                if r.below(5) == 0 {
                    s.push_str(["lar", "ler", "ın", "da", "lık", "'nin", "sız"][r.below(7)]);
                }
                if r.below(12) == 0 {
                    // One of 200,000 mid-frequency words.
                    s.push_str(&format!(" k{:x}t", r.zipf(200_000)));
                }
                s.push_str([" ", " ", " ", " ", ", ", ". ", "\n"][r.below(7)]);
            }
            7..10 => {
                word(r, &en, &mut s);
                if r.below(12) == 0 {
                    s.push_str(&format!(" t{:x}", r.zipf(200_000)));
                }
                s.push_str([" ", " ", " ", "; ", ". "][r.below(5)]);
            }
            10 => {
                word(r, &uni, &mut s);
                s.push_str([" ", "\u{a0}", "—", "\t"][r.below(4)]);
            }
            11 | 12 => s.push_str(&format!(
                "2026-12-{:02}T{:02}:{:02}:{:02}Z {} worker-{} request_id={:016x} v={}.{}.{}.{} code={}\n",
                r.below(28) + 1,
                r.below(24),
                r.below(60),
                r.below(60),
                ["INFO", "WARN", "ERROR", "DEBUG"][r.zipf(4)],
                r.below(32),
                r.next(),
                r.below(2) * 10,
                r.below(2) * 10,
                r.below(2),
                r.below(2),
                [200, 404, 500, 503][r.zipf(4)]
            )),
            13 => s.push_str(&format!(
                "{{\"id\":{},\"ad\":\"{}\",\"tutar\":{}.{:02},\"etiket\":[\"{}\",\"{}\"]}},",
                r.below(1_000_000),
                tr[r.below(tr.len())],
                r.below(100_000),
                r.below(100),
                en[r.below(en.len())],
                tr[r.below(tr.len())]
            )),
            14 => s.push_str("tekrar tekrar aynı kelime "),
            _ => s.push_str(&format!("{:016x} ", r.next())),
        }
    }
    s
}

pub fn key(id: usize) -> Key {
    Key::new(
        "shared",
        if id % 4 == 3 { "mail" } else { "files" },
        &format!("{id:010}"),
    )
}

/// The document `id` as version `ver` of it was written.
pub fn document(id: usize, ver: u64, bytes: usize) -> Document {
    let mut r = Rng::new(id as u64 + 1, ver);
    let tr: Vec<&str> = TR.split(' ').collect();
    let title = format!(
        "D:\\Projeler\\{}\\{}_{:04}.{}",
        tr[r.zipf(tr.len())],
        tr[r.below(tr.len())],
        r.below(10_000),
        EXT[r.zipf(8)]
    );
    let mut fields = BTreeMap::from([
        ("size".into(), json!(r.below(1 << 30))),
        ("day".into(), json!(r.below(30))),
        ("kind".into(), json!(EXT[r.zipf(8)])),
        ("owner".into(), json!(format!("kisi-{}", r.below(100_000)))),
        ("archived".into(), json!(r.below(10) == 0)),
    ]);
    if r.below(20) != 0 {
        // Few enough values for ties.
        fields.insert(
            "mtime".into(),
            json!(1_700_000_000 + r.below(50_000) as i64),
        );
    }
    let text = text(&mut r, bytes);
    Document {
        key: key(id),
        title,
        text,
        fields,
        links: vec![],
    }
}

/// Mostly small, sometimes large.
pub fn mixed_bytes(id: usize, ver: u64) -> usize {
    let mut r = Rng::new(id as u64 ^ 0xabcd, ver);
    match r.below(1000) {
        0..500 => 100 + r.below(500),
        500..900 => 600 + r.below(2400),
        900..990 => 3000 + r.below(9000),
        990..999 => 65_536,
        _ => 1 << 20,
    }
}

/// Expected state after a number of batches: per ID the batch (and version)
/// that wrote it, 0 when absent.
pub struct State {
    pub seq: u64,
    pub size: usize,
    pub ver: Vec<u64>,
}
impl State {
    pub fn new(ids: usize, size: usize) -> Self {
        Self {
            seq: 0,
            size,
            ver: vec![0; ids],
        }
    }
    /// The next batch: (id, delete?, guard kind).
    pub fn next(&mut self) -> Vec<(usize, bool, Guard)> {
        self.seq += 1;
        let mut r = Rng::new(self.seq, 7);
        let n = match r.below(10) {
            0..4 => 1 + r.below(3),
            4..9 => 1 + r.below(self.size),
            _ => self.size,
        };
        let mut ops = BTreeMap::new();
        for _ in 0..n {
            let id = r.below(self.ver.len());
            let old = self.ver[id];
            let guard = match r.below(3) {
                0 if old == 0 => Guard::Missing,
                0 => Guard::Version { version: old },
                _ => Guard::Any,
            };
            ops.entry(id)
                .or_insert((old != 0 && r.below(10) < 3, guard));
        }
        for (&id, &(delete, _)) in &ops {
            self.ver[id] = if delete { 0 } else { self.seq };
        }
        ops.into_iter().map(|(id, (d, g))| (id, d, g)).collect()
    }
    pub fn replay(ids: usize, size: usize, seq: u64) -> Self {
        let mut s = Self::new(ids, size);
        while s.seq < seq {
            s.next();
        }
        s
    }
    pub fn mutations(&mut self) -> Vec<Mutation> {
        let ops = self.next();
        let seq = self.seq;
        ops.into_iter()
            .map(|(id, delete, guard)| {
                if delete {
                    Mutation::Delete {
                        key: key(id),
                        guard,
                    }
                } else {
                    Mutation::Put {
                        document: document(id, seq, mixed_bytes(id, seq)),
                        guard,
                    }
                }
            })
            .collect()
    }
    pub fn live(&self) -> impl Iterator<Item = (usize, u64)> + '_ {
        (self.ver.iter().enumerate())
            .filter(|(_, v)| **v != 0)
            .map(|(i, v)| (i, *v))
    }
}
