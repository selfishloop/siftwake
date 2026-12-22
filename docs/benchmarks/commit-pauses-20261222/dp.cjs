const fs=require('fs'),f=process.argv[2]+'/tools/validation/src/perf.rs';let s=fs.readFileSync(f,'utf8').replace(/\r\n/g,'\n');
const i=s.indexOf('impl Engine for Ours');const j=s.indexOf('fn commit',i);const b=s.indexOf('{',s.indexOf('->',j));
s=s.slice(0,b+1)+`
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        use siftwake::diag::DiagnosticInfo;
        self.0.start_write_profile(1)?;
        let before = self.0.content_stats()?.segments;
        let t = Instant::now();
        let r = self.plain_commit(docs);
        let all = ms(t);
        let trace = self.0.take_write_profile();
        if n % 50 == 0 { eprintln!("commit {n} runs {before}"); }
        if all > 220.0 {
            let mut p: Vec<String> = vec![];
            for f in trace.iter().flat_map(|t| &t.frames) { for x in &f.phases { if x.elapsed_ns > 40_000_000 { p.push(format!("{} {}", x.name, x.elapsed_ns / 1_000_000)); } } }
            eprintln!("SLOW commit {n} {all:.0} ms runs {before} -> {} | {}", self.0.content_stats()?.segments, p.join(", "));
        }
        r
    }`+s.slice(b+1);
const k=s.indexOf('{',s.indexOf('fn commit',i));
// move old body to an inherent method
const start=s.indexOf('        r\n    }',i)+'        r\n    }'.length;let d=1,e=start;while(d){const c=s[e++];if(c==='{')d++;if(c==='}')d--}
const body=s.slice(start,e);s=s.slice(0,start)+s.slice(e);
const sig=s.slice(s.indexOf('fn commit',i),k);
s=s.slice(0,i)+'impl Ours {\n    '+sig.replace('fn commit','fn plain_commit')+'{'+body+'\n}\n'+s.slice(i);
fs.writeFileSync(f,s);
