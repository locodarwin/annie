//! Deflate, there and back, with its zlib and zip wrappings: for documents that are zip
//! files, pictures and PDF.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

// ---- checksums

pub fn crc32(data: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0u32; 256];
        let mut i = 0;
        while i < 256 {
            let mut c = i as u32;
            let mut bit = 0;
            while bit < 8 {
                c = if c & 1 != 0 {
                    0xEDB8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
                bit += 1;
            }
            table[i] = c;
            i += 1;
        }
        table
    };
    let next = |c: u32, b: &u8| TABLE[((c ^ *b as u32) & 0xFF) as usize] ^ (c >> 8);
    !data.iter().fold(!0, next)
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for chunk in data.chunks(5000) {
        for byte in chunk {
            a += *byte as u32;
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    b << 16 | a
}

// ---- what both ways share

const LENGTHS: [(u16, u8); 29] = [
    (3, 0),
    (4, 0),
    (5, 0),
    (6, 0),
    (7, 0),
    (8, 0),
    (9, 0),
    (10, 0),
    (11, 1),
    (13, 1),
    (15, 1),
    (17, 1),
    (19, 2),
    (23, 2),
    (27, 2),
    (31, 2),
    (35, 3),
    (43, 3),
    (51, 3),
    (59, 3),
    (67, 4),
    (83, 4),
    (99, 4),
    (115, 4),
    (131, 5),
    (163, 5),
    (195, 5),
    (227, 5),
    (258, 0),
];
const DISTANCES: [(u16, u8); 30] = [
    (1, 0),
    (2, 0),
    (3, 0),
    (4, 0),
    (5, 1),
    (7, 1),
    (9, 2),
    (13, 2),
    (17, 3),
    (25, 3),
    (33, 4),
    (49, 4),
    (65, 5),
    (97, 5),
    (129, 6),
    (193, 6),
    (257, 7),
    (385, 7),
    (513, 8),
    (769, 8),
    (1025, 9),
    (1537, 9),
    (2049, 10),
    (3073, 10),
    (4097, 11),
    (6145, 11),
    (8193, 12),
    (12289, 12),
    (16385, 13),
    (24577, 13),
];
/// The order in which the lengths of the codes for code lengths come.
const ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

/// The codes for symbols of these lengths, first bit first as they are written.
fn codes(lengths: &[u8]) -> Vec<u16> {
    let mut counts = [0u16; 16];
    lengths.iter().for_each(|l| counts[*l as usize] += 1);
    counts[0] = 0;
    let mut next = [0u16; 16];
    for bits in 1..16 {
        next[bits] = (next[bits - 1] + counts[bits - 1]) << 1;
    }
    let code = |l: &u8| {
        let code = next[*l as usize];
        next[*l as usize] += (*l > 0) as u16;
        if *l == 0 {
            0
        } else {
            code.reverse_bits() >> (16 - l)
        }
    };
    lengths.iter().map(code).collect()
}

// ---- making it small

struct Bits {
    out: Vec<u8>,
    held: u64,
    count: u32,
}

impl Bits {
    fn put(&mut self, value: u32, bits: u32) {
        self.held |= (value as u64) << self.count;
        self.count += bits;
        while self.count >= 8 {
            self.out.push(self.held as u8);
            self.held >>= 8;
            self.count -= 8;
        }
    }

    fn fill(&mut self) {
        if self.count > 0 {
            self.put(0, 8 - self.count);
        }
    }
}

/// Lengths for a Huffman code of these counts, none over `most`.
fn lengths(counts: &[u32], most: u8) -> Vec<u8> {
    let mut lengths = vec![0u8; counts.len()];
    let used: Vec<usize> = (0..counts.len()).filter(|i| counts[*i] > 0).collect();
    if used.len() < 2 {
        // One code alone still takes a bit.
        used.iter().for_each(|i| lengths[*i] = 1);
        return lengths;
    }
    let mut parents = vec![0usize; used.len() * 2];
    let mut flat = 0;
    loop {
        let weigh = |i: usize| (counts[i] >> flat).max(1);
        let leaves = used.iter().enumerate();
        let mut heap: BinaryHeap<_> = leaves.map(|(n, i)| Reverse((weigh(*i), n))).collect();
        let mut next = used.len();
        while heap.len() > 1 {
            let (Some(Reverse(a)), Some(Reverse(b))) = (heap.pop(), heap.pop()) else {
                break;
            };
            (parents[a.1], parents[b.1]) = (next, next);
            heap.push(Reverse((a.0 + b.0, next)));
            next += 1;
        }
        let root = next - 1;
        let mut depths = vec![0u8; next];
        for n in (0..root).rev() {
            depths[n] = depths[parents[n]].saturating_add(1);
        }
        if depths[..used.len()].iter().all(|d| *d <= most) {
            for (n, i) in used.iter().enumerate() {
                lengths[*i] = depths[n];
            }
            return lengths;
        }
        // With the counts nearer to each other it gets less deep.
        flat += 1;
    }
}

/// A byte by itself, or a length and how far back the same bytes were.
#[derive(Clone, Copy)]
enum Token {
    Byte(u8),
    Back(u16, u16),
}

fn slot(table: &[(u16, u8)], value: u16) -> usize {
    table.partition_point(|(base, _)| *base <= value) - 1
}

fn block(tokens: &[Token], last: bool, bits: &mut Bits) {
    let (mut letters, mut far) = ([0u32; 286], [0u32; 30]);
    letters[256] = 1;
    for token in tokens {
        match token {
            Token::Byte(b) => letters[*b as usize] += 1,
            Token::Back(len, back) => {
                letters[257 + slot(&LENGTHS, *len)] += 1;
                far[slot(&DISTANCES, *back)] += 1;
            }
        }
    }
    let (letters, mut far) = (lengths(&letters, 15), lengths(&far, 15));
    if far.iter().all(|l| *l == 0) {
        far[0] = 1;
    }
    let end = |lengths: &[u8], least: usize| {
        let last = lengths.iter().rposition(|l| *l > 0).map_or(0, |i| i + 1);
        last.max(least)
    };
    let (count, reach) = (end(&letters, 257), end(&far, 1));
    // The lengths, with runs of the same made short.
    let all: Vec<u8> = letters[..count]
        .iter()
        .chain(&far[..reach])
        .copied()
        .collect();
    let mut runs: Vec<(u8, u8, u8)> = Vec::new();
    let mut at = 0;
    while at < all.len() {
        let one = all[at];
        let same = all[at..].iter().take_while(|l| **l == one).count();
        let took = match (one, same) {
            (0, 11..) => {
                let n = same.min(138);
                runs.push((18, (n - 11) as u8, 7));
                n
            }
            (0, 3..) => {
                runs.push((17, (same - 3) as u8, 3));
                same
            }
            (_, 4..) => {
                let n = (same - 1).min(6);
                runs.push((one, 0, 0));
                runs.push((16, (n - 3) as u8, 2));
                n + 1
            }
            _ => {
                runs.push((one, 0, 0));
                1
            }
        };
        at += took;
    }
    let mut counts = [0u32; 19];
    runs.iter().for_each(|r| counts[r.0 as usize] += 1);
    let small = lengths(&counts, 7);
    let shown = ORDER
        .iter()
        .rposition(|i| small[*i] > 0)
        .map_or(4, |i| (i + 1).max(4));

    bits.put(last as u32, 1);
    bits.put(2, 2);
    bits.put(count as u32 - 257, 5);
    bits.put(reach as u32 - 1, 5);
    bits.put(shown as u32 - 4, 4);
    ORDER[..shown]
        .iter()
        .for_each(|i| bits.put(small[*i] as u32, 3));
    let code = codes(&small);
    for (symbol, more, wide) in runs {
        bits.put(code[symbol as usize] as u32, small[symbol as usize] as u32);
        bits.put(more as u32, wide as u32);
    }
    let (letter, away) = (codes(&letters), codes(&far));
    for token in tokens {
        match token {
            Token::Byte(b) => bits.put(letter[*b as usize] as u32, letters[*b as usize] as u32),
            Token::Back(len, back) => {
                let i = slot(&LENGTHS, *len);
                bits.put(letter[257 + i] as u32, letters[257 + i] as u32);
                bits.put((len - LENGTHS[i].0) as u32, LENGTHS[i].1 as u32);
                let i = slot(&DISTANCES, *back);
                bits.put(away[i] as u32, far[i] as u32);
                bits.put((back - DISTANCES[i].0) as u32, DISTANCES[i].1 as u32);
            }
        }
    }
    bits.put(letter[256] as u32, letters[256] as u32);
}

/// The data, deflated.
pub fn deflate(data: &[u8]) -> Vec<u8> {
    const WINDOW: usize = 32_768;
    const TRIES: usize = 48;
    let mut bits = Bits {
        out: Vec::with_capacity(data.len() / 2 + 16),
        held: 0,
        count: 0,
    };
    let hash = |at: usize| {
        let three = u32::from_le_bytes([data[at], data[at + 1], data[at + 2], 0]);
        (three.wrapping_mul(0x9E37_79B1) >> 17) as usize
    };
    // Where three bytes with each hash were last, and before that, plus one.
    let mut heads = vec![0u32; 1 << 15];
    let mut before = vec![0u32; WINDOW];
    let find = |at: usize, heads: &[u32], before: &[u32]| -> (usize, usize) {
        if at + 3 > data.len() {
            return (0, 0);
        }
        let most = (data.len() - at).min(258);
        let (mut best, mut back) = (2, 0);
        let mut from = heads[hash(at)] as usize;
        for _ in 0..TRIES {
            if from == 0 || at - (from - 1) > WINDOW - 1 {
                break;
            }
            let there = from - 1;
            if data[there + best.min(most - 1)] == data[at + best.min(most - 1)] {
                let same = data[there..].iter().zip(&data[at..at + most]);
                let len = same.take_while(|(a, b)| a == b).count();
                if len > best {
                    (best, back) = (len, at - there);
                    if len == most {
                        break;
                    }
                }
            }
            let next = before[there % WINDOW] as usize;
            if next >= from {
                break;
            }
            from = next;
        }
        if back == 0 { (0, 0) } else { (best, back) }
    };
    let mut tokens = Vec::new();
    let mut at = 0;
    let note = |at: usize, heads: &mut [u32], before: &mut [u32]| {
        if at + 3 <= data.len() {
            let h = hash(at);
            before[at % WINDOW] = heads[h];
            heads[h] = at as u32 + 1;
        }
    };
    let mut ready = None;
    while at < data.len() {
        let (len, back) = ready.take().unwrap_or_else(|| find(at, &heads, &before));
        note(at, &mut heads, &mut before);
        if len < 3 {
            tokens.push(Token::Byte(data[at]));
            at += 1;
        } else {
            // One that begins a byte later can be longer.
            let later = if len < 32 {
                find(at + 1, &heads, &before)
            } else {
                (0, 0)
            };
            if later.0 > len {
                tokens.push(Token::Byte(data[at]));
                at += 1;
                ready = Some(later);
            } else {
                tokens.push(Token::Back(len as u16, back as u16));
                (at + 1..at + len).for_each(|i| note(i, &mut heads, &mut before));
                at += len;
            }
        }
        if tokens.len() >= 40_000 {
            block(&tokens, false, &mut bits);
            tokens.clear();
        }
    }
    block(&tokens, true, &mut bits);
    bits.fill();
    bits.out
}

/// With the header and the sum that PNG and PDF want around it.
pub fn zlib(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x9C];
    out.extend(deflate(data));
    out.extend(adler32(data).to_be_bytes());
    out
}

