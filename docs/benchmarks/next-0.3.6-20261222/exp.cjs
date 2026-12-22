const fs=require('fs');const D=process.argv[2];const ed=(f,ps)=>{let s=fs.readFileSync(D+f,'utf8').replace(/\r\n/g,'\n');for(const[a,b,n]of ps){if(s.split(a).length!==(n||1)+1)throw f+(s.split(a).length-1)+a;s=s.split(a).join(b)}fs.writeFileSync(D+f,s)};
ed('/src/segment/words.rs',[[`pub(crate) const FIRST_PAGE_SINGLE_TOKENS: u32 = 64;`,`pub(crate) const FIRST_PAGE_SINGLE_TOKENS: u32 = 64;
/// Experiment.
pub(crate) fn page_tokens() -> usize {
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| std::env::var("PAGE_TOKENS").ok().and_then(|v| v.parse().ok()).unwrap_or(64))
}`],[`FIRST_PAGE_SINGLE_TOKENS as usize`,`page_tokens()`,2]]);
ed('/tools/validation/src/main.rs',[[`        "churn" => perf::churn(`,`        "ram" => perf::ram(&dir),
        "churn" => perf::churn(`]]);
ed('/tools/validation/src/perf.rs',[[`struct Shared {`,`#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Mall([usize; 10]);
unsafe extern "C" {
    fn mallinfo2() -> Mall;
    fn malloc_trim(pad: usize) -> i32;
}
/// Experiment: live heap (used + mmapped) and RSS after each kind of query.
pub fn ram(dir: &str) -> Result<()> {
    let say = |what: &str| {
        let live = |m: Mall| (m.0[7] + m.0[4]) as f64 / 1e6;
        let a = unsafe { mallinfo2() };
        let rss = memory();
        unsafe { malloc_trim(0) };
        println!("{what}: live {:.1} MB, anon {} MB, after trim {} MB", live(a), rss["anon"], memory()["anon"]);
    };
    say("start");
    let db = open(Path::new(dir), false)?;
    say("open");
    let n = 1_000_000;
    for how in [How::Ten, How::Count, How::Prefix, How::Substring, How::Filter, How::Newest] {
        for _ in 0..3 {
            for (_, term, _) in queries(n) {
                std::hint::black_box(db.search(&query_of(&term, how))?);
            }
        }
        say(&format!("{how:?}"));
    }
    drop(db);
    say("closed");
    Ok(())
}

struct Shared {`]]);
