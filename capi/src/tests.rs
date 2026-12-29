use super::*;
#[allow(unused_imports)]
use siftwake::diag::*;
use std::{
    cell::RefCell,
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Barrier,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::Instant,
};

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let root = std::env::var_os("SW_ABI_TEST_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir().join("siftwake-capi-tests"));
        let dir = root.join(format!(
            "{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        if std::env::var_os("SW_ABI_TEST_ROOT").is_none() {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

fn open(path: &Path) -> (i32, u64) {
    let path = path.to_str().unwrap();
    let mut handle = u64::MAX;
    let status = unsafe { sw_content_open(path.as_ptr(), path.len() as u32, &mut handle) };
    (status, handle)
}

fn probe(path: &Path) -> (i32, u32) {
    let path = path.to_str().unwrap();
    let mut format = u32::MAX;
    let status = unsafe { sw_content_probe_format(path.as_ptr(), path.len() as u32, &mut format) };
    (status, format)
}

struct Handle(u64);
impl Handle {
    fn open(path: &Path) -> Self {
        let (status, handle) = open(path);
        assert_eq!(status, code::OK, "{}", session::last_error(0));
        Self(handle)
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        sw_content_close(self.0);
    }
}

fn put(h: u64, id: u64, text: &str, ticks: i64) {
    let title = b"title-marker";
    assert_eq!(
        unsafe {
            sw_content_upsert(
                h,
                id,
                title.as_ptr(),
                title.len() as u32,
                ticks,
                text.len() as u64,
                text.as_ptr(),
                text.len() as u32,
            )
        },
        code::OK,
        "{}",
        session::last_error(h)
    );
}

fn search(h: u64, q: &str, max: u32, timeout: u32) -> (i32, Vec<u64>, u32, u32) {
    search_flags(h, q, max, CONTENT_ONLY, timeout)
}

fn search_flags(h: u64, q: &str, max: u32, flags: u32, timeout: u32) -> (i32, Vec<u64>, u32, u32) {
    let mut hits = [SearchHitV1::default(); 200];
    let (mut n, mut total, mut kind) = (99, 99, 99);
    let status = unsafe {
        sw_content_search(
            h,
            q.as_ptr(),
            q.len() as u32,
            max,
            flags,
            timeout,
            hits.as_mut_ptr(),
            hits.len() as u32,
            &mut n,
            &mut total,
            &mut kind,
        )
    };
    if status != code::OK {
        return (status, vec![], total, kind);
    }
    assert!(
        hits[..n as usize]
            .iter()
            .all(|hit| hit.score == 0 && hit.position == u32::MAX)
    );
    (
        status,
        hits[..n as usize].iter().map(|hit| hit.doc_id).collect(),
        total,
        kind,
    )
}

/// `sw_content_search_with`: status, IDs and total.
fn search_with(h: u64, q: &str, options: *const SearchOptionsV1) -> (i32, Vec<u64>, u32) {
    let mut hits = [SearchHitV1::default(); 200];
    let (mut n, mut total, mut kind) = (99, 99, 99);
    let (text, len) = (q.as_ptr(), q.len() as u32);
    let buf = hits.as_mut_ptr();
    let status = unsafe {
        sw_content_search_with(
            h, text, len, options, buf, 200, &mut n, &mut total, &mut kind,
        )
    };
    let hits = hits.iter().take(n as usize);
    (status, hits.map(|hit| hit.doc_id).collect(), total)
}

type Got = (i32, (String, String), (i64, u64), (u32, u32));

/// `sw_content_get` with a buffer of `cap` bytes: status, (title, text), both
/// metadata fields, both lengths.
fn get_with(h: u64, id: u64, cap: usize) -> Got {
    // One byte more than the call may use.
    let mut buf = vec![0xEE; cap + 1];
    let (mut mtime, mut size, mut title, mut text) = (99, 99, 99, 99);
    let status = unsafe {
        sw_content_get(
            h,
            id,
            &mut mtime,
            &mut size,
            buf.as_mut_ptr(),
            cap as u32,
            &mut title,
            &mut text,
        )
    };
    assert_eq!(buf[cap], 0xEE, "wrote past the buffer");
    let mut parts = (String::new(), String::new());
    if status == code::OK {
        let (a, b) = buf[..(title + text) as usize].split_at(title as usize);
        parts = (
            String::from_utf8(a.to_vec()).unwrap(),
            String::from_utf8(b.to_vec()).unwrap(),
        );
    }
    (status, parts, (mtime, size), (title, text))
}

/// Asks for the lengths first, as a host does.
fn get(h: u64, id: u64) -> (i32, (String, String), (i64, u64)) {
    let (status, parts, fields, (title, text)) = get_with(h, id, 0);
    if status != code::BUFFER_TOO_SMALL {
        return (status, parts, fields);
    }
    let (status, parts, fields, _) = get_with(h, id, (title + text) as usize);
    (status, parts, fields)
}

fn list(h: u64) -> Vec<u64> {
    let mut n = 0;
    let result = unsafe { sw_content_list_doc_ids(h, ptr::null_mut(), 0, &mut n) };
    if result == code::OK {
        assert_eq!(n, 0);
        return vec![];
    }
    assert_eq!(result, code::BUFFER_TOO_SMALL);
    let mut ids = vec![0; n as usize];
    assert_eq!(
        unsafe { sw_content_list_doc_ids(h, ids.as_mut_ptr(), n, &mut n) },
        code::OK
    );
    assert_eq!(n as usize, ids.len());
    ids
}

/// Byte fields are absent while files are being removed in the background:
/// detailed figures are asked for again until they are there.
fn stats(h: u64, detailed: bool) -> ContentStatsV1 {
    const BYTES: u64 = 0xF << 5;
    for _ in 0..500 {
        let data = stats_once(h, detailed);
        if !detailed || data.valid_mask & BYTES == BYTES {
            return data;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the byte figures stayed absent");
}
fn stats_once(h: u64, detailed: bool) -> ContentStatsV1 {
    let mut data = ContentStatsV1 {
        struct_size: mem::size_of::<ContentStatsV1>() as u32,
        ..Default::default()
    };
    let status = if detailed {
        unsafe { sw_content_stats_detailed(h, &mut data) }
    } else {
        unsafe { sw_content_stats(h, &mut data) }
    };
    assert_eq!(status, code::OK, "{}", session::last_error(h));
    data
}

fn packet(records: &[(u64, i64, &[u8])]) -> Vec<u8> {
    let mut bytes = (records.len() as u32).to_le_bytes().to_vec();
    for (id, mtime, text) in records {
        bytes.extend(id.to_le_bytes());
        bytes.extend(mtime.to_le_bytes());
        bytes.extend((text.len() as u64).to_le_bytes());
        bytes.extend(0u32.to_le_bytes());
        bytes.extend((text.len() as u32).to_le_bytes());
        bytes.extend(*text);
    }
    bytes
}

fn upsert_batch(h: u64, bytes: &[u8]) -> (i32, u32) {
    let mut applied = u32::MAX;
    let status =
        unsafe { sw_content_upsert_batch(h, bytes.as_ptr(), bytes.len() as u32, &mut applied) };
    (status, applied)
}

#[test]
fn layouts_and_bad_arguments() {
    assert_eq!(sw_abi_version(), 11);
    assert_eq!(sw_format_version(), 3);
    assert_eq!(
        (
            mem::size_of::<SearchHitV1>(),
            mem::align_of::<SearchHitV1>()
        ),
        (16, 8)
    );
    assert_eq!(mem::offset_of!(SearchHitV1, position), 12);
    assert_eq!(mem::size_of::<ContentStatsV1>(), 104);
    assert_eq!(mem::offset_of!(ContentStatsV1, retained_bytes), 56);
    assert_eq!(mem::size_of::<SearchOptionsV1>(), 56);
    assert_eq!(mem::offset_of!(SearchOptionsV1, min_mtime), 24);
    assert_eq!(sw_content_close(0), code::INVALID_HANDLE);
    assert_eq!(sw_content_remove(u64::MAX, 5), code::INVALID_HANDLE);
    let mut h = 1;
    assert_eq!(
        unsafe { sw_content_open(ptr::null(), 1, &mut h) },
        code::INVALID_ARG
    );
    assert_eq!(h, 0);
    assert_eq!(
        unsafe { sw_content_open([255].as_ptr(), 1, &mut h) },
        code::INVALID_UTF8
    );
    let mut len = 0;
    assert_eq!(
        unsafe { sw_content_last_error(0, ptr::null_mut(), 0, &mut len) },
        code::BUFFER_TOO_SMALL
    );
    let mut text = vec![0; len as usize];
    assert_eq!(
        unsafe { sw_content_last_error(0, text.as_mut_ptr(), len, &mut len) },
        code::OK
    );
    assert_eq!(str::from_utf8(&text).unwrap(), "invalid UTF-8");
    assert_eq!(
        unsafe { sw_engine_version(ptr::null_mut(), 0, &mut len) },
        code::BUFFER_TOO_SMALL
    );
    assert_eq!(len as usize, siftwake::VERSION.len());
}

#[test]
fn search_flags_select_matching_and_mtime_order() {
    let dir = Temp::new();
    let h = Handle::open(&dir.0);
    put(h.0, 1, "Kitaplarımızdan biri", 30);
    put(h.0, 2, "kitap okuyan", 10);
    put(h.0, 3, "ankitap ve İstanbul", 20);
    put(h.0, 4, "Ankara'nın kitabı", 20);
    let ids = |q: &str, flags: u32| search_flags(h.0, q, 0, flags, 0).1;
    // The occurrence that starts a word overlaps one that does not.
    put(h.0, 5, "surum 10.0.0", 5);
    assert_eq!(ids("0.0", MATCH_PREFIX), vec![5]);
    assert_eq!(ids("0.0", MATCH_WORD), vec![5]);
    assert_eq!(ids("0.0", MATCH_WORD | ORDER_MTIME_DESC), vec![5]);
    assert_eq!(ids("kitap", 0), vec![1, 2, 3]);
    assert_eq!(ids("kitap", MATCH_PREFIX), vec![1, 2]);
    assert_eq!(ids("kitap", MATCH_WORD), vec![2]);
    assert_eq!(ids("ankara", MATCH_WORD), vec![4]);
    assert_eq!(ids("istanbul", MATCH_WORD), vec![3]);
    assert_eq!(ids("kitap", ORDER_MTIME_DESC), vec![1, 3, 2]);
    assert_eq!(ids("kitap", ORDER_MTIME_ASC), vec![2, 3, 1]);
    assert_eq!(ids("an", MATCH_PREFIX | ORDER_MTIME_DESC), vec![3, 4]);
    assert_eq!(ids("ki", MATCH_PREFIX | ORDER_MTIME_ASC), vec![2, 4, 1]);
    // Word and prefix terms need no three characters; substring terms do.
    assert_eq!(search_flags(h.0, "ki", 0, MATCH_PREFIX, 0).0, code::OK);
    assert_eq!(search_flags(h.0, "ve", 0, MATCH_WORD, 0).1, vec![3]);
    assert_eq!(search_flags(h.0, "ki", 0, 0, 0).0, code::TERM_TOO_SHORT);
    for bad in [
        MATCH_PREFIX | MATCH_WORD,
        ORDER_MTIME_DESC | ORDER_MTIME_ASC,
        ORDER_RELEVANCE | ORDER_MTIME_DESC,
        1 << 6,
        1 << 31,
    ] {
        assert_eq!(
            search_flags(h.0, "kitap", 0, bad, 0).0,
            code::INVALID_ARG,
            "{bad}"
        );
    }
    // The same answers after merge and maintenance, and after a reopen.
    assert_eq!(sw_content_flush(h.0), code::OK);
    let mut state = 0;
    for _ in 0..50 {
        assert_eq!(unsafe { sw_content_tick(h.0, 50, &mut state) }, code::OK);
        if state == 0 {
            break;
        }
    }
    assert_eq!(ids("kitap", MATCH_PREFIX | ORDER_MTIME_DESC), vec![1, 2]);
    assert_eq!(ids("kitap", ORDER_MTIME_DESC), vec![1, 3, 2]);
    drop(h);
    let h = Handle::open(&dir.0);
    let ids = |q: &str, flags: u32| search_flags(h.0, q, 0, flags, 0).1;
    assert_eq!(ids("kitap", MATCH_WORD | ORDER_MTIME_ASC), vec![2]);
    assert_eq!(ids("kitap", ORDER_MTIME_ASC), vec![2, 3, 1]);
}

#[test]
fn searches_filter_by_mtime_and_size() {
    let dir = Temp::new();
    let mut h = Handle::open(&dir.0);
    let upsert = |id: u64, mtime: i64, size: u64| {
        let text = "kitap";
        let (at, len) = (text.as_ptr(), text.len() as u32);
        let status = unsafe { sw_content_upsert(h.0, id, at, 0, mtime, size, at, len) };
        assert_eq!(status, code::OK);
    };
    upsert(1, i64::MIN, 0);
    upsert(2, -5, 1);
    upsert(3, 0, 1000);
    upsert(4, 7, i64::MAX as u64);
    upsert(5, i64::MAX, u64::MAX);
    let none = SearchOptionsV1 {
        struct_size: mem::size_of::<SearchOptionsV1>() as u32,
        ..Default::default()
    };
    let mtime = |min_mtime, max_mtime| SearchOptionsV1 {
        filters: FILTER_MTIME,
        min_mtime,
        max_mtime,
        ..none
    };
    let size = |min_size, max_size| SearchOptionsV1 {
        filters: FILTER_SIZE,
        min_size,
        max_size,
        ..none
    };
    for round in 0..3 {
        let ids = |options: SearchOptionsV1| {
            let (status, ids, total) = search_with(h.0, "kitap", &options);
            assert_eq!((status, total as usize), (code::OK, ids.len()), "{round}");
            ids
        };
        assert_eq!(search_with(h.0, "kitap", ptr::null()).1, [1, 2, 3, 4, 5]);
        assert_eq!(ids(none), [1, 2, 3, 4, 5]);
        assert_eq!(ids(mtime(i64::MIN, i64::MAX)), [1, 2, 3, 4, 5]);
        assert_eq!(ids(mtime(i64::MIN, -5)), [1, 2]);
        assert_eq!(ids(mtime(-5, 7)), [2, 3, 4]);
        assert_eq!(ids(mtime(0, 0)), [3]);
        assert!(ids(mtime(8, 9)).is_empty());
        assert_eq!(ids(size(0, 0)), [1]);
        assert_eq!(ids(size(1, 1000)), [2, 3]);
        assert_eq!(ids(size(1000, u64::MAX)), [3, 4]);
        for (flags, want) in [(ORDER_MTIME_DESC, [4, 3]), (ORDER_RELEVANCE, [3, 4])] {
            let both = SearchOptionsV1 {
                flags: flags | MATCH_WORD,
                filters: FILTER_MTIME | FILTER_SIZE,
                min_mtime: -5,
                max_mtime: 7,
                ..size(2, u64::MAX)
            };
            assert_eq!(ids(both), want);
            assert_eq!(ids(SearchOptionsV1 { max: 2, ..both }), want);
        }
        match round {
            0 => {
                assert_eq!(sw_content_flush(h.0), code::OK);
                tick_to_idle(h.0);
            }
            1 => {
                sw_content_close(h.0);
                h = Handle::open(&dir.0);
            }
            _ => {}
        }
    }
    let bad = [
        mtime(1, 0),
        size(1, 0),
        size(1 << 63, u64::MAX),
        SearchOptionsV1 {
            filters: 1 << 2,
            ..none
        },
        SearchOptionsV1 {
            reserved: 1,
            ..none
        },
        SearchOptionsV1 { max: 201, ..none },
        SearchOptionsV1 {
            flags: 1 << 31,
            ..none
        },
    ];
    for options in bad {
        assert_eq!(search_with(h.0, "kitap", &options).0, code::INVALID_ARG);
    }
    let small = SearchOptionsV1 {
        struct_size: none.struct_size - 1,
        ..none
    };
    let status = search_with(h.0, "kitap", &small).0;
    assert_eq!(status, code::BUFFER_TOO_SMALL);
    // Without its bit a filter's fields are not read.
    let unused = SearchOptionsV1 {
        filters: 0,
        ..mtime(1, 0)
    };
    assert_eq!(search_with(h.0, "kitap", &unused).1.len(), 5);
}

#[test]
fn atomic_batches_capped_search_and_stats() {
    let dir = Temp::new();
    let h = Handle::open(&dir.0);
    assert_eq!(open(&dir.0), (code::LOCKED, 0));
    let mut tick = 42;
    assert_eq!(unsafe { sw_content_tick(h.0, 0, &mut tick) }, code::OK);
    assert_eq!(tick, 0);
    put(h.0, 0, "Özgün ŞARTNAME IŞIK", i64::MIN);
    assert_eq!(
        search(h.0, "sartname ısık", 0, 0),
        (code::OK, vec![0], 1, 0)
    );
    assert_eq!(search(h.0, "title-marker", 0, 0).1, Vec::<u64>::new());
    assert_eq!(search(h.0, "ış", 0, 0).0, code::TERM_TOO_SHORT);
    assert_eq!(search(h.0, "  ", 0, 0).0, code::INVALID_ARG);
    assert_eq!(search(h.0, "ışık", 201, 0).0, code::INVALID_ARG);
    let mut outputs = [0u32; 3];
    let [count, total, kind] = &mut outputs;
    assert_eq!(
        unsafe {
            sw_content_search(
                h.0,
                b"test".as_ptr(),
                4,
                0,
                0,
                0,
                ptr::null_mut(),
                0,
                count,
                total,
                kind,
            )
        },
        code::BUFFER_TOO_SMALL
    );
    assert_eq!(outputs, [50, 0, 0]);
    let seq = stats(h.0, false).sequence;
    assert_eq!(
        upsert_batch(h.0, &packet(&[(7, 0, b"valid"), (8, 0, &[255])])),
        (code::INVALID_UTF8, 0)
    );
    assert_eq!(
        upsert_batch(h.0, &packet(&[(7, 0, b"valid"), (7, 0, b"duplicate")])).1,
        0
    );
    let mut trailing = packet(&[(7, 0, b"valid")]);
    trailing.push(0);
    assert_eq!(upsert_batch(h.0, &trailing), (code::INVALID_ARG, 0));
    let oversized = vec![b'x'; batch::MAX_ENTRY_BYTES + 1];
    assert_eq!(
        upsert_batch(h.0, &packet(&[(7, 0, b"valid"), (8, 0, &oversized)])),
        (code::LIMIT_EXCEEDED, 0)
    );
    assert!(session::last_error(h.0).contains("record 1"));
    assert_eq!(stats(h.0, false).sequence, seq);
    assert_eq!(list(h.0), vec![0]);
    let entries: Vec<_> = (1..=205)
        .map(|id| (id, -1, &b"common marker"[..]))
        .collect();
    for group in entries.chunks(50) {
        assert_eq!(
            upsert_batch(h.0, &packet(group)),
            (code::OK, group.len() as u32)
        );
    }
    assert_eq!(
        search(h.0, "marker", 0, 0),
        (code::OK, (1..=50).collect(), 50, 1)
    );
    assert_eq!(
        search(h.0, "marker", 200, 0),
        (code::OK, (1..=200).collect(), 200, 1)
    );
    assert_eq!(list(h.0), (0..=205).collect::<Vec<_>>());
    let (mut ticks, mut size) = (0, 0);
    assert_eq!(
        unsafe { sw_content_doc_stat(h.0, 0, &mut ticks, &mut size) },
        code::OK
    );
    assert_eq!(
        (ticks, size),
        (i64::MIN, "Özgün ŞARTNAME IŞIK".len() as u64)
    );
    assert_eq!(
        unsafe { sw_content_doc_stat(h.0, u64::MAX, &mut ticks, &mut size) },
        code::NOT_FOUND
    );
    assert_eq!(sw_content_remove(h.0, u64::MAX), code::OK);
    assert_eq!(sw_content_flush(h.0), code::OK);
    let cheap = stats(h.0, false);
    assert_eq!(cheap.valid_mask, 0x1E1F);
    assert_eq!(cheap.damaged_index_runs, 0);
    let detailed = stats(h.0, true);
    assert_eq!(detailed.valid_mask & 1 << 6, 1 << 6);
    assert!(detailed.live_payload_bytes > 0);
    assert_eq!(detailed.document_count, 206);
    assert_eq!(sw_content_close(h.0), code::OK);
    assert_eq!(sw_content_close(h.0), code::INVALID_HANDLE);
    let reopened = Handle::open(&dir.0);
    assert_eq!(stats(reopened.0, false).document_count, 206);
}

fn engine(h: u64, work: impl FnOnce(&mut siftwake::Database) -> siftwake::Result<()>) {
    let result = session::call(h, |session, resources| {
        session.write(resources, |db| Ok(work(db)?))
    });
    assert_eq!(result, code::OK, "{}", session::last_error(h));
}

#[test]
fn large_batch_text_is_committed_from_the_packet() {
    let dir = Temp::new();
    let h = Handle::open(&dir.0);
    // Above the engine's 256 KiB compression range: staged from the packet.
    let large = format!(
        "{} zebrakelime son",
        "İstanbul ğüşıöç kitapları ".repeat(40_000)
    );
    let mut bad = large.clone().into_bytes();
    bad.push(0xff);
    assert_eq!(
        upsert_batch(h.0, &packet(&[(1, 5, b"kisa"), (2, 6, &bad)])).0,
        code::INVALID_UTF8
    );
    assert_eq!(stats(h.0, false).document_count, 0);
    assert_eq!(
        upsert_batch(h.0, &packet(&[(1, 5, b"kisa"), (2, 6, large.as_bytes())])),
        (code::OK, 2)
    );
    assert_eq!(
        search_flags(h.0, "zebrakelime", 0, MATCH_WORD, 0).1,
        vec![2]
    );
    let check = |h: u64| {
        engine(h, |db| {
            let got = db.get(&key(2))?.unwrap();
            assert_eq!(got.document.text, large);
            assert_eq!(got.document.fields["mtime"], 6);
            Ok(())
        })
    };
    check(h.0);
    // doc_stat reads the fields only.
    let mut stat = (0, 0);
    assert_eq!(
        unsafe { sw_content_doc_stat(h.0, 2, &mut stat.0, &mut stat.1) },
        code::OK
    );
    assert_eq!(stat, (6, large.len() as u64));
    drop(h);
    let h = Handle::open(&dir.0);
    check(h.0);
    assert_eq!(
        search_flags(h.0, "zebrakelime", 0, MATCH_WORD, 0).1,
        vec![2]
    );
}

/// A batch of more records than one engine run (10,000) is one commit, words
/// of its own in each record; a bad record at its end leaves nothing of it.
#[test]
fn a_batch_takes_more_records_than_a_run() {
    let dir = Temp::new();
    let h = Handle::open(&dir.0);
    let texts: Vec<String> = (0..25_000)
        .map(|n| format!("kendi{n} {}", "ortak kelimeler burada ".repeat(45)))
        .collect();
    let mut records: Vec<_> = (texts.iter().enumerate())
        .map(|(n, text)| (n as u64 + 1, n as i64, text.as_bytes()))
        .collect();
    records.push((1, 0, b"ayni kimlik"));
    assert_ne!(upsert_batch(h.0, &packet(&records)).0, code::OK);
    assert_eq!(stats(h.0, false).document_count, 0);
    records.pop();
    assert_eq!(upsert_batch(h.0, &packet(&records)), (code::OK, 25_000));
    drop(h);
    let h = Handle::open(&dir.0);
    assert_eq!(stats(h.0, false).document_count, 25_000);
    for n in [0, 8_500, 9_999, 10_000, 24_999] {
        let word = format!("kendi{n}");
        assert_eq!(
            search_flags(h.0, &word, 0, MATCH_WORD, 0).1,
            vec![n as u64 + 1]
        );
    }
}

/// Text of pseudo-words: compresses, unlike noise, but not to nothing.
fn varied_text(id: u64, words: usize) -> String {
    const SYLLABLES: [&str; 16] = [
        "ka", "le", "mi", "şo", "ru", "ten", "ız", "ar", "bü", "ğe", "lan", "do", "çi", "ve",
        "sun", "nak",
    ];
    let mut state = 0x9e37_79b9_7f4a_7c15u64 ^ id.wrapping_mul(0x2545_f491_4f6c_dd1d);
    let mut out = format!("belge{id} ");
    for _ in 0..words {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        for k in 0..2 + state % 3 {
            out.push_str(SYLLABLES[((state >> (8 * k)) % 16) as usize]);
        }
        out.push(' ');
    }
    out
}

/// `tick` maintenance merges the commits into runs with a payload
/// dictionary (FDBLOG07); every read through the ABI returns the text.
#[test]
fn tick_writes_runs_with_a_payload_dictionary() {
    let dir = Temp::new();
    let h = Handle::open(&dir.0);
    let texts: Vec<String> = (0..4000).map(|id| varied_text(id, 400)).collect();
    for first in (0..4000).step_by(500) {
        let records: Vec<_> = (first..first + 500)
            .map(|id| (id as u64, id as i64, texts[id].as_bytes()))
            .collect();
        assert_eq!(upsert_batch(h.0, &packet(&records)), (code::OK, 500));
    }
    // Ticks return at once while a background merge runs: tick until idle.
    let started = std::time::Instant::now();
    let mut state = 1;
    while state != 0 {
        assert!(started.elapsed().as_secs() < 300, "maintenance never idle");
        assert_eq!(unsafe { sw_content_tick(h.0, 50, &mut state) }, code::OK);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let heads: Vec<[u8; 8]> = std::fs::read_dir(&dir.0)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            let name = p.file_name().unwrap().to_string_lossy();
            name.starts_with("run-") && name.ends_with(".fdb")
        })
        .map(|p| std::fs::read(p).unwrap()[..8].try_into().unwrap())
        .collect();
    assert!(heads.iter().any(|h| h == b"FDBLOG07"), "{heads:?}");
    // Probed while the session holds the folder open.
    assert_eq!(probe(&dir.0), (code::OK, 3));
    let check = |h: u64| {
        engine(h, |db| {
            for id in (0..4000).step_by(37) {
                let got = db.get(&key(id as u64))?.unwrap();
                assert_eq!(got.document.text, texts[id]);
            }
            Ok(())
        });
        assert_eq!(search_flags(h, "belge1234", 0, MATCH_WORD, 0).1, vec![1234]);
        let mut stat = (0, 0);
        assert_eq!(
            unsafe { sw_content_doc_stat(h, 77, &mut stat.0, &mut stat.1) },
            code::OK
        );
        assert_eq!(stat, (77, texts[77].len() as u64));
    };
    check(h.0);
    drop(h);
    let h = Handle::open(&dir.0);
    check(h.0);
}

#[test]
fn probe_format_reports_folders_and_refuses_newer_formats() {
    let dir = Temp::new();
    let mut format = 7;
    assert_eq!(
        unsafe { sw_content_probe_format(ptr::null(), 1, &mut format) },
        code::INVALID_ARG
    );
    assert_eq!(format, 0);
    assert_eq!(
        unsafe { sw_content_probe_format([255].as_ptr(), 1, &mut format) },
        code::INVALID_UTF8
    );
    assert_eq!(
        unsafe { sw_content_probe_format(b"x".as_ptr(), 1, ptr::null_mut()) },
        code::INVALID_ARG
    );
    assert_eq!(probe(&dir.0.join("missing")), (code::NOT_FOUND, 0));
    assert_eq!(probe(&dir.0), (code::OK, 0));

    let h = Handle::open(&dir.0);
    put(h.0, 1, "alpha beta", 1);
    assert_eq!(sw_content_flush(h.0), code::OK);
    assert_eq!(probe(&dir.0), (code::OK, 3));
    drop(h);
    assert_eq!(probe(&dir.0), (code::OK, 3));

    // A manifest a later release wrote: refused by the probe and by open,
    // with its own status and no change to the folder.
    let ready = fs::read_dir(&dir.0)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "ready"))
        .max()
        .unwrap();
    let mut bytes = fs::read(&ready).unwrap();
    bytes[..8].copy_from_slice(b"FDBMAN04");
    fs::write(&ready, &bytes).unwrap();
    let snapshot = |dir: &Path| {
        let mut all: Vec<(PathBuf, Vec<u8>)> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.file_name().unwrap() != "LOCK")
            .map(|p| (p.clone(), fs::read(&p).unwrap()))
            .collect();
        all.sort();
        all
    };
    let before = snapshot(&dir.0);
    assert_eq!(probe(&dir.0), (code::FORMAT_TOO_NEW, 0));
    assert!(
        session::last_error(0).contains("newer"),
        "{}",
        session::last_error(0)
    );
    let (status, handle) = open(&dir.0);
    assert_eq!((status, handle), (code::FORMAT_TOO_NEW, 0));
    assert!(
        session::last_error(0).contains("newer"),
        "{}",
        session::last_error(0)
    );
    assert_eq!(snapshot(&dir.0), before);
}

/// A power loss during the first open leaves parts of the empty log, the
/// first publication and the marker. The host can open the folder again; a
/// marker of something else still asks for a rebuild.
#[test]
fn a_first_open_cut_short_opens_again() {
    const MARKER: &str = "siftwake-content-v1.profile";
    let whole = Temp::new();
    drop(Handle::open(&whole.0));
    let marker = fs::read(whole.0.join(MARKER)).unwrap();
    let zeros = vec![0; marker.len()];
    for torn in [&[][..], &marker[..5], &zeros] {
        let dir = Temp::new();
        drop(Handle::open(&dir.0));
        fs::write(dir.0.join(MARKER), torn).unwrap();
        let h = Handle::open(&dir.0);
        put(h.0, 1, "alpha", 0);
        drop(h);
        assert_eq!(fs::read(dir.0.join(MARKER)).unwrap(), marker);
        assert_eq!(search(Handle::open(&dir.0).0, "alpha", 0, 0).1, vec![1]);
        // With documents the marker was synced long ago: damage.
        fs::write(dir.0.join(MARKER), torn).unwrap();
        assert_eq!(open(&dir.0).0, code::REBUILD_REQUIRED);
    }
    let dir = Temp::new();
    drop(Handle::open(&dir.0));
    fs::write(dir.0.join(MARKER), b"other").unwrap();
    assert_eq!(open(&dir.0).0, code::REBUILD_REQUIRED);

    let dir = Temp::new();
    fs::create_dir_all(&dir.0).unwrap();
    fs::write(dir.0.join("generation-0000000000000001.fdb"), [0; 45]).unwrap();
    let h = Handle::open(&dir.0);
    put(h.0, 1, "alpha", 0);
    assert_eq!(search(h.0, "alpha", 0, 0).1, vec![1]);
}

#[test]
fn panic_poison_and_corrupt_profile_or_source() {
    let dir = Temp::new();
    let h = Handle::open(&dir.0);
    BEFORE_SEARCH.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(|| panic!("injected ABI panic")));
    });
    assert_eq!(search(h.0, "witness", 0, 0).0, code::PANIC);
    assert_eq!(sw_content_remove(h.0, 1), code::POISONED);
    assert_eq!(sw_content_close(h.0), code::OK);
    let h = Handle::open(&dir.0);
    put(h.0, 1, "corruption witness", 0);
    assert_eq!(sw_content_flush(h.0), code::OK);
    assert_eq!(sw_content_close(h.0), code::OK);
    let source = fs::read_dir(&dir.0)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| {
            p.file_name().unwrap().to_string_lossy().starts_with("run-")
                && p.extension().is_some_and(|e| e == "fdb")
        })
        .unwrap();
    let mut bytes = fs::read(&source).unwrap();
    let mid = bytes.len() / 2;
    bytes[mid] ^= 1;
    fs::write(&source, bytes).unwrap();
    assert_eq!(open(&dir.0), (code::REBUILD_REQUIRED, 0));
    let unrelated = Temp::new();
    {
        let mut db = siftwake::Database::open(&unrelated.0).unwrap();
        db.commit_borrowed([Ok(batch::put(9, 0, 0, "", "old profile"))])
            .unwrap();
    }
    assert_eq!(open(&unrelated.0), (code::REBUILD_REQUIRED, 0));

    let runtime = Temp::new();
    let h = Handle::open(&runtime.0);
    assert_eq!(
        session::call(h.0, |_, _| Err(
            Error::Corrupt("runtime witness".into()).into()
        )),
        code::REBUILD_REQUIRED
    );
    assert_eq!(search(h.0, "witness", 0, 0).0, code::POISONED);
}

