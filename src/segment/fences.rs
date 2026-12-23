//! First and last term of every term page, in one buffer: a large run has
//! thousands of pages, and two `Term`s of separate strings for each of them
//! were most of the memory of an open database.
use super::{Error, Result, Term, compact};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Page {
    pub offset: u64,
    pub len: usize,
    pub count: usize,
    pub max_count: u32,
    pub checksum: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Place {
    /// Where the first and the last term start in `terms`; the last one ends
    /// where the next page starts.
    first: u32,
    last: u32,
    page: Page,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Fences {
    /// Terms in the SEG05 encoding.
    terms: Vec<u8>,
    places: Vec<Place>,
}

impl Fences {
    pub fn len(&self) -> usize {
        self.places.len()
    }
    pub fn page(&self, n: usize) -> Page {
        self.places[n].page
    }
    pub fn pages(&self) -> impl Iterator<Item = Page> + '_ {
        self.places.iter().map(|p| p.page)
    }
    pub fn set_checksum(&mut self, n: usize, checksum: u32) {
        self.places[n].page.checksum = checksum;
    }
    fn position(&self) -> Result<u32> {
        u32::try_from(self.terms.len())
            .map_err(|_| Error::Corrupt("term page boundaries length".into()))
    }
    /// A page of its own after the others.
    pub fn push(&mut self, first: &Term, last: &Term, page: Page) -> Result<()> {
        let start = self.position()?;
        compact::write_term(&mut self.terms, first)?;
        let place = Place {
            first: start,
            last: self.position()?,
            page,
        };
        compact::write_term(&mut self.terms, last)?;
        self.places.push(place);
        Ok(())
    }
    /// The last page, to grow it by an entry whose term follows its others.
    pub fn grow(&mut self, last: &Term, change: impl FnOnce(&mut Page)) -> Result<()> {
        let place = self.places.last_mut().expect("a page to grow");
        self.terms.truncate(place.last as usize);
        change(&mut place.page);
        compact::write_term(&mut self.terms, last)
    }
    /// The encoded first and last term of a page.
    pub fn terms(&self, n: usize) -> (&[u8], &[u8]) {
        let place = &self.places[n];
        let end = self
            .places
            .get(n + 1)
            .map_or(self.terms.len(), |p| p.first as usize);
        let (first, last) = (place.first as usize, place.last as usize);
        (&self.terms[first..last], &self.terms[last..end])
    }
    /// Pages whose first term is not after `term`.
    pub fn up_to(&self, term: &Term) -> usize {
        let (mut low, mut high) = (0, self.len());
        while low < high {
            let at = low + (high - low) / 2;
            if compact::compare(self.terms(at).0, term).is_le() {
                low = at + 1;
            } else {
                high = at;
            }
        }
        low
    }
    /// The only page that can hold `term`.
    pub fn holding(&self, term: &Term) -> Option<usize> {
        let page = self.up_to(term).checked_sub(1)?;
        compact::compare(self.terms(page).1, term)
            .is_ge()
            .then_some(page)
    }
    pub fn shrink_to_fit(&mut self) {
        self.terms.shrink_to_fit();
        self.places.shrink_to_fit();
    }
    pub fn capacity_bytes(&self) -> usize {
        self.terms.capacity() + self.places.capacity() * std::mem::size_of::<Place>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Key;

    /// Encoded terms compare as the terms themselves, of every kind and with
    /// strings that are prefixes of each other or not ASCII; the search over
    /// pages finds what a search over the terms finds.
    #[test]
    fn encoded_terms_order_and_search_as_the_terms_do() {
        let parts = ["", "a", "a\0", "aa", "ab", "b", "z", "ı", "ş", "東京", "🦀"];
        let mut terms = Vec::new();
        for a in parts {
            terms.push(Term::Scope(a.into()));
            for b in parts {
                terms.push(Term::Collection(a.into(), b.into()));
                terms.push(Term::Gram(a.into(), b.into()));
                for c in ["", "a", "ab", "ş"] {
                    terms.push(Term::Exact("s".into(), a.into(), b.into(), c.into()));
                    terms.push(Term::Link(Key::new(a, b, c)));
                }
                for n in [i64::MIN, -256, -1, 0, 1, 255, 256, i64::MAX] {
                    terms.push(Term::Numeric("s".into(), a.into(), b.into(), n));
                }
            }
        }
        terms.sort();
        let mut encoded = Vec::new();
        for term in &terms {
            super::super::encode_term(term, &mut encoded).unwrap();
            for other in terms.iter().step_by(7).chain([term]) {
                let got = compact::compare(&encoded, other);
                assert_eq!(got, term.cmp(other), "{term:?} {other:?}");
            }
        }
        // Pages of every second term, 1..=5 of them: the others are absent.
        let mut fences = Fences::default();
        let mut plain: Vec<(Term, Term)> = Vec::new();
        let mut left = 0;
        for (n, term) in terms.iter().step_by(2).enumerate() {
            if left == 0 {
                left = n % 5 + 1;
                let page = Page {
                    offset: n as u64,
                    len: n,
                    count: 1,
                    max_count: 1,
                    checksum: 0,
                };
                fences.push(term, term, page).unwrap();
                plain.push((term.clone(), term.clone()));
            } else {
                fences.grow(term, |p| p.count += 1).unwrap();
                plain.last_mut().unwrap().1 = term.clone();
            }
            left -= 1;
        }
        assert_eq!(fences.len(), plain.len());
        for term in &terms {
            let up_to = plain.partition_point(|p| p.0 <= *term);
            assert_eq!(fences.up_to(term), up_to);
            let holding = up_to.checked_sub(1).filter(|&n| *term <= plain[n].1);
            assert_eq!(fences.holding(term), holding);
        }
    }
}
