//! Where a merge or rewrite took each slot of its output from. The worker
//! knows it from its own pass over the keys; with it, publishing the output
//! carries the visibility of its inputs over without reading a key.
use super::*;

pub(super) struct Origins {
    /// The input each output slot came from. An input's slots keep their order.
    from: Vec<u8>,
    /// The slots kept, for each input.
    kept: Vec<Vec<u64>>,
}
impl Origins {
    /// An output without slots of `inputs`; `keep` adds them.
    pub(super) fn new(inputs: &[Run]) -> Self {
        let kept = inputs.iter().map(|r| vec![0; r.index.len().div_ceil(64)]);
        Self {
            from: Vec::new(),
            kept: kept.collect(),
        }
    }
    /// The next output slot comes from `slot` of input `n`.
    pub(super) fn keep(&mut self, n: usize, slot: u32) {
        // More inputs than a merge ever takes: `carry` finds the slots of the
        // later ones missing and leaves the masks to the key comparison.
        self.from.push(u8::try_from(n).unwrap_or(u8::MAX));
        self.kept[n][slot as usize / 64] |= 1 << (slot % 64);
    }
    /// The hidden slots of the output (`len` slots), from the hidden slots of
    /// its inputs. A kept slot stays as it was. One left out must have been
    /// hidden, or be a deletion, which the worker leaves out only when no
    /// older run has its key: then no other run's mask changes either. None
    /// when that does not hold.
    pub(super) fn carry(&self, inputs: &[Run], old: &[Vec<u64>], len: usize) -> Option<Vec<u64>> {
        if self.from.len() != len || self.kept.len() != inputs.len() {
            return None;
        }
        for ((run, kept), old) in inputs.iter().zip(&self.kept).zip(old) {
            if run.index.len().div_ceil(64) != kept.len() || old.len() != kept.len() {
                return None;
            }
            for slot in 0..run.index.len() {
                let bit = 1u64 << (slot % 64);
                if (kept[slot / 64] | old[slot / 64]) & bit == 0 && !run.index.deleted(slot as u32)
                {
                    return None;
                }
            }
        }
        let mut next: Vec<_> = self.kept.iter().map(|kept| slots(kept)).collect();
        let mut mask = vec![0u64; len.div_ceil(64)];
        for (output, &n) in self.from.iter().enumerate() {
            let slot = next.get_mut(n as usize)?.next()?;
            if old[n as usize][slot / 64] & (1 << (slot % 64)) != 0 {
                mask[output / 64] |= 1 << (output % 64);
            }
        }
        next.iter_mut().all(|n| n.next().is_none()).then_some(mask)
    }
}
/// The set bits, ascending.
fn slots(bits: &[u64]) -> impl Iterator<Item = usize> + '_ {
    bits.iter().enumerate().flat_map(|(at, &word)| {
        std::iter::successors((word != 0).then_some(word), |w| {
            let rest = w & (w - 1);
            (rest != 0).then_some(rest)
        })
        .map(move |w| at * 64 + w.trailing_zeros() as usize)
    })
}