thread_local! {
    static BEFORE_SEARCH: RefCell<Option<Box<dyn FnOnce()>>> = RefCell::new(None);
}
pub(super) fn before_search() {
    if let Some(hook) = BEFORE_SEARCH.with(|hook| hook.borrow_mut().take()) {
        hook();
    }
}

#[test]
fn timeout_and_concurrent_close_discard_search_results() {
    let dir = Temp::new();
    let h = Handle::open(&dir.0);
    put(h.0, 1, "marker", 0);
    BEFORE_SEARCH.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(|| thread::sleep(Duration::from_millis(15))))
    });
    assert_eq!(search(h.0, "marker", 0, 1), (code::CANCELLED, vec![], 0, 0));
    assert_eq!(search(h.0, "marker", 0, 0).1, vec![1]);
    let start = Arc::new(Barrier::new(2));
    let release = Arc::new(Barrier::new(2));
    let id = h.0;
    thread::scope(|pool| {
        let reader = pool.spawn(|| {
            let start = start.clone();
            let release = release.clone();
            BEFORE_SEARCH.with(|hook| {
                *hook.borrow_mut() = Some(Box::new(move || {
                    start.wait();
                    release.wait();
                }))
            });
            search(id, "marker", 0, 0)
        });
        start.wait();
        let close = pool.spawn(|| sw_content_close(id));
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut removed = false;
        while Instant::now() < deadline {
            if session::call(id, |_, _| Ok(())) != code::OK {
                removed = true;
                break;
            }
            thread::yield_now();
        }
        release.wait();
        assert!(removed);
        assert_eq!(reader.join().unwrap(), (code::CANCELLED, vec![], 0, 0));
        assert_eq!(close.join().unwrap(), code::OK);
    });
    assert_eq!(search(h.0, "marker", 0, 0).0, code::INVALID_HANDLE);
}