// ---- and back

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
    held: u32,
    count: u32,
}

impl Reader<'_> {
    fn bits(&mut self, count: u32) -> Option<u32> {
        while self.count < count {
            self.held |= (*self.data.get(self.at)? as u32) << self.count;
            self.at += 1;
            self.count += 8;
        }
        let value = self.held & ((1u32 << count) - 1);
        self.held >>= count;
        self.count -= count;
        Some(value)
    }
}

/// A Huffman code to read: how many codes there are of each length, and their symbols.
struct Code {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl Code {
    fn new(lengths: &[u8]) -> Code {
        let mut counts = [0u16; 16];
        lengths.iter().for_each(|l| counts[*l as usize] += 1);
        counts[0] = 0;
        let mut symbols: Vec<u16> = (0..lengths.len() as u16).collect();
        symbols.retain(|s| lengths[*s as usize] > 0);
        symbols.sort_by_key(|s| lengths[*s as usize]);
        Code { counts, symbols }
    }

    fn read(&self, bits: &mut Reader) -> Option<u16> {
        let (mut code, mut first, mut at) = (0i32, 0i32, 0i32);
        for count in &self.counts[1..] {
            let count = *count as i32;
            code |= bits.bits(1)? as i32;
            if code - first < count {
                return self.symbols.get((at + code - first) as usize).copied();
            }
            at += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        None
    }
}

/// What was deflated, if it is whole and no longer than `most`.
pub fn inflate(data: &[u8], most: usize) -> Option<Vec<u8>> {
    let mut bits = Reader {
        data,
        at: 0,
        held: 0,
        count: 0,
    };
    let mut out: Vec<u8> = Vec::new();
    loop {
        let last = bits.bits(1)? == 1;
        let (letters, far) = match bits.bits(2)? {
            0 => {
                (bits.held, bits.count) = (0, 0);
                let len = bits.data.get(bits.at..bits.at + 2)?;
                let len = u16::from_le_bytes([len[0], len[1]]) as usize;
                bits.at += 4;
                out.extend(bits.data.get(bits.at..bits.at + len)?);
                bits.at += len;
                if out.len() > most {
                    return None;
                }
                if last {
                    return Some(out);
                }
                continue;
            }
            1 => {
                let mut lengths = [8u8; 288];
                lengths[144..256].fill(9);
                lengths[256..280].fill(7);
                (Code::new(&lengths), Code::new(&[5; 30]))
            }
            2 => {
                let count = bits.bits(5)? as usize + 257;
                let reach = bits.bits(5)? as usize + 1;
                let shown = bits.bits(4)? as usize + 4;
                let mut small = [0u8; 19];
                for i in &ORDER[..shown] {
                    small[*i] = bits.bits(3)? as u8;
                }
                let small = Code::new(&small);
                let mut lengths: Vec<u8> = Vec::new();
                while lengths.len() < count + reach {
                    let (what, times) = match small.read(&mut bits)? {
                        16 => (*lengths.last()?, bits.bits(2)? + 3),
                        17 => (0, bits.bits(3)? + 3),
                        18 => (0, bits.bits(7)? + 11),
                        length => (length as u8, 1),
                    };
                    lengths.extend(std::iter::repeat_n(what, times as usize));
                }
                let far = lengths.get(count..count + reach)?;
                (Code::new(&lengths[..count]), Code::new(far))
            }
            _ => return None,
        };
        loop {
            match letters.read(&mut bits)? {
                byte @ 0..256 => out.push(byte as u8),
                256 => break,
                symbol => {
                    let (base, more) = *LENGTHS.get(symbol as usize - 257)?;
                    let len = base as usize + bits.bits(more as u32)? as usize;
                    let (base, more) = *DISTANCES.get(far.read(&mut bits)? as usize)?;
                    let back = base as usize + bits.bits(more as u32)? as usize;
                    let from = out.len().checked_sub(back)?;
                    for i in from..from + len {
                        out.push(out[i]);
                    }
                }
            }
            if out.len() > most {
                return None;
            }
        }
        if last {
            return Some(out);
        }
    }
}

// ---- zip files

/// A zip file being written.
#[derive(Default)]
pub struct Zip {
    out: Vec<u8>,
    list: Vec<u8>,
    count: u16,
}

impl Zip {
    /// Puts a file in as it is. EPUB and ODT want their first one so.
    pub fn store(&mut self, name: &str, data: &[u8]) {
        self.put(name, data, data, 0);
    }

