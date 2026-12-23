//! Consecutive staged groups preserve ID order and bound open readers to 32.
use super::*;

pub(super) fn collapse(spills: &mut Spills) -> Result<()> {
    while spills.spools.len() > 32 {
        let mut inputs = std::mem::take(&mut spills.spools).into_iter();
        loop {
            // Files of a group go away once their stage is written.
            let mut group: Vec<_> = inputs.by_ref().take(32).collect();
            if group.is_empty() {
                break;
            }
            let mut out = Output::new(spills.spool("spill-stage", 0));
            let mut merge = Merge::new(&mut group)?;
            while let Some((term, count)) = merge.next()? {
                encode_term(&term, &mut spills.term)?;
                out.start(&spills.term, count)?;
                merge.ids(|ids| out.ids(ids))?;
            }
            drop(merge);
            let keep = spills.files() < KEPT_FILES;
            spills.spools.push(out.finish(keep)?);
        }
    }
    Ok(())
}