#[test]
fn concurrent_reader_sees_whole_abi_batch() {
    let dir = Temp::new();
    let h = Handle::open(&dir.0);
    let done = AtomicBool::new(false);
    thread::scope(|pool| {
        let worker = pool.spawn(|| {
            let mut reads = 0;
            while !done.load(Ordering::Acquire) || reads == 0 {
                let (status, ids, _, _) = search(h.0, "together", 0, 0);
                assert_eq!(status, code::OK);
                assert!(ids.is_empty() || ids == [1, 2]);
                reads += 1;
            }
        });
        for n in 0..24 {
            let text = if n % 2 == 0 {
                &b"together"[..]
            } else {
                &b"separate"[..]
            };
            let (code, applied) = upsert_batch(h.0, &packet(&[(1, n, text), (2, n, text)]));
            if code != code::OK || applied != 2 {
                done.store(true, Ordering::Release);
                panic!("batch error {code} {applied}");
            }
        }
        done.store(true, Ordering::Release);
        worker.join().unwrap();
    });
}

type Model = BTreeMap<u64, (i64, &'static str)>;

/// Whether `text` (ASCII in these tests) matches every term of `q`.
fn model_matches(text: &str, q: &str, flags: u32) -> bool {
    let words = || {
        text.split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| !w.is_empty())
    };
    q.split_whitespace().all(|term| {
        if flags & MATCH_PREFIX != 0 {
            words().any(|w| w.starts_with(term))
        } else if flags & MATCH_WORD != 0 {
            words().any(|w| w == term)
        } else {
            text.contains(term)
        }
    })
}

