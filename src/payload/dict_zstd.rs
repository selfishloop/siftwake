//! Zstandard against a run's dictionary, one frame per document. Encoder and
//! decoder state is kept per thread; frames carry no magic, sizes, checksum
//! or dictionary id: the payload head and the record hold what is needed.
use super::Dict;
use std::cell::RefCell;
use zstd_safe::{CCtx, CDict, CParameter, DCtx, DParameter, FrameFormat};

/// Speed and size near the best trade for documents of 300 to 5,000 bytes:
/// level 7 saves 1-7% more for over four times the work.
const LEVEL: i32 = 3;

struct Encoder {
    dict: super::DictKey,
    context: CCtx<'static>,
    // Referenced by `context`, which is dropped first.
    _prepared: CDict<'static>,
}

impl Encoder {
    fn new(dict: &Dict) -> Option<Self> {
        let prepared = CDict::try_create(dict.bytes(), LEVEL)?;
        let mut context = CCtx::try_create()?;
        for parameter in [
            CParameter::Format(FrameFormat::Magicless),
            CParameter::ContentSizeFlag(false),
            CParameter::ChecksumFlag(false),
            CParameter::DictIdFlag(false),
        ] {
            context.set_parameter(parameter).ok()?;
        }
        context.ref_cdict(&prepared).ok()?;
        Some(Self {
            dict: dict.key(),
            context,
            _prepared: prepared,
        })
    }
}

thread_local! {
    /// A merge compresses with one dictionary.
    static ENCODER: RefCell<Option<Encoder>> = const { RefCell::new(None) };
    static DECODER: RefCell<Option<DCtx<'static>>> = const { RefCell::new(None) };
}

/// Appends the frame of `raw` to `out` when it is at most `limit` bytes.
pub(super) fn compress(raw: &[u8], dict: &Dict, limit: usize, out: &mut Vec<u8>) -> bool {
    ENCODER.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.as_ref().is_none_or(|e| e.dict != dict.key()) {
            *slot = None;
            *slot = Encoder::new(dict);
        }
        let Some(encoder) = slot.as_mut() else {
            return false;
        };
        let start = out.len();
        out.resize(start + limit, 0);
        // Fails when the frame does not fit `limit`.
        let written = encoder.context.compress2(&mut out[start..], raw).ok();
        out.truncate(start + written.unwrap_or(0));
        written.is_some()
    })
}

/// Frees this thread's encoder.
pub(super) fn release_encoder() {
    ENCODER.with(|cell| *cell.borrow_mut() = None);
}

/// Decodes a frame into `out`, which it must fill exactly.
pub(super) fn decompress(input: &[u8], dict: &Dict, out: &mut [u8]) -> Option<()> {
    DECODER.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.is_none() {
            let mut context = DCtx::try_create()?;
            let magicless = DParameter::Format(FrameFormat::Magicless);
            context.set_parameter(magicless).ok()?;
            *slot = Some(context);
        }
        let raw = out.len();
        let n = slot
            .as_mut()?
            .decompress_using_ddict(out, input, dict.prepared()?)
            .ok()?;
        (n == raw).then_some(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Small deterministic generator (xorshift).
    struct Rng(u64);
    impl Rng {
        fn below(&mut self, n: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % n as u64) as usize
        }
    }

    fn text(rng: &mut Rng, len: usize) -> Vec<u8> {
        const WORDS: [&str; 8] = [
            "belge ",
            "arama ",
            "sözlük ",
            "ve ",
            "olduğu ",
            "1923 ",
            "\n",
            "Türkiye ",
        ];
        let mut out = Vec::new();
        while out.len() < len {
            match rng.below(8) {
                0 => out.push(rng.below(256) as u8),
                n => out.extend_from_slice(WORDS[(n + rng.below(8)) % 8].as_bytes()),
            }
        }
        out.truncate(len);
        out
    }

    /// Trained on 2,000 short texts, and too few samples to train on.
    fn dictionaries(rng: &mut Rng) -> [Dict; 2] {
        let samples: Vec<_> = (0..2000).map(|_| text(rng, 400)).collect();
        let lengths = vec![400; samples.len()];
        let trained = Dict::trained(&samples.concat(), &lengths).unwrap();
        assert_eq!(trained.bytes()[..4], 0xEC30_A437u32.to_le_bytes());
        let plain = Dict::trained(&samples[..3].concat(), &lengths[..3]).unwrap();
        assert_eq!(plain.bytes(), samples[..3].concat());
        [trained, plain]
    }

    #[test]
    fn documents_of_every_length_read_back_with_either_dictionary() {
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        let dictionaries = dictionaries(&mut rng);
        for round in 0..1500 {
            let dict = &dictionaries[round % 7 / 6];
            let len = match round % 10 {
                0 => rng.below(20),
                1 => rng.below(256 * 1024),
                _ => rng.below(3000),
            };
            let raw = text(&mut rng, len);
            let mut out = b"before".to_vec();
            assert!(compress(&raw, dict, raw.len() + 64, &mut out));
            let frame = &out[6..];
            let mut back = vec![0xaa; raw.len()];
            decompress(frame, dict, &mut back).unwrap();
            assert_eq!(back, raw, "round {round}");
            // The output must be filled exactly.
            back.push(0);
            assert!(decompress(frame, dict, &mut back).is_none());
            if raw.len() > 1 {
                assert!(decompress(frame, dict, &mut back[..raw.len() - 1]).is_none());
            }
            // One byte too few: nothing is appended, and the next one works.
            let mut short = b"before".to_vec();
            assert!(!compress(&raw, dict, frame.len() - 1, &mut short));
            assert_eq!(short, b"before");
        }
        release_encoder();
    }

    #[test]
    fn malformed_frames_are_rejected_without_panicking() {
        let mut rng = Rng(0x2545_f491_4f6c_dd1d);
        let dictionaries = dictionaries(&mut rng);
        let mut refused = 0;
        for round in 0..20_000 {
            let len = 1 + rng.below(1500);
            let raw = text(&mut rng, len);
            let mut frame = Vec::new();
            assert!(compress(&raw, &dictionaries[0], len + 64, &mut frame));
            let dict = &dictionaries[usize::from(round % 9 == 0)];
            match rng.below(3) {
                0 => frame.truncate(rng.below(frame.len())),
                1 => {
                    for _ in 0..1 + rng.below(4) {
                        let at = rng.below(frame.len());
                        frame[at] = rng.below(256) as u8;
                    }
                }
                _ => frame = (0..rng.below(200)).map(|_| rng.below(256) as u8).collect(),
            }
            refused += usize::from(decompress(&frame, dict, &mut vec![0; len]).is_none());
        }
        assert!(refused > 10_000, "{refused}");
    }
}
