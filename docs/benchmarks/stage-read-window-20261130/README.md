Probes on 0a30077 (temporary patches, not committed), one 50k seed each:

- file-ops-probe.stderr: source write steps (src.create, src.append with
  its frame read-back src.readback and src.sync, src.prefix_crc, src.close,
  src.bytes), index file steps (idx.create, idx.met04_finish, idx.sync,
  idx.rename) and the MET04 sidecar (met04.crc, met04.sync, met04.rename), in
  microseconds; commit and merge builds interleave.
- copy-probe.stderr: per commit, the staged-entry copy into the run source
  summed over its entries: cp.read (one read_at per entry), cp.crc,
  cp.inflate_check (LZ4 inflate and payload check for key and version).

paired/: a windowed stage reader (streamed-window.rs.txt, the tried
streamed.rs; not committed) against 0a30077, one seed per arm per round,
order reversed each round, write-profile phases printed. No measurable
difference; the change was reverted.