fn oracle(h: u64, model: &Model) {
    assert_eq!(list(h), model.keys().copied().collect::<Vec<_>>());
    for matching in [0, MATCH_PREFIX, MATCH_WORD] {
        for q in [
            "alpha",
            "bravo",
            "alpha bravo",
            "mark",
            "arker",
            "marker",
            "missing",
        ] {
            let mut found: Vec<(u64, i64)> = model
                .iter()
                .filter(|(_, (_, text))| model_matches(text, q, matching))
                .map(|(&id, &(mtime, _))| (id, mtime))
                .collect();
            let n = found.len() as u32;
            let ids = |found: &[(u64, i64)]| found.iter().map(|&(id, _)| id).collect::<Vec<_>>();
            let context = format!("{q:?} flags {matching}");
            assert_eq!(
                search_flags(h, q, 200, matching, 0),
                (code::OK, ids(&found), n, 0),
                "{context}"
            );
            // Newest first, ties by document ID.
            found.sort_by_key(|&(id, mtime)| (std::cmp::Reverse(mtime), id));
            let (status, got, total, _) = search_flags(h, q, 200, matching | ORDER_MTIME_DESC, 0);
            assert_eq!(
                (status, got, total),
                (code::OK, ids(&found), n),
                "{context} desc"
            );
            let (status, got, _, _) = search_flags(h, q, 3, matching | ORDER_MTIME_DESC, 0);
            assert_eq!(
                (status, got),
                (code::OK, ids(&found[..found.len().min(3)])),
                "{context} desc 3"
            );
            found.sort_by_key(|&(id, mtime)| (mtime, id));
            let (status, got, total, _) = search_flags(h, q, 200, matching | ORDER_MTIME_ASC, 0);
            assert_eq!(
                (status, got, total),
                (code::OK, ids(&found), n),
                "{context} asc"
            );
            let options = SearchOptionsV1 {
                struct_size: mem::size_of::<SearchOptionsV1>() as u32,
                flags: matching | ORDER_MTIME_ASC,
                max: 200,
                filters: FILTER_MTIME | FILTER_SIZE,
                min_mtime: -20,
                max_mtime: 30,
                min_size: 13,
                max_size: 14,
                ..Default::default()
            };
            found.retain(|&(id, mtime)| {
                (-20..=30).contains(&mtime) && (13..=14).contains(&model[&id].1.len())
            });
            assert_eq!(
                search_with(h, q, &options),
                (code::OK, ids(&found), found.len() as u32),
                "{context} filtered"
            );
        }
    }
    for (&id, &(expected_mtime, expected_text)) in model {
        let (mut mtime, mut size) = (0, 0);
        assert_eq!(
            unsafe { sw_content_doc_stat(h, id, &mut mtime, &mut size) },
            code::OK
        );
        assert_eq!((mtime, size), (expected_mtime, expected_text.len() as u64));
        let (status, (_, text), fields) = get(h, id);
        assert_eq!((status, text.as_str()), (code::OK, expected_text));
        assert_eq!(fields, (mtime, size));
    }
}

#[test]
fn documents_are_read_back_as_written() {
    let dir = Temp::new();
    let (status, handle) = open_with(&dir.0, OPEN_STORE_TITLES);
    assert_eq!(status, code::OK);
    let h = Handle(handle);
    // Folding and compression must not show; the last is above the engine's
    // 256 KiB range for documents handled in pieces.
    let texts = [
        String::new(),
        "x".into(),
        "İSTANBUL Iğdır\r\n\0 \u{1F4DA} e\u{301}".into(),
        "tekrar ".repeat(500),
        "İstanbul ğüşıöç kitapları ".repeat(40_000),
    ];
    for (id, text) in texts.iter().enumerate() {
        put(h.0, id as u64, text, -(id as i64));
    }
    let check = |h: u64| {
        for (id, text) in texts.iter().enumerate() {
            let (status, (title, got), fields) = get(h, id as u64);
            assert_eq!((status, title.as_str()), (code::OK, "title-marker"));
            assert!(got == *text, "text {id} differs");
            assert_eq!(fields, (-(id as i64), text.len() as u64));
        }
    };
    check(h.0);
    let need = "title-marker".len() + texts[2].len();
    let lengths = (12, texts[2].len() as u32);
    let short = get_with(h.0, 2, need - 1);
    assert_eq!(short.0, code::BUFFER_TOO_SMALL);
    assert_eq!((short.2, short.3), ((0, 0), lengths));
    let exact = get_with(h.0, 2, need);
    assert_eq!((exact.0, exact.3), (code::OK, lengths));
    assert_eq!(get_with(h.0, 2, need + 100).1.1, texts[2]);

    let missing = get_with(h.0, 77, 10);
    assert_eq!(
        (missing.0, missing.2, missing.3),
        (code::NOT_FOUND, (0, 0), (0, 0))
    );
    assert_eq!(get(u64::MAX, 1).0, code::INVALID_HANDLE);
    let (mut a, mut b, mut c) = (0, 0, 0);
    let null = unsafe {
        sw_content_get(
            h.0,
            1,
            &mut a,
            &mut b,
            ptr::null_mut(),
            5,
            &mut c,
            ptr::null_mut(),
        )
    };
    assert_eq!(null, code::INVALID_ARG);

    assert_eq!(sw_content_flush(h.0), code::OK);
    check(h.0);
    tick_to_idle(h.0);
    check(h.0);
    drop(h);
    // Without the flag a title is not stored: both lengths may then be zero.
    let h = Handle::open(&dir.0);
    check(h.0);
    put(h.0, 0, "", 5);
    let empty = get_with(h.0, 0, 0);
    assert_eq!((empty.0, empty.2, empty.3), (code::OK, (5, 0), (0, 0)));
    assert_eq!(sw_content_remove(h.0, 1), code::OK);
    assert_eq!(get(h.0, 1).0, code::NOT_FOUND);
}

#[test]
fn random_abi_batches_match_model() {
    const TEXTS: [&str; 3] = ["alpha marker", "bravo markers", "alphabet bravo"];
    for seed in 1..=16 {
        let dir = Temp::new();
        let h = Handle::open(&dir.0);
        if seed % 2 == 0 {
            engine(h.0, |db| db.set_streamed_wal_layer(false));
        }
        let mut model = Model::new();
        let mut state = seed;
        for i in 0..64 {
            let mut random = || {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                state
            };
            let id = random() % 32;
            let other = (id + 1) % 32;
            match random() % 4 {
                0 => {
                    assert_eq!(sw_content_remove(h.0, id), code::OK);
                    model.remove(&id);
                }
                1 => {
                    let ids = [id, other];
                    assert_eq!(
                        unsafe { sw_content_remove_batch(h.0, ids.as_ptr(), 2) },
                        code::OK
                    );
                    for id in ids {
                        model.remove(&id);
                    }
                }
                _ => {
                    let a = TEXTS[(random() % 3) as usize];
                    let b = TEXTS[(random() % 3) as usize];
                    assert_eq!(
                        upsert_batch(
                            h.0,
                            &packet(&[(id, i, a.as_bytes()), (other, -i, b.as_bytes())])
                        ),
                        (code::OK, 2)
                    );
                    model.insert(id, (i, a));
                    model.insert(other, (-i, b));
                }
            }
            if i % 8 == 0 {
                let mut state = 0;
                assert_eq!(unsafe { sw_content_tick(h.0, 5, &mut state) }, code::OK);
            }
            oracle(h.0, &model);
        }
        oracle(h.0, &model);
        assert_eq!(sw_content_close(h.0), code::OK);
        let reopen = Handle::open(&dir.0);
        oracle(reopen.0, &model);
    }
}

#[test]
fn abi_model_after_prefix_merge_revision_and_gc() {
    let dir = Temp::new();
    let h = Handle::open(&dir.0);
    let mut model = Model::new();
    engine(h.0, |db| {
        db.set_revision_reclamation(false);
        db.set_streamed_wal_layer(true)
    });
    for id in 0..8 {
        put(h.0, id, "alpha", 1);
        model.insert(id, (1, "alpha"));
    }
    let old = stats(h.0, false);
    assert_eq!(old.run_count, 0);
    let mut state = 0;
    assert_eq!(unsafe { sw_content_tick(h.0, 0, &mut state) }, code::OK);
    assert_eq!(state, 2);
    assert_eq!(unsafe { sw_content_tick(h.0, 5, &mut state) }, code::OK);
    engine(h.0, |db| {
        db.wait_for_compaction()?;
        db.set_streamed_wal_layer(false)
    });
    assert_eq!(stats(h.0, false).run_count, 1);
    assert!(stats(h.0, false).generation > old.generation);
    oracle(h.0, &model);

    let second: Vec<_> = (8..16).map(|id| (id, 1, &b"alpha"[..])).collect();
    assert_eq!(upsert_batch(h.0, &packet(&second)), (code::OK, 8));
    for id in 8..16 {
        model.insert(id, (1, "alpha"));
    }
    assert_eq!(sw_content_flush(h.0), code::OK);
    let before_merge = stats(h.0, false).run_count;
    engine(h.0, |db| {
        assert!(db.start_compaction()?);
        assert!(db.wait_for_compaction()?);
        Ok(())
    });
    assert!(stats(h.0, false).run_count < before_merge);
    oracle(h.0, &model);

    let mut old_snapshot = None;
    assert_eq!(
        session::call(h.0, |_, r| {
            old_snapshot = Some(r.reader.acquire()?);
            Ok(())
        }),
        code::OK
    );
    let replacement: Vec<_> = (0..16).map(|id| (id, 2, &b"bravo"[..])).collect();
    assert_eq!(upsert_batch(h.0, &packet(&replacement)), (code::OK, 16));
    for id in 0..16 {
        model.insert(id, (2, "bravo"));
    }
    assert_eq!(sw_content_flush(h.0), code::OK);
    let before_revision = stats(h.0, false);
    engine(h.0, |db| {
        db.set_revision_reclamation(true);
        assert!(db.start_revision_reclamation()?);
        assert!(db.wait_for_compaction()?);
        Ok(())
    });
    let pinned = stats(h.0, true);
    assert!(pinned.generation > before_revision.generation);
    assert!(pinned.pinned_retired_bytes > 0);
    oracle(h.0, &model);
    let view = old_snapshot.take().unwrap();
    assert_eq!(view.get(&key(1)).unwrap().unwrap().document.text, "alpha");
    assert!(view.release().reclaimed_files > 0);
    let gc = stats(h.0, true);
    assert_eq!(gc.pinned_retired_bytes, 0);
    assert!(gc.retained_bytes < pinned.retained_bytes);
    oracle(h.0, &model);
}

