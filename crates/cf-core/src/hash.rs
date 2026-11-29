use std::io::Read;

use crate::error::Result;

/// BLAKE3 of everything `r` yields, as lowercase hex, plus the byte count.
pub fn hash_reader(r: impl Read) -> Result<(String, u64)> {
    let mut counter = Counting { inner: r, n: 0 };
    let mut h = blake3::Hasher::new();
    h.update_reader(&mut counter)?;
    Ok((h.finalize().to_hex().to_string(), counter.n))
}

struct Counting<R> {
    inner: R,
    n: u64,
}

impl<R: Read> Read for Counting<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let k = self.inner.read(buf)?;
        self.n += k as u64;
        Ok(k)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn hashes_known_value() {
        let (h, n) = super::hash_reader(&b"abc"[..]).unwrap();
        assert_eq!(n, 3);
        assert_eq!(h, blake3::hash(b"abc").to_hex().to_string());
    }
}
