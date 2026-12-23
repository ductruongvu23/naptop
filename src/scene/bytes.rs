//! Reads numbers out of a file. Files may be cut short or hold nonsense, so every step can fail.

pub struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Reader<'a> {
        Reader { bytes, at: 0 }
    }

    pub fn position(&self) -> usize {
        self.at
    }

    pub fn go_to(&mut self, at: usize) {
        self.at = at;
    }

    pub fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(n)?;
        let part = self.bytes.get(self.at..end)?;
        self.at = end;
        Some(part)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    pub fn u16(&mut self) -> Option<u16> {
        self.array().map(u16::from_le_bytes)
    }

    pub fn u32(&mut self) -> Option<u32> {
        self.array().map(u32::from_le_bytes)
    }

    pub fn i32(&mut self) -> Option<i32> {
        self.array().map(i32::from_le_bytes)
    }

    /// Nonsense counts as zero: a place or a size that is not a number would spread.
    pub fn f32(&mut self) -> Option<f32> {
        let x = f32::from_le_bytes(self.array()?);
        Some(if x.is_finite() { x } else { 0. })
    }

    pub fn floats<const N: usize>(&mut self) -> Option<[f32; N]> {
        let mut all = [0.; N];
        for x in &mut all {
            *x = self.f32()?;
        }
        Some(all)
    }

    /// Bytes up to a zero, which is skipped.
    pub fn word(&mut self) -> Option<&'a [u8]> {
        let n = self.bytes.get(self.at..)?.iter().position(|&b| b == 0)?;
        let word = self.take(n)?;
        self.at += 1;
        Some(word)
    }

    /// Moves behind the next place where these bytes stand.
    pub fn find(&mut self, what: &[u8]) -> Option<()> {
        let n = self.bytes.get(self.at..)?;
        let n = n.windows(what.len()).position(|w| w == what)?;
        self.at += n + what.len();
        Some(())
    }
}