/// A revision on the ABI handle publishes its run with a word dictionary
/// mapped from its input's: no run is left for `tick` maintenance to build
/// one, and word search through the ABI stays exact.
#[test]
fn revision_output_keeps_a_word_dictionary() {
    let dir = Temp::new();
    let h = Handle::open(&dir.0);
    let texts: Vec<String> = (0..2000).map(|id| varied_text(id, 60)).collect();
    for first in (0..2000).step_by(500) {
        let records: Vec<_> = (first..first + 500)
            .map(|id| (id as u64, id as i64, texts[id].as_bytes()))
            .collect();
        assert_eq!(upsert_batch(h.0, &packet(&records)), (code::OK, 500));
    }
    let started = std::time::Instant::now();
    let mut state = 1;
    while state != 0 {
        assert!(started.elapsed().as_secs() < 300, "maintenance never idle");
        assert_eq!(unsafe { sw_content_tick(h.0, 50, &mut state) }, code::OK);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    // Rewriting half of the documents leaves dead records to revise.
    let newer: Vec<String> = (0..1000)
        .map(|id| format!("yenisurum{id} {}", varied_text(id + 5000, 60)))
        .collect();
    let records: Vec<_> = (0..1000)
        .map(|id| (id as u64, id as i64 + 1, newer[id].as_bytes()))
        .collect();
    assert_eq!(upsert_batch(h.0, &packet(&records)), (code::OK, 1000));
    assert_eq!(sw_content_flush(h.0), code::OK);
    engine(h.0, |db| {
        db.set_revision_reclamation(true);
        assert!(db.start_revision_reclamation()?);
        assert!(db.wait_for_compaction()?);
        let report = db.prepare_word_indexes()?;
        assert_eq!(report.attached, report.runs, "{report:?}");
        // The revision output has its gram lists before any tick; the
        // flushed commit run gets them from maintenance.
        assert_eq!(report.runs, 2, "{report:?}");
        assert_eq!(report.with_grams, 1, "{report:?}");
        assert_eq!(report.built.documents, 0);
        Ok(())
    });
    assert_eq!(
        search_flags(h.0, "belge1500", 0, MATCH_WORD, 0).1,
        vec![1500]
    );
    assert_eq!(search_flags(h.0, "surum999", 0, 0, 0).1, vec![999]);
    assert_eq!(
        search_flags(h.0, "yenisurum10", 0, MATCH_WORD, 0).1,
        vec![10]
    );
    assert!(search_flags(h.0, "belge10", 0, MATCH_WORD, 0).1.is_empty());
}

#[test]
#[ignore = "subprocess helper"]
fn abi_crash_child() {
    let target = std::env::var_os("SW_ABI_CRASH_PATH").expect("parent test");
    let h = Handle::open(Path::new(&target));
    assert_eq!(
        upsert_batch(h.0, &packet(&[(1, 5, b"alpha"), (2, 6, b"bravo")])),
        (code::OK, 2)
    );
    fs::write(Path::new(&target).join("ack"), b"ok").unwrap();
    loop {
        thread::park();
    }
}

fn open_with(path: &Path, flags: u32) -> (i32, u64) {
    let options = OpenOptionsV1 {
        struct_size: mem::size_of::<OpenOptionsV1>() as u32,
        flags,
    };
    let path = path.to_str().unwrap();
    let mut handle = u64::MAX;
    let status =
        unsafe { sw_content_open_with(path.as_ptr(), path.len() as u32, &options, &mut handle) };
    (status, handle)
}

#[test]
fn open_options_are_checked() {
    let dir = Temp::new();
    assert_eq!(open_with(&dir.0, 1 << 3), (code::INVALID_ARG, 0));
    let path = dir.0.to_str().unwrap();
    let mut handle = u64::MAX;
    let short = OpenOptionsV1 {
        struct_size: 4,
        flags: 0,
    };
    let status =
        unsafe { sw_content_open_with(path.as_ptr(), path.len() as u32, &short, &mut handle) };
    assert_eq!((status, handle), (code::BUFFER_TOO_SMALL, 0));
    assert_eq!(mem::size_of::<OpenOptionsV1>(), 8);
    // Nothing was created by the refused calls.
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
}

#[test]
fn stored_titles_are_searched_and_only_when_asked_for() {
    let dir = Temp::new();
    let ids = |h: u64, q: &str, flags: u32| {
        let (status, ids, ..) = search_flags(h, q, 50, flags, 0);
        assert_eq!(status, code::OK, "{q}: {}", session::last_error(h));
        ids
    };
    {
        let h = Handle::open(&dir.0);
        put(h.0, 1, "alpha", 1);
        assert!(ids(h.0, "marker", MATCH_WORD).is_empty());
    }
    let (status, h) = open_with(&dir.0, OPEN_STORE_TITLES);
    assert_eq!(status, code::OK);
    let h = Handle(h);
    put(h.0, 2, "bravo", 2);
    let mut batch = 1u32.to_le_bytes().to_vec();
    batch.extend(3u64.to_le_bytes());
    batch.extend(3i64.to_le_bytes());
    batch.extend(7u64.to_le_bytes());
    batch.extend(6u32.to_le_bytes());
    batch.extend(7u32.to_le_bytes());
    batch.extend(b"markerCharlie");
    assert_eq!(upsert_batch(h.0, &batch), (code::OK, 1));
    for maintained in [false, true] {
        if maintained {
            tick_to_idle(h.0);
        }
        for flags in [0, MATCH_WORD, MATCH_PREFIX] {
            assert_eq!(ids(h.0, "marker", flags), [2, 3], "{maintained} {flags}");
            assert_eq!(ids(h.0, "marker charlie", flags), [3]);
        }
    }
    let refused = search_flags(h.0, "marker", 50, CONTENT_ONLY, 0).0;
    assert_eq!(refused, code::INVALID_ARG);
    // A session without the flag still finds what is stored.
    drop(h);
    let h = Handle::open(&dir.0);
    assert_eq!(ids(h.0, "marker", MATCH_WORD), [2, 3]);
}

#[test]
fn light_commits_match_the_model_and_open_in_either_mode() {
    let dir = Temp::new();
    let texts = kill_texts();
    let mut model = Model::new();
    let wal = |h: u64| stats(h, false).active_wal_bytes;
    for (session, flags) in [0, OPEN_DIRECT_COMMITS, 0].into_iter().enumerate() {
        let (status, h) = open_with(&dir.0, flags);
        assert_eq!(status, code::OK, "{}", session::last_error(0));
        let h = Handle(h);
        oracle(h.0, &model);
        // Without this the light sessions would test the default path.
        let before = wal(h.0);
        put(h.0, 1, texts[0], 7);
        model.insert(1, (7, texts[0]));
        let logged = wal(h.0) > before + texts[0].len() as u64 / 2;
        assert_eq!(logged, flags == 0, "session {session}");
        for n in 0..20 {
            let op = kill_op(&texts, session as u64 + 1, n);
            match &op {
                KillOp::Remove(ids) => assert_eq!(
                    unsafe { sw_content_remove_batch(h.0, ids.as_ptr(), ids.len() as u32) },
                    code::OK
                ),
                KillOp::Upsert(docs) => {
                    let rows: Vec<_> = docs.iter().map(|d| (d.0, d.1, d.2.as_bytes())).collect();
                    assert_eq!(upsert_batch(h.0, &packet(&rows)).0, code::OK);
                }
                KillOp::Flush => assert_eq!(sw_content_flush(h.0), code::OK),
                KillOp::Idle => tick_to_idle(h.0),
            }
            replay(&mut model, &op);
            if n % 10 == 9 {
                oracle(h.0, &model);
            }
        }
        put(h.0, 1, "alpha last", 9_000);
        model.insert(1, (9_000, "alpha last"));
    }
    let h = Handle::open(&dir.0);
    oracle(h.0, &model);
}

#[test]
fn process_kill_reopens_abi_commit() {
    let dir = Temp::new();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "tests::abi_crash_child", "--ignored"])
        .env("SW_ABI_CRASH_PATH", &dir.0)
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let result = loop {
        if dir.0.join("ack").exists()
            || Instant::now() >= deadline
            || child.try_wait().unwrap().is_some()
        {
            break dir.0.join("ack").exists();
        }
        thread::sleep(Duration::from_millis(5));
    };
    let _ = child.kill();
    child.wait().unwrap();
    assert!(result);
    let h = Handle::open(&dir.0);
    oracle(h.0, &BTreeMap::from([(1, (5, "alpha")), (2, (6, "bravo"))]));
}

/// One call of the writer that `process_kill_during_deletes` kills.
enum KillOp {
    Remove(Vec<u64>),
    Upsert(Vec<(u64, i64, &'static str)>),
    Flush,
    Idle,
}

const KILL_IDS: u64 = 200;

fn kill_texts() -> Vec<&'static str> {
    const MARKS: [&str; 5] = [
        "alpha marker",
        "bravo markers",
        "alphabet bravo",
        "mark",
        "x",
    ];
    (0..20)
        .map(|n| {
            let mark = MARKS[n % MARKS.len()];
            let text = format!("{mark} {}", varied_text(n as u64, 20 + n * 40));
            &*Box::leak(text.into_boxed_str())
        })
        .collect()
}

/// Call `n` of the run `seed`: the child makes it, the parent replays it.
fn kill_op(texts: &[&'static str], seed: u64, n: u64) -> KillOp {
    let mut state = (seed << 32 | n).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut random = |below: u64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 16) % below
    };
    let first = random(KILL_IDS);
    let range = |len: u64| (first..(first + len).min(KILL_IDS)).collect::<Vec<_>>();
    match random(20) {
        0..=3 => KillOp::Remove(range(1)),
        4..=8 => KillOp::Remove(range(2 + random(80))),
        9 => KillOp::Remove((0..KILL_IDS).collect()),
        10 => KillOp::Flush,
        11 => KillOp::Idle,
        _ => KillOp::Upsert(
            range(1 + random(80))
                .into_iter()
                .map(|id| {
                    let text = texts[random(texts.len() as u64) as usize];
                    (id, (seed * 1000 + n) as i64, text)
                })
                .collect(),
        ),
    }
}

fn replay(model: &mut Model, op: &KillOp) {
    match op {
        KillOp::Remove(ids) => model.retain(|id, _| !ids.contains(id)),
        KillOp::Upsert(docs) => {
            model.extend(docs.iter().map(|&(id, mtime, text)| (id, (mtime, text))))
        }
        KillOp::Flush | KillOp::Idle => {}
    }
}

