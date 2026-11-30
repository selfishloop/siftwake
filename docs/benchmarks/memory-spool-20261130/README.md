- finish-delta-probe.stderr: c5bde95 with a temporary patch (not committed)
  printing the steps of the index build: fd.visit (terms and postings),
  fd.terms (count), fd.records and fd.postings (directory from the spools),
  fd.crc, fd.bytes (index size), fd.sync, fd.open (in microseconds). Commit
  and merge builds interleave.
- paired/: one 50k seed per arm per round, order reversed each round, every
  write-profile phase printed to stderr (the print is the only change).
  base: c5bde95; new: builder spools kept in memory up to 128 KiB.
