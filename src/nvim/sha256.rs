//! FIPS-180-2 compliant SHA-256 implementation.
//!
//! Neovim's streaming/padding semantics with RustCrypto block compression and
//! runtime-selected hardware acceleration (portable software fallback).
#![forbid(unsafe_code)]

pub const SHA256_BUFFER_SIZE: usize = 64;
pub const SHA256_SUM_SIZE: usize = 32;

const INITIAL_STATE: [u32; 8] = [
    0x6A09_E667,
    0xBB67_AE85,
    0x3C6E_F372,
    0xA54F_F53A,
    0x510E_527F,
    0x9B05_688C,
    0x1F83_D9AB,
    0x5BE0_CD19,
];

static SHA256_PADDING: [u8; SHA256_BUFFER_SIZE] = {
    let mut pad = [0u8; SHA256_BUFFER_SIZE];
    pad[0] = 0x80;
    pad
};

const HEX_DIGITS: &[u8; 16] = b"0123456789abcdef";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContextSha256 {
    pub total: [u32; 2],
    pub state: [u32; 8],
    pub buffer: [u8; SHA256_BUFFER_SIZE],
}

impl Default for ContextSha256 {
    fn default() -> Self {
        Self::new()
    }
}

impl ContextSha256 {
    #[inline]
    pub const fn new() -> Self {
        Self {
            total: [0, 0],
            state: INITIAL_STATE,
            buffer: [0; SHA256_BUFFER_SIZE],
        }
    }

    pub fn update(&mut self, mut input: &[u8]) {
        let length = input.len();
        if length == 0 {
            return;
        }

        let mut left = (self.total[0] as usize) & (SHA256_BUFFER_SIZE - 1);

        self.total[0] = self.total[0].wrapping_add(length as u32);
        if (self.total[0] as usize) < length {
            self.total[1] = self.total[1].wrapping_add(1);
        }

        let fill = SHA256_BUFFER_SIZE - left;

        if left != 0 && input.len() >= fill {
            self.buffer[left..left + fill].copy_from_slice(&input[..fill]);
            let block = self.buffer;
            sha2::block_api::compress256(&mut self.state, std::slice::from_ref(&block));
            input = &input[fill..];
            left = 0;
        }

        let (blocks, rest) = input.as_chunks::<SHA256_BUFFER_SIZE>();
        if !blocks.is_empty() {
            // RustCrypto detects SHA instructions at runtime and falls back to
            // portable Rust. Preserve our buffering, padding and digest format.
            sha2::block_api::compress256(&mut self.state, blocks);
        }
        input = rest;

        if !input.is_empty() {
            self.buffer[left..left + input.len()].copy_from_slice(input);
        }
    }

    pub fn finish_into(&mut self, digest: &mut [u8; SHA256_SUM_SIZE]) {
        let high = (self.total[0] >> 29) | (self.total[1] << 3);
        let low = self.total[0] << 3;

        let mut msglen = [0u8; 8];
        msglen[0..4].copy_from_slice(&high.to_be_bytes());
        msglen[4..8].copy_from_slice(&low.to_be_bytes());

        let last = (self.total[0] & 0x3F) as usize;
        let padn = if last < 56 { 56 - last } else { 120 - last };

        self.update(&SHA256_PADDING[..padn]);
        self.update(&msglen);

        for (i, word) in self.state.iter().enumerate() {
            digest[i * 4..(i + 1) * 4].copy_from_slice(&word.to_be_bytes());
        }
    }

    pub fn finish(&mut self) -> [u8; SHA256_SUM_SIZE] {
        let mut digest = [0u8; SHA256_SUM_SIZE];
        self.finish_into(&mut digest);
        digest
    }
}

#[inline]
pub fn digest_to_hex(digest: &[u8; SHA256_SUM_SIZE]) -> [u8; SHA256_BUFFER_SIZE] {
    let mut out = [0u8; SHA256_BUFFER_SIZE];
    for (j, &byte) in digest.iter().enumerate() {
        out[j * 2] = HEX_DIGITS[(byte >> 4) as usize];
        out[j * 2 + 1] = HEX_DIGITS[(byte & 0x0F) as usize];
    }
    out
}

pub fn sha256_hex(buf: &[u8], salt: Option<&[u8]>) -> [u8; SHA256_BUFFER_SIZE] {
    let mut ctx = ContextSha256::new();
    ctx.update(buf);
    if let Some(salt_bytes) = salt {
        ctx.update(salt_bytes);
    }
    let digest = ctx.finish();
    digest_to_hex(&digest)
}

#[cfg(test)]
const SELF_TEST_MSG: [&[u8]; 2] = [
    b"abc",
    b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq",
];

#[cfg(test)]
const SELF_TEST_VECTOR: [&[u8; SHA256_BUFFER_SIZE]; 3] = [
    b"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
    b"248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
    b"cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0",
];