fn tick_to_idle(h: u64) {
    let started = Instant::now();
    let mut state = 1;
    while state != 0 {
        assert!(started.elapsed().as_secs() < 120, "maintenance never idle");
        let status = unsafe { sw_content_tick(h, 50, &mut state) };
        assert_eq!(status, code::OK, "{}", session::last_error(h));
    }
}

/// The call returns at once, ticks do the work, and a session closed in the
/// middle of it loses nothing.
#[test]
fn ticks_merge_everything_into_one_run() {
    let dir = Temp::new();
    let runs = || {
        let names = fs::read_dir(&dir.0)
            .unwrap()
            .map(|e| e.unwrap().file_name());
        let names = names.map(|n| n.into_string().unwrap());
        names
            .filter(|n| n.starts_with("run-") && n.ends_with(".fdb"))
            .count()
    };
    let h = Handle::open(&dir.0);
    // Shrinking batches: no usual merge takes them all.
    let mut id = 0;
    for count in [400, 60, 9, 1] {
        for _ in 0..count {
            id += 1;
            put(
                h.0,
                id,
                &format!("belge{id} ortak kelimeler burada"),
                id as i64,
            );
        }
        tick_to_idle(h.0);
    }
    assert_eq!(sw_content_merge_all(h.0), code::OK);
    drop(h);
    let h = Handle::open(&dir.0);
    let found = |h: u64| {
        let (status, ids, ..) = search_flags(h, "ortak", 200, MATCH_WORD, 0);
        assert_eq!(status, code::OK);
        ids.len()
    };
    assert_eq!(found(h.0), 200);
    assert_eq!(sw_content_merge_all(h.0), code::OK);
    tick_to_idle(h.0);
    assert_eq!(runs(), 1);
    assert_eq!(found(h.0), 200);
    drop(h);
    assert_eq!(sw_content_merge_all(0), code::INVALID_HANDLE);
}

#[test]
#[ignore = "subprocess helper"]
fn delete_kill_child() {
    use std::io::Write;
    let root = PathBuf::from(std::env::var_os("SW_ABI_CRASH_PATH").expect("parent test"));
    let seed: u64 = std::env::var("SW_ABI_CRASH_SEED").unwrap().parse().unwrap();
    let texts = kill_texts();
    let flags: u32 = std::env::var("SW_ABI_CRASH_FLAGS")
        .unwrap()
        .parse()
        .unwrap();
    let (status, h) = open_with(&root.join("db"), flags);
    assert_eq!(status, code::OK, "{}", session::last_error(0));
    let h = Handle(h);
    let mut journal = fs::File::create(root.join("journal")).unwrap();
    for n in 0.. {
        let op = kill_op(&texts, seed, n);
        // One write each: the parent sees whole entries.
        let kind = if matches!(op, KillOp::Remove(_)) {
            b'R'
        } else {
            b'B'
        };
        journal.write_all(&[kind]).unwrap();
        match op {
            KillOp::Remove(ids) => assert_eq!(
                unsafe { sw_content_remove_batch(h.0, ids.as_ptr(), ids.len() as u32) },
                code::OK
            ),
            KillOp::Upsert(docs) => {
                let records: Vec<_> = docs.iter().map(|d| (d.0, d.1, d.2.as_bytes())).collect();
                assert_eq!(
                    upsert_batch(h.0, &packet(&records)),
                    (code::OK, docs.len() as u32)
                );
            }
            KillOp::Flush => assert_eq!(sw_content_flush(h.0), code::OK),
            KillOp::Idle => tick_to_idle(h.0),
        }
        journal.write_all(b"A").unwrap();
        let mut state = 0;
        assert_eq!(unsafe { sw_content_tick(h.0, 5, &mut state) }, code::OK);
    }
}

/// The writer process is killed over and over while it deletes, on one
/// folder that keeps what each round left. Every acknowledged call is there
/// after the reopen, the call in flight is there whole or not at all, and no
/// deleted document comes back: in the ID list, in any search, after
/// maintenance or after another reopen. `SW_KILL_ROUNDS` runs more rounds.
#[test]
fn process_kill_during_deletes() {
    kill_during_deletes(|_| OPEN_DIRECT_COMMITS);
}

/// The same with light commits. Every third writer uses direct commits, so
/// a writer also opens what a killed writer of the other mode left.
#[test]
fn process_kill_during_deletes_with_light_commits() {
    kill_during_deletes(|seed| {
        if seed % 3 == 2 {
            OPEN_DIRECT_COMMITS
        } else {
            0
        }
    });
}

fn kill_during_deletes(flags: fn(u64) -> u32) {
    let rounds: u64 = std::env::var("SW_KILL_ROUNDS").map_or(10, |v| v.parse().unwrap());
    let dir = Temp::new();
    let (db, journal) = (dir.0.join("db"), dir.0.join("journal"));
    fs::create_dir_all(&db).unwrap();
    let texts = kill_texts();
    let mut model = Model::new();
    let (mut kept, mut lost, mut acked_calls) = (0, 0, 0);
    let mut random = 0x2545_F491_4F6C_DD1Du64;
    for seed in 1..=rounds {
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        let _ = fs::remove_file(&journal);
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "tests::delete_kill_child", "--ignored"])
            .env("SW_ABI_CRASH_PATH", &dir.0)
            .env("SW_ABI_CRASH_SEED", seed.to_string())
            .env("SW_ABI_CRASH_FLAGS", flags(seed).to_string())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        // Kill a moment after a delete began, past a random number of calls.
        let calls = 2 * (random % 40) as usize;
        let delay = Duration::from_micros(random >> 20 & 0x3FFF);
        let deadline = Instant::now() + Duration::from_secs(60);
        let started = loop {
            let seen = fs::read(&journal).unwrap_or_default();
            if seen.len() > calls && seen.last() == Some(&b'R') {
                break true;
            }
            if Instant::now() >= deadline || child.try_wait().unwrap().is_some() {
                break false;
            }
        };
        let until = Instant::now() + delay;
        while Instant::now() < until {
            std::hint::spin_loop();
        }
        let _ = child.kill();
        child.wait().unwrap();
        assert!(started, "round {seed}: the writer stopped by itself");

        let entries = fs::read(&journal).unwrap();
        let acked = entries.iter().filter(|&&b| b == b'A').count() as u64;
        acked_calls += acked;
        for n in 0..acked {
            replay(&mut model, &kill_op(&texts, seed, n));
        }
        let (status, h) = open_with(&db, flags(seed));
        assert_eq!(status, code::OK, "{}", session::last_error(0));
        let h = Handle(h);
        let now: BTreeMap<u64, i64> = list(h.0)
            .into_iter()
            .map(|id| {
                let (mut mtime, mut size) = (0, 0);
                let status = unsafe { sw_content_doc_stat(h.0, id, &mut mtime, &mut size) };
                assert_eq!(status, code::OK);
                (id, mtime)
            })
            .collect();
        let same = |m: &Model| m.iter().map(|(&id, d)| (id, d.0)).eq(now.clone());
        if entries.last() != Some(&b'A') {
            let op = kill_op(&texts, seed, acked);
            let mut next = model.clone();
            replay(&mut next, &op);
            if next != model && matches!(op, KillOp::Remove(_)) {
                if same(&next) { kept += 1 } else { lost += 1 }
            }
            if same(&next) {
                model = next;
            }
        }
        assert!(
            same(&model),
            "round {seed}, {acked} calls acknowledged: the folder is neither before nor after the call in flight"
        );
        oracle(h.0, &model);
        // Every third round the next writer opens what the kill left.
        if seed % 3 != 0 {
            tick_to_idle(h.0);
            oracle(h.0, &model);
            drop(h);
            oracle(Handle::open(&db).0, &model);
        }
    }
    let files = fs::read_dir(&db).unwrap().count();
    eprintln!(
        "{rounds} kills, {acked_calls} calls acknowledged; deletes in flight: {kept} whole, {lost} not there; {files} files left"
    );
}

/// Batches with a reader searching and a tick after each, as a host writes:
/// every batch is found at once by substring, prefix and word (the commit
/// attaches its dictionary from the writer's handle), and each commit's
/// cleanup pass removes the previous WALs no snapshot still pins.
#[test]
fn ticked_batches_with_a_reader_find_every_batch_and_clean_up() {
    let dir = Temp::new();
    let h = Handle(open_with(&dir.0, OPEN_DIRECT_COMMITS).1);
    let wals = || {
        fs::read_dir(&dir.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|n| n.starts_with("generation-") && n.ends_with(".fdb"))
            .count()
    };
    let done = AtomicBool::new(false);
    // Stops the reader when the writer side panics, so the scope can end.
    struct Stop<'a>(&'a AtomicBool);
    impl Drop for Stop<'_> {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Release);
        }
    }
    thread::scope(|pool| {
        let _stop = Stop(&done);
        let reader = pool.spawn(|| {
            while !done.load(Ordering::Acquire) {
                assert_eq!(search(h.0, "sharedterm", 0, 0).0, code::OK);
            }
        });
        let mut most = 0;
        for n in 0..40u64 {
            let text = format!("sharedterm batchword{n:03}x");
            let (status, applied) = upsert_batch(h.0, &packet(&[(n, n as i64, text.as_bytes())]));
            assert_eq!(
                (status, applied),
                (code::OK, 1),
                "{}",
                session::last_error(h.0)
            );
            let mut state = 0;
            assert_eq!(unsafe { sw_content_tick(h.0, 50, &mut state) }, code::OK);
            let word = format!("batchword{n:03}x");
            assert_eq!(search_flags(h.0, &word, 0, 0, 0).1, vec![n]);
            assert_eq!(search_flags(h.0, &word, 0, MATCH_WORD, 0).1, vec![n]);
            assert_eq!(
                search_flags(h.0, &word[..12], 0, MATCH_PREFIX, 0).1,
                vec![n]
            );
            most = most.max(wals());
        }
        done.store(true, Ordering::Release);
        reader.join().unwrap();
        assert!(most <= 3, "{most} WALs left after cleanup");
    });
    assert_eq!(sw_content_flush(h.0), code::OK);
    // On Windows the cleanup pass runs on a thread of its own.
    let start = Instant::now();
    while wals() != 1 && start.elapsed() < Duration::from_secs(10) {
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(wals(), 1);
}

/// A host that only ticks and is then killed still leaves the saved masks of
/// its runs; an open with them, or with a damaged file, answers the same.
#[test]
fn ticks_leave_masks_for_the_next_open() {
    let dir = Temp::new();
    let mut model = Model::new();
    let h = Handle::open(&dir.0);
    engine(h.0, |db| {
        db.set_revision_reclamation(false);
        Ok(())
    });
    // Sizes too far apart to be merged.
    for (ids, text) in [(0..180u64, "alpha marker"), (170..190, "bravo markers")] {
        let records: Vec<_> = ids.map(|id| (id, (id % 7) as i64, text)).collect();
        let packed: Vec<_> = records
            .iter()
            .map(|&(i, m, t)| (i, m, t.as_bytes()))
            .collect();
        let n = packed.len() as u32;
        assert_eq!(upsert_batch(h.0, &packet(&packed)), (code::OK, n));
        engine(h.0, |db| db.flush().map(drop));
        model.extend(records.iter().map(|&(id, m, t)| (id, (m, t))));
    }
    tick_to_idle(h.0);
    assert!(stats(h.0, false).run_count > 1);
    let killed = Temp::new();
    fs::create_dir_all(&killed.0).unwrap();
    let mut masks = Vec::new();
    for entry in fs::read_dir(&dir.0).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        if name != "LOCK" {
            fs::copy(dir.0.join(&name), killed.0.join(&name)).unwrap();
        }
        if name.ends_with(".masks.idx") {
            masks.push(killed.0.join(&name));
        }
    }
    assert_eq!(masks.len(), 1);
    oracle(Handle::open(&killed.0).0, &model);
    let mut bytes = fs::read(&masks[0]).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 1;
    fs::write(&masks[0], bytes).unwrap();
    oracle(Handle::open(&killed.0).0, &model);
}

