Open probe (temporary eprintln patch, not committed). One 50k seed each.

- probe.stderr (ab-openprobe.exe): first version of the change, which opened
  the written index file again (`File::open`). Per index: `OPENPROBE <records>
  <builder-state open us> <open_written us>`. The builder-state open was the
  first open of the freshly written file and paid ~11 ms per commit; the
  directory-parsing open after it, on the same file, ~1.5 ms.
- probe2.stderr (ab-openprobe2.exe): final version, the writers' handles are
  kept. Builder-state open: 5 ms over 133 opens; `open_written` (now the first
  fresh open) 1874 ms. `SOURCEPROBE <us>`: run source lease open, 152 ms total.