/// Perform the FIPS-180-2 self-test (`sha256_self_test`).
#[cfg(test)]
pub fn sha256_self_test() -> bool {
    for i in 0..3 {
        let output: [u8; SHA256_BUFFER_SIZE] = if i < 2 {
            sha256_hex(SELF_TEST_MSG[i], None)
        } else {
            let mut ctx = ContextSha256::new();
            let buf = [b'a'; 1000];
            for _ in 0..1000 {
                ctx.update(&buf);
            }
            digest_to_hex(&ctx.finish())
        };

        if &output != SELF_TEST_VECTOR[i] {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_layout_matches_c() {
        assert_eq!(std::mem::size_of::<ContextSha256>(), 8 + 32 + 64);
        assert_eq!(std::mem::align_of::<ContextSha256>(), 4);
    }

    #[test]
    fn fips_180_2_self_test_passes() {
        assert!(sha256_self_test());
    }

    #[test]
    fn test_vectors_match_legacy_090_sha256_spec() {
        let cases: &[(&[u8], &[u8; SHA256_BUFFER_SIZE])] = &[
            (
                b"",
                b"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            ),
            (
                b"a",
                b"ca978112ca1bbdcafac231b39a23dc4da786eff8147c4e72b9807785afee48bb",
            ),
            (
                b"abc",
                b"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            ),
            (
                b"foo\nbar",
                b"807eff6267f3f926a21d234f7b0cf867a86f47e07a532f15e8cc39ed110ca776",
            ),
            (
                b"\xde\xad\xbe\xef",
                b"5f78c33274e43fa9de5659265c1d917e25c03722dcb0b8d27db8d5feaa813953",
            ),
        ];

        for &(input, expected) in cases {
            assert_eq!(&sha256_hex(input, None), expected);
        }
    }

    #[test]
    fn test_salt_and_chunked_streaming_equivalence() {
        let data = b"The quick brown fox jumps over the lazy dog";
        let salt = b":neovim-salt-value-1234567890";

        let combined: Vec<u8> = [data.as_slice(), salt.as_slice()].concat();
        let expected_hex = sha256_hex(&combined, None);
        assert_eq!(sha256_hex(data, Some(salt)), expected_hex);

        for chunk_size in [1, 2, 3, 7, 13, 31, 55, 56, 63, 64, 65] {
            let mut ctx = ContextSha256::new();
            for chunk in combined.chunks(chunk_size) {
                ctx.update(chunk);
            }
            let mut digest = [0u8; SHA256_SUM_SIZE];
            ctx.finish_into(&mut digest);
            assert_eq!(digest_to_hex(&digest), expected_hex);
        }
    }

    #[test]
    fn test_padding_boundary_lengths() {
        for len in [0usize, 1, 54, 55, 56, 57, 63, 64, 65, 119, 120, 121, 128] {
            let input: Vec<u8> = (0..len).map(|i| (i & 0xFF) as u8).collect();
            let one_shot = sha256_hex(&input, None);

            let mut ctx = ContextSha256::new();
            let mid = len / 2;
            ctx.update(&input[..mid]);
            ctx.update(&[]);
            ctx.update(&input[mid..]);
            assert_eq!(digest_to_hex(&ctx.finish()), one_shot);
        }
    }

    #[test]
    fn multi_block_and_unaligned_updates_match_independent_vectors() {
        // Generated with Python hashlib.sha256 over (i * 17 + 11) % 256.
        let cases: &[(usize, &[u8; SHA256_BUFFER_SIZE])] = &[
            (
                65535,
                b"56f2d076fb4785bb1e26cde08a4308e7eab35bac1a29c32f74e70111fae804d3",
            ),
            (
                65536,
                b"331626a3b21914fed96995c710a7145fb9a14d51b09a16bc3cf8bfe10d431e3a",
            ),
            (
                65537,
                b"d8043b8500772b80bac45e4c81f54b4ff9d0a041a258bd7dda5fe79890345245",
            ),
            (
                131071,
                b"8b2ef59f43061cb1da7f4586cba82a2d519908f26eb58836df385fa922fb971d",
            ),
            (
                1048576,
                b"e3843efe2b9e0e92d3f1271ea8c650faa354045710d7a480449644304de40769",
            ),
        ];
        for &(len, expected) in cases {
            let mut storage = vec![0];
            storage.extend((0..len).map(|i| (i * 17 + 11) as u8));
            let input = &storage[1..];
            assert_eq!(&sha256_hex(input, None), expected);
            for chunk_size in [63, 64, 65, 4093, 65536] {
                let mut ctx = ContextSha256::new();
                for chunk in input.chunks(chunk_size) {
                    ctx.update(chunk);
                }
                assert_eq!(&digest_to_hex(&ctx.finish()), expected);
            }
        }
    }
}