    pub fn add(&mut self, name: &str, data: &[u8]) {
        let small = deflate(data);
        match small.len() < data.len() {
            true => self.put(name, data, &small, 8),
            false => self.store(name, data),
        }
    }

    fn put(&mut self, name: &str, data: &[u8], held: &[u8], how: u16) {
        let mut head = Vec::new();
        // Names are UTF-8; the time is the first there is, the start of 1980.
        for number in [20u16, 0x0800, how, 0, 0x21] {
            head.extend(number.to_le_bytes());
        }
        for number in [crc32(data), held.len() as u32, data.len() as u32] {
            head.extend(number.to_le_bytes());
        }
        head.extend((name.len() as u16).to_le_bytes());
        head.extend([0; 2]);
        let at = self.out.len() as u32;
        self.out.extend(b"PK\x03\x04");
        self.out.extend(&head);
        self.out.extend(name.as_bytes());
        self.out.extend(held);
        self.list.extend(b"PK\x01\x02\x14\0");
        self.list.extend(&head);
        self.list.extend([0; 10]);
        self.list.extend(at.to_le_bytes());
        self.list.extend(name.as_bytes());
        self.count += 1;
    }

    pub fn finish(mut self) -> Vec<u8> {
        let at = self.out.len() as u32;
        self.out.extend(&self.list);
        self.out.extend(b"PK\x05\x06\0\0\0\0");
        self.out.extend(self.count.to_le_bytes());
        self.out.extend(self.count.to_le_bytes());
        self.out.extend((self.list.len() as u32).to_le_bytes());
        self.out.extend(at.to_le_bytes());
        self.out.extend([0; 2]);
        self.out
    }
}

/// The files in a zip file, each read when it is asked for.
pub struct Unzip<'a> {
    data: &'a [u8],
    files: Vec<(String, u16, usize, usize, usize)>,
}

impl<'a> Unzip<'a> {
    pub fn new(data: &'a [u8]) -> Option<Unzip<'a>> {
        let short = |at: usize| Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?));
        let long = |at: usize| {
            let four = data.get(at..at + 4)?.try_into().ok()?;
            Some(u32::from_le_bytes(four) as usize)
        };
        let from = data.len().saturating_sub(66_000);
        let end = from + data[from..].windows(4).rposition(|w| w == b"PK\x05\x06")?;
        let mut at = long(end + 16)?;
        let mut files = Vec::new();
        for _ in 0..short(end + 10)? {
            if data.get(at..at + 4)? != b"PK\x01\x02" {
                return None;
            }
            let (name, more, said) = (short(at + 28)?, short(at + 30)?, short(at + 32)?);
            let name = data.get(at + 46..at + 46 + name as usize)?;
            let words = String::from_utf8_lossy(name).replace('\\', "/");
            files.push((
                words,
                short(at + 10)?,
                long(at + 20)?,
                long(at + 24)?,
                long(at + 42)?,
            ));
            at += 46 + name.len() + more as usize + said as usize;
        }
        Some(Unzip { data, files })
    }

