Commit path probe on c80ccd6 (temporary eprintln patch, not committed). One
50k seed each. Lines: `OPROBE <step> <microseconds>` (wtokens, wpostings,
wbytes are counts, not times).

- probe.stderr: steps of the written run's open (lease, binding, paging,
  bind, words, order) and the commit dictionary (wgroups: checkpoint IDs and
  sort; wwrite: the dictionary write).
- probe2.stderr: also wcreate and wsync inside the dictionary write.
- probe3.stderr: also wadv (advancing the word groups) and wloop (the whole
  record loop), with word, posting and byte counts.
- probe4.stderr: also wtail (header write) and wclose (closing the file).
