//! Lobby messages as bytes: numbers little-endian, text as a length and its
//! UTF-8, maps as a count and their pairs.

use std::collections::BTreeMap;

#[derive(Default)]
pub(crate) struct Writer(pub Vec<u8>);

impl Writer {
    pub fn u8(&mut self, value: u8) -> &mut Self {
        self.0.push(value);
        self
    }

    pub fn u16(&mut self, value: u16) -> &mut Self {
        self.0.extend_from_slice(&value.to_le_bytes());
        self
    }

    pub fn u64(&mut self, value: u64) -> &mut Self {
        self.0.extend_from_slice(&value.to_le_bytes());
        self
    }

    /// Text of up to 65535 bytes; longer is cut, which the limits never let happen.
    pub fn text(&mut self, text: &str) -> &mut Self {
        let bytes = &text.as_bytes()[..text.len().min(u16::MAX as usize)];
        self.u16(bytes.len() as u16);
        self.0.extend_from_slice(bytes);
        self
    }

    pub fn map(&mut self, map: &BTreeMap<String, String>) -> &mut Self {
        self.u16(map.len() as u16);
        for (key, value) in map {
            self.text(key).text(value);
        }
        self
    }
}

pub(crate) struct Reader<'a>(pub &'a [u8]);

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        if self.0.len() < n {
            return None;
        }
        let (taken, rest) = self.0.split_at(n);
        self.0 = rest;
        Some(taken)
    }

    pub fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    pub fn u16(&mut self) -> Option<u16> {
        self.take(2).map(|b| u16::from_le_bytes([b[0], b[1]]))
    }

    pub fn u64(&mut self) -> Option<u64> {
        self.take(8).map(|b| u64::from_le_bytes(b.try_into().expect("8 bytes")))
    }

    pub fn text(&mut self) -> Option<String> {
        let len = self.u16()? as usize;
        String::from_utf8(self.take(len)?.to_vec()).ok()
    }

    pub fn map(&mut self) -> Option<BTreeMap<String, String>> {
        let count = self.u16()?;
        let mut map = BTreeMap::new();
        for _ in 0..count {
            let key = self.text()?;
            map.insert(key, self.text()?);
        }
        Some(map)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_reads_back() {
        let map: BTreeMap<String, String> = [("mode".to_string(), "coöp".to_string())].into();
        let mut w = Writer::default();
        w.u8(7).u16(300).u64(u64::MAX - 1).text("héllo").map(&map);
        let mut r = Reader(&w.0);
        assert_eq!(r.u8(), Some(7));
        assert_eq!(r.u16(), Some(300));
        assert_eq!(r.u64(), Some(u64::MAX - 1));
        assert_eq!(r.text().as_deref(), Some("héllo"));
        assert_eq!(r.map(), Some(map));
        assert_eq!(r.u8(), None, "nothing past the end");
        assert_eq!(Reader(&w.0[..5]).u64(), None, "short reads fail rather than panic");
    }
}
