Commit phase probe (temporary eprintln patch, not committed; binaries
ab-probe.exe / ab-probe2.exe built from 6970e8c plus the patch). One 50k seed
each, noisy session, tracing adds overhead: write 13.3-13.5 s against 9.7 s
measured without it. phases.stderr: stage and run split; phases2.stderr: the
prepare step split. In phases2, `stream.*` and `manifest.publish` lines are
printed twice (the patch was applied twice); halve those.
