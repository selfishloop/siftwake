import fs from 'node:fs';
const root = process.argv[2];
const sub = (f, a, b) => { const p = root + '/' + f; const t = fs.readFileSync(p, 'utf8').split(String.fromCharCode(13, 10)).join(String.fromCharCode(10)); if (!t.includes(a)) throw new Error(f + ': ' + a.slice(0, 50)); fs.writeFileSync(p, t.replace(a, b)); };
const mark = (n) => `eprintln!("PHASE ${n} {}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_micros());`;
sub('src/engine.rs', `    pub fn maintain_idle(&mut self) -> Result<Stats> {
        self.flush()?;
        self.wait_for_compaction()?;
        while self.start_compaction()? {
            self.wait_for_compaction()?;
        }
        self.collect_finished_derived()?;`, `    pub fn maintain_idle(&mut self) -> Result<Stats> {
        ${mark('start')}
        self.flush()?;
        self.wait_for_compaction()?;
        ${mark('flushed')}
        while self.start_compaction()? {
            ${mark('compaction-started')}
            self.wait_for_compaction()?;
            ${mark('compaction-done')}
        }
        self.collect_finished_derived()?;`);
sub('src/engine.rs', `        self.refresh_snapshots()?;
        // The strict per-run check also seals runs that have no seal yet.
        {
            self.check_integrity_sealing(true)?;
        }`, `        self.refresh_snapshots()?;
        ${mark('published')}
        // The strict per-run check also seals runs that have no seal yet.
        {
            self.check_integrity_sealing(true)?;
        }
        ${mark('sealed')}`);
sub('src/engine.rs', `        self.start_derived_background()?;
        self.stats()`, `        ${mark('collected')}
        self.start_derived_background()?;
        ${mark('derived-started')}
        self.stats()`);
sub('tools/native_tantivy/src/main.rs', `    let segments = if arm.is_fdb() {
        let mut db = open_db(arm, path)?;
        let stats = db.maintain_idle()?;
        db.wait_for_derived_indexes()?;`, `    std::thread::spawn(|| loop {
        let v = memory();
        eprintln!("MEM {} {}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_micros(), v["private_bytes"]);
        std::thread::sleep(std::time::Duration::from_millis(2));
    });
    let segments = if arm.is_fdb() {
        ${mark('open')}
        let mut db = open_db(arm, path)?;
        ${mark('opened')}
        let stats = db.maintain_idle()?;
        db.wait_for_derived_indexes()?;
        ${mark('derived-done')}`);