    #[cfg(test)]
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.files.iter().map(|f| f.0.as_str())
    }

    pub fn read(&self, name: &str) -> Option<Vec<u8>> {
        // No document has a part this large, but a trap might.
        const MOST: usize = 400 << 20;
        let (_, how, held, size, at) = self.files.iter().find(|f| f.0 == name)?;
        let short = |at: usize| {
            Some(u16::from_le_bytes(
                self.data.get(at..at + 2)?.try_into().ok()?,
            ))
        };
        let from = at + 30 + short(at + 26)? as usize + short(at + 28)? as usize;
        let data = self.data.get(from..from + held)?;
        match how {
            0 => Some(data.to_vec()),
            8 => inflate(data, (*size).min(MOST)),
            _ => None,
        }
    }

    pub fn text(&self, name: &str) -> Option<String> {
        let data = self.read(name)?;
        let data = data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&data);
        Some(String::from_utf8_lossy(data).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        let mut noise = Vec::new();
        let mut n = 1u32;
        for i in 0..200_000u32 {
            n = n.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            noise.push(if i % 7 < 4 {
                (n >> 16) as u8
            } else {
                (i / 900) as u8
            });
        }
        let words = include_str!("flate.rs").repeat(4).into_bytes();
        for data in [
            &b""[..],
            b"a",
            b"aaaaaaaaaaaaaaaaaaaaaaaaaaa",
            &noise,
            &words,
            &[7; 70_000],
        ] {
            let small = deflate(data);
            assert!(
                inflate(&small, data.len()).as_deref() == Some(data),
                "{}",
                data.len()
            );
            assert!(small.len() <= data.len() + data.len() / 50 + 20);
            // Cut off, it says so.
            assert!(data.len() < 2 || inflate(&small[..small.len() / 2], data.len()).is_none());
        }
        assert!(deflate(&words).len() < words.len() / 10);
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
    }

    #[test]
    fn files_in_a_zip() {
        let mut zip = Zip::default();
        zip.store("mimetype", b"x/y");
        zip.add("a/é.txt", "hello ".repeat(50).as_bytes());
        let data = zip.finish();
        if let Ok(path) = std::env::var("ANNIE_ZIP") {
            std::fs::write(path, &data).unwrap();
        }
        let zip = Unzip::new(&data).unwrap();
        assert_eq!(zip.names().collect::<Vec<_>>(), ["mimetype", "a/é.txt"]);
        assert_eq!(zip.text("a/é.txt").unwrap(), "hello ".repeat(50));
        assert_eq!(zip.read("mimetype").unwrap(), b"x/y");
        assert!(zip.read("no").is_none());
    }
}
