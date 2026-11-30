Commit phase probe on 6415535 (temporary patch, not committed). One 50k
seed each. Lines: `OPROBE <phase> <microseconds>`.

- phases.stderr: every write-profile phase printed (stream.*, merge.*,
  manifest.*), plus the run write split into run.source, run.builder,
  run.prepare (run.finish_delta, run.words_wait) and run.open.
- intake.stderr: the same, plus per commit the intake loop summed over its
  documents: in.version (version lookup), in.push (staging one entry), and
  inside push in.entry (encode and LZ4), in.add_builder (index after the
  small allowance) and in.write (seek and write of the entry to the stage
  file).