/// Ticked batches whose mtimes jump around: an mtime-ordered page is right
/// after every batch, before maintenance has written any order cache.
#[test]
fn ticked_batches_rank_by_mtime_before_maintenance() {
    let dir = Temp::new();
    let h = Handle::open(&dir.0);
    let mut model: Vec<(u64, i64)> = Vec::new();
    let mut state = 0;
    for batch in 0..30u64 {
        let records: Vec<(u64, i64, String)> = (0..20u64)
            .map(|n| {
                let id = batch * 20 + n;
                // Not monotonic: newer batches hold both newer and older docs.
                let mtime = ((id * 7919) % 997) as i64;
                (id, mtime, format!("ortakkelime belge{id}"))
            })
            .collect();
        let packed: Vec<(u64, i64, &[u8])> = records
            .iter()
            .map(|(id, m, t)| (*id, *m, t.as_bytes()))
            .collect();
        assert_eq!(upsert_batch(h.0, &packet(&packed)), (code::OK, 20));
        assert_eq!(unsafe { sw_content_tick(h.0, 50, &mut state) }, code::OK);
        model.extend(records.iter().map(|(id, m, _)| (*id, *m)));
        let mut want = model.clone();
        want.sort_by_key(|&(id, m)| (std::cmp::Reverse(m), id));
        let want: Vec<u64> = want.iter().take(5).map(|&(id, _)| id).collect();
        for matching in [0, MATCH_WORD, MATCH_PREFIX] {
            let (status, got, _, _) =
                search_flags(h.0, "ortakkelime", 5, matching | ORDER_MTIME_DESC, 0);
            assert_eq!(status, code::OK);
            assert_eq!(got, want, "batch {batch} flags {matching}");
        }
    }
    assert_eq!(sw_content_flush(h.0), code::OK);
    let mut want = model.clone();
    want.sort_by_key(|&(id, m)| (m, id));
    let want: Vec<u64> = want.iter().take(5).map(|&(id, _)| id).collect();
    let (status, got, _, _) = search_flags(h.0, "ortakkelime", 5, ORDER_MTIME_ASC, 0);
    assert_eq!((status, got), (code::OK, want));
}

/// A damaged derived cache file beside a run is never a database to
/// rebuild: every search answers OK and as before, and ticks replace it.
#[test]
fn damaged_derived_cache_never_reports_rebuild_required() {
    let warnings = |h: u64| -> Vec<(u32, String)> {
        let mut out = Vec::new();
        loop {
            let (mut code, mut len) = (9, 9);
            let mut buf = [0u8; 512];
            let status = unsafe {
                sw_content_next_warning(h, &mut code, buf.as_mut_ptr(), buf.len() as u32, &mut len)
            };
            assert_eq!(status, code::OK);
            if code == session::warning::NONE {
                assert_eq!(len, 0);
                return out;
            }
            out.push((
                code,
                String::from_utf8(buf[..len as usize].to_vec()).unwrap(),
            ));
        }
    };
    let dir = Temp::new();
    let settle = |h: u64| {
        assert_eq!(sw_content_flush(h), code::OK);
        let mut state = 0;
        // Bounded by time: background work runs between ticks.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while std::time::Instant::now() < deadline {
            assert_eq!(unsafe { sw_content_tick(h, 50, &mut state) }, code::OK);
            if state == 0 {
                break;
            }
            thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(state, 0, "maintenance did not become idle");
    };
    let queries = [
        ("ortak", 0),
        ("ortak", MATCH_WORD),
        ("orta", MATCH_PREFIX),
        ("rtak", 0),
        ("ortak", MATCH_WORD | ORDER_MTIME_DESC),
        ("orta", MATCH_PREFIX | ORDER_MTIME_ASC),
    ];
    let answers = |h: u64| -> Vec<Vec<u64>> {
        queries
            .iter()
            .map(|&(q, flags)| {
                let (status, got, _, _) = search_flags(h, q, 20, flags, 0);
                assert_eq!(status, code::OK, "{q} {flags}: {}", session::last_error(h));
                got
            })
            .collect()
    };
    let want = {
        let h = Handle::open(&dir.0);
        for n in 0..300u64 {
            let text = format!("ortak kelime{} ek{}", n % 17, n % 5);
            put(h.0, n, &text, ((n * 7919) % 997) as i64);
        }
        settle(h.0);
        answers(h.0)
    };
    // Sorted: a rebuilt dictionary replaces its gram file, so that file goes
    // first.
    let mut caches: Vec<_> = fs::read_dir(&dir.0)
        .unwrap()
        .map(|e| e.unwrap())
        .filter(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            (n.ends_with(".words.idx") || n.ends_with(".grams.idx") || n.ends_with(".order.idx"))
                && e.metadata().unwrap().len() > 1000
        })
        .map(|e| e.path())
        .collect();
    caches.sort();
    assert!(!caches.is_empty());
    let h = Handle::open(&dir.0);
    assert_eq!(warnings(h.0), vec![], "sound caches warn");
    drop(h);
    // In the header, and in the data.
    for (file, header) in caches.iter().flat_map(|f| [(f, true), (f, false)]) {
        if !file.exists() {
            continue;
        }
        let sound = fs::read(file).unwrap();
        let mut bad = sound.clone();
        let at = if header { 20 } else { bad.len() / 2 };
        bad[at] ^= 0x5a;
        fs::write(file, &bad).unwrap();
        let h = Handle::open(&dir.0);
        assert_eq!(answers(h.0), want, "{}", file.display());
        settle(h.0);
        assert_eq!(answers(h.0), want, "{} after ticks", file.display());
        // Found by a search or by the tick check, then rebuilt: one warning
        // each, nothing left damaged.
        let got = warnings(h.0);
        let codes: Vec<u32> = got.iter().map(|(c, _)| *c).collect();
        assert_eq!(
            codes,
            vec![
                session::warning::INDEX_DAMAGED,
                session::warning::INDEX_REPAIRED
            ],
            "{} {got:?}",
            file.display()
        );
        assert!(got[0].1.contains("damaged"), "{got:?}");
        assert_eq!(stats(h.0, false).damaged_index_runs, 0);
        drop(h);
        if file.exists() {
            assert_ne!(fs::read(file).unwrap(), bad, "{} replaced", file.display());
            fs::write(file, &sound).unwrap();
        }
    }
}

/// A warning longer than the buffer stays queued with its length; the
/// session reports a damaged index once until it is repaired.
#[test]
fn next_warning_keeps_a_message_that_does_not_fit() {
    let dir = Temp::new();
    let h = Handle::open(&dir.0);
    let (mut code, mut len) = (9, 9);
    let mut small = [0u8; 4];
    assert_eq!(
        unsafe { sw_content_next_warning(h.0, &mut code, small.as_mut_ptr(), 4, &mut len) },
        code::OK
    );
    assert_eq!((code, len), (session::warning::NONE, 0));
    let session = session::registry_session(h.0);
    session.note_damage(2, false);
    session.note_damage(3, false);
    session.note_damage(0, false);
    let status =
        unsafe { sw_content_next_warning(h.0, &mut code, small.as_mut_ptr(), 4, &mut len) };
    assert_eq!(status, code::BUFFER_TOO_SMALL);
    assert!(len > 4);
    let mut buf = vec![0u8; len as usize];
    let status =
        unsafe { sw_content_next_warning(h.0, &mut code, buf.as_mut_ptr(), len, &mut len) };
    assert_eq!(status, code::OK);
    assert_eq!(code, session::warning::INDEX_DAMAGED);
    assert!(String::from_utf8(buf).unwrap().contains("2 run(s)"));
    // Repeats and a reader's zero count are not news; the tick's zero is.
    assert_eq!(
        unsafe { sw_content_next_warning(h.0, &mut code, small.as_mut_ptr(), 4, &mut len) },
        code::OK
    );
    assert_eq!(code, session::warning::NONE);
    session.note_damage(0, true);
    let mut buf = [0u8; 256];
    assert_eq!(
        unsafe { sw_content_next_warning(h.0, &mut code, buf.as_mut_ptr(), 256, &mut len) },
        code::OK
    );
    assert_eq!(code, session::warning::INDEX_REPAIRED);
}

/// Names the engine cannot create stand in for a disk that takes no writes.
struct Blocked(Vec<PathBuf>);
impl Blocked {
    fn new(dir: &Path, stem: &str, suffix: &str) -> Self {
        Self(
            (1..200)
                .map(|id| dir.join(format!("{stem}-{id:016x}.{suffix}")))
                .filter(|path| fs::create_dir(path).is_ok())
                .collect(),
        )
    }
}
impl Drop for Blocked {
    fn drop(&mut self) {
        for path in &self.0 {
            let _ = fs::remove_dir(path);
        }
    }
}

fn found(h: u64, text: &str) -> Vec<u64> {
    let (status, ids, ..) = search(h, text, 0, 0);
    assert_eq!(status, code::OK);
    ids
}

/// A disk that refuses writes is `IO_ERROR`, never `REBUILD_REQUIRED`: the
/// index is sound and the same session goes on once the disk takes writes.
/// With direct commits, which create files; light ones append to an open log.
#[test]
fn refused_writes_are_io_errors_and_the_session_goes_on() {
    let dir = Temp::new();
    let h = Handle(open_with(&dir.0, OPEN_DIRECT_COMMITS).1);
    put(h.0, 1, "alpha", 0);
    let record = packet(&[(2, 0, "beta".as_bytes())]);
    let blocked = Blocked::new(&dir.0, "run", "fdb");
    for _ in 0..3 {
        assert_eq!(upsert_batch(h.0, &record).0, code::IO_ERROR);
        assert_eq!(found(h.0, "alpha"), vec![1]);
        assert_eq!(found(h.0, "beta"), Vec::<u64>::new());
    }
    drop(blocked);
    assert_eq!(upsert_batch(h.0, &record).0, code::OK);
    tick_to_idle(h.0);
    assert_eq!(found(h.0, "beta"), vec![2]);

    // The publication cannot be written: nothing reached the disk.
    let more = packet(&[(4, 0, b"delta")]);
    let blocked = Blocked::new(&dir.0, "generation", "pending");
    assert_eq!(upsert_batch(h.0, &more).0, code::IO_ERROR);
    assert_eq!(found(h.0, "alpha"), vec![1]);
    drop(blocked);
    assert_eq!(upsert_batch(h.0, &more).0, code::OK);
    assert_eq!(found(h.0, "delta"), vec![4]);

    // The publication itself fails: whether it reached the disk is open, so
    // the session asks to be reopened, and the index needs no rebuild.
    let blocked = Blocked::new(&dir.0, "generation", "ready");
    assert_eq!(
        upsert_batch(h.0, &packet(&[(3, 0, "gamma".as_bytes())])).0,
        code::IO_ERROR
    );
    drop(blocked);
    assert_eq!(
        upsert_batch(h.0, &packet(&[(3, 0, "gamma".as_bytes())])).0,
        code::POISONED
    );
    drop(h);
    let h = Handle::open(&dir.0);
    assert_eq!(found(h.0, "alpha"), vec![1]);
    assert_eq!(
        upsert_batch(h.0, &packet(&[(3, 0, "gamma".as_bytes())])).0,
        code::OK
    );
    assert_eq!(found(h.0, "gamma"), vec![3]);
}

fn check_status(h: u64) -> CheckStatusV1 {
    let mut status = CheckStatusV1 {
        struct_size: std::mem::size_of::<CheckStatusV1>() as u32,
        ..Default::default()
    };
    assert_eq!(unsafe { sw_content_check_status(h, &mut status) }, code::OK);
    status
}
fn check_ids(h: u64, cap: u32) -> (i32, u32, Vec<u64>) {
    let (mut ids, mut len) = (vec![0; cap as usize], 9);
    let status = unsafe { sw_content_check_damaged(h, ids.as_mut_ptr(), cap, &mut len) };
    ids.truncate(len as usize);
    (status, len, ids)
}
fn check_warning(h: u64) -> u32 {
    let (mut code, mut len, mut buf) = (9, 9, [0u8; 512]);
    let status = unsafe {
        sw_content_next_warning(h, &mut code, buf.as_mut_ptr(), buf.len() as u32, &mut len)
    };
    assert_eq!(status, code::OK);
    code
}

/// A full check through ticks names the damaged documents, warns once and
/// leaves the session usable; writing them again mends the index.
#[test]
fn a_ticked_check_names_damaged_documents() {
    assert_eq!(std::mem::size_of::<CheckStatusV1>(), 48);
    let dir = Temp::new();
    let h = Handle::open(&dir.0);
    let text = |id: u64| format!("belge{id} ortak kelimeler burada");
    for id in 1..=40 {
        put(h.0, id, &text(id), id as i64);
    }
    tick_to_idle(h.0);
    assert_eq!(check_status(h.0).state, 0);
    assert_eq!(sw_content_check_start(h.0), code::OK);
    assert_eq!(check_status(h.0).state, 1);
    tick_to_idle(h.0);
    let status = check_status(h.0);
    assert_eq!((status.state, status.damaged_sources), (2, 0));
    assert!(status.total_bytes > 0 && status.checked_bytes == status.total_bytes);
    assert_eq!(check_ids(h.0, 0), (code::OK, 0, vec![]));
    assert_eq!(check_warning(h.0), session::warning::NONE);
    drop(h);

    // Damage two documents: short ones are stored as they are.
    let mut damaged = 0;
    for entry in fs::read_dir(&dir.0).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "fdb") {
            continue;
        }
        let mut bytes = fs::read(&path).unwrap();
        for id in [7, 23] {
            let text = text(id);
            if let Some(at) = bytes.windows(text.len()).position(|w| w == text.as_bytes()) {
                bytes[at] ^= 1;
                damaged += 1;
            }
        }
        fs::write(&path, bytes).unwrap();
    }
    assert_eq!(damaged, 2);

    let h = Handle::open(&dir.0);
    assert_eq!(sw_content_check_start(h.0), code::OK);
    tick_to_idle(h.0);
    let status = check_status(h.0);
    assert_eq!((status.state, status.damaged_documents), (2, 2));
    assert_eq!(check_ids(h.0, 1), (code::BUFFER_TOO_SMALL, 2, vec![0]));
    let (code, len, mut ids) = check_ids(h.0, 8);
    ids.sort_unstable();
    assert_eq!((code, len, ids), (code::OK, 2, vec![7, 23]));
    assert_eq!(check_warning(h.0), session::warning::CHECK_FOUND_DAMAGE);
    assert_eq!(check_warning(h.0), session::warning::NONE);
    // The session goes on, and the host writes the two again.
    for id in [7, 23] {
        put(h.0, id, &text(id), id as i64);
    }
    assert_eq!(sw_content_check_start(h.0), code::OK);
    assert_eq!(sw_content_check_cancel(h.0), code::OK);
    assert_eq!(check_status(h.0).state, 0);
    assert_eq!(sw_content_check_start(h.0), code::OK);
    tick_to_idle(h.0);
    assert_eq!(check_status(h.0).damaged_documents, 0);
    assert_eq!(found(h.0, "belge7").len(), 1);
}

/// A backup of a session in use, a damaged document that does not close the
/// session, and a recovery that names it.
#[test]
fn backup_and_recovery_through_the_abi() {
    assert_eq!(std::mem::size_of::<BackupReportV1>(), 32);
    assert_eq!(std::mem::size_of::<RecoverReportV1>(), 40);
    let (dir, out) = (Temp::new(), Temp::new());
    let text = |id: u64| format!("belge{id:03} ortak kelimeler burada");
    let h = Handle::open(&dir.0);
    for id in 1..=40 {
        put(h.0, id, &text(id), id as i64);
    }
    tick_to_idle(h.0);
    let backup = |h: u64, to: &Path, size: usize| {
        let to = to.to_str().unwrap();
        let mut report = BackupReportV1 {
            struct_size: size as u32,
            ..Default::default()
        };
        let status = unsafe { sw_content_backup(h, to.as_ptr(), to.len() as u32, &mut report) };
        (status, report)
    };
    let to = out.0.join("backup");
    assert_eq!(backup(h.0, &to, 8).0, code::BUFFER_TOO_SMALL);
    let (status, report) = backup(h.0, &to, 32);
    assert_eq!((status, report.documents), (code::OK, 40));
    assert_eq!(backup(h.0, &to, 32).0, code::INVALID_ARG);
    let copy = Handle::open(&to);
    assert_eq!(found(copy.0, "belge007"), vec![7]);
    assert_eq!(found(copy.0, "ortak").len(), 40);
    drop(copy);
    drop(h);

    let mut damaged = 0;
    for entry in fs::read_dir(&dir.0).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "fdb") {
            continue;
        }
        let mut bytes = fs::read(&path).unwrap();
        let text = text(7);
        if let Some(at) = (bytes.windows(text.len())).position(|w| w == text.as_bytes()) {
            bytes[at] ^= 1;
            damaged += 1;
            fs::write(&path, bytes).unwrap();
        }
    }
    assert_eq!(damaged, 1);
    let h = Handle::open(&dir.0);
    let (mut mtime, mut size) = (0, 0);
    assert_eq!(
        unsafe { sw_content_doc_stat(h.0, 7, &mut mtime, &mut size) },
        code::DATA_DAMAGED
    );
    assert_eq!(get(h.0, 7).0, code::DATA_DAMAGED);
    assert_eq!(get(h.0, 8).1.1, text(8));
    assert_eq!(
        unsafe { sw_content_doc_stat(h.0, 8, &mut mtime, &mut size) },
        code::OK
    );
    assert_eq!(backup(h.0, &out.0.join("second"), 32).0, code::DATA_DAMAGED);
    // Searches go on without it and say so once.
    for _ in 0..2 {
        let ids = found(h.0, "ortak");
        assert_eq!((ids.len(), ids.contains(&7)), (39, false));
    }
    assert_eq!(check_warning(h.0), session::warning::DOCUMENT_SKIPPED);
    assert_eq!(check_warning(h.0), session::warning::NONE);
    // Writes and the merges they start go on beside the damaged file.
    let mut warned = Vec::new();
    for id in 41..=200 {
        put(h.0, id, &text(id), id as i64);
        if id % 8 == 0 {
            tick_to_idle(h.0);
            warned.push(check_warning(h.0));
        }
    }
    warned.retain(|code| *code != session::warning::NONE);
    assert_eq!(warned, vec![session::warning::MAINTENANCE_LIMITED]);
    assert_eq!(found(h.0, "belge150"), vec![150]);

    let recover = |to: &Path, cap: u32| {
        let (from, to) = (dir.0.to_str().unwrap(), to.to_str().unwrap());
        let mut report = RecoverReportV1 {
            struct_size: 40,
            ..Default::default()
        };
        let (mut ids, mut len) = (vec![0; cap as usize], 9);
        let status = unsafe {
            sw_content_recover(
                from.as_ptr(),
                from.len() as u32,
                to.as_ptr(),
                to.len() as u32,
                &mut report,
                ids.as_mut_ptr(),
                cap,
                &mut len,
            )
        };
        (status, report, ids, len)
    };
    let to = out.0.join("recovered");
    assert_eq!(recover(&to, 4).0, code::LOCKED);
    drop(h);
    let (status, report, ids, len) = recover(&to, 4);
    assert_eq!((status, len, ids[0]), (code::OK, 1, 7));
    assert_eq!((report.documents, report.lost_documents), (199, 1));
    assert_eq!((report.unnamed_damage, report.publication_lost), (0, 0));
    let new = Handle::open(&to);
    assert_eq!(found(new.0, "belge007"), Vec::<u64>::new());
    assert_eq!(found(new.0, "belge150"), vec![150]);
    put(new.0, 7, &text(7), 7);
    assert_eq!(found(new.0, "belge007"), vec![7]);
    drop(new);
    let (status, _, _, len) = recover(&out.0.join("third"), 0);
    assert_eq!((status, len), (code::OK, 1));
}

#[test]
fn relevance_order_before_and_after_ticks_and_with_titles() {
    for flags in [
        0,
        OPEN_DIRECT_COMMITS,
        OPEN_STORE_TITLES,
        OPEN_NO_LARGE_MERGES,
    ] {
        let dir = Temp::new();
        let (status, h) = open_with(&dir.0, flags);
        assert_eq!(status, code::OK, "{}", session::last_error(0));
        let h = Handle(h);
        // `put` titles every document "title-marker".
        put(h.0, 1, "raporlar geldi", 1);
        put(h.0, 2, &format!("rapor {}", "bos ".repeat(600)), 2);
        put(h.0, 3, "rapor geldi", 3);
        put(h.0, 4, "rapor rapor rapor geldi", 4);
        put(h.0, 5, "karapor", 5);
        for maintained in [false, true] {
            if maintained {
                assert_eq!(sw_content_flush(h.0), code::OK);
                tick_to_idle(h.0);
            }
            let search = |q: &str, max: u32, matching: u32| {
                let (status, ids, total, kind) =
                    search_flags(h.0, q, max, matching | ORDER_RELEVANCE, 0);
                assert_eq!(status, code::OK, "{}", session::last_error(h.0));
                (ids, total, kind)
            };
            let context = format!("{flags} {maintained}");
            assert_eq!(search("rapor", 50, MATCH_WORD).0, [4, 3, 2], "{context}");
            assert_eq!(
                search("rapor", 50, MATCH_PREFIX),
                (vec![4, 3, 2, 1], 4, 0),
                "{context}"
            );
            assert_eq!(search("rapor", 2, MATCH_PREFIX), (vec![4, 3], 2, 1));
            let mut all = search("rapor", 50, 0).0;
            assert_eq!(all[..3], [4, 3, 2], "{context}");
            all.sort_unstable();
            assert_eq!(all, [1, 2, 3, 4, 5], "{context}");
            // Two terms inside words.
            for text in ["por", "apo por"] {
                let mut all = search(text, 50, 0).0;
                all.sort_unstable();
                assert_eq!(all, [1, 2, 3, 4, 5], "{text} {context}");
            }
            assert_eq!(search("rapor geldi", 50, MATCH_WORD).0, [4, 3], "{context}");
        }
    }
}
